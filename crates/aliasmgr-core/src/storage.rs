use crate::{
    error::AliasError,
    lock::FileLock,
    migrations,
    model::{record_checksum, AliasRecord, PathRestriction, ShellKind},
};
use chrono::{DateTime, Utc};
use rusqlite::{
    backup::{Backup, StepResult},
    params, Connection, OptionalExtension, Transaction, TransactionBehavior,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    str::FromStr,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long `Database::open` waits for the cross-process open lock.
const OPEN_LOCK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a journal-mode switch retries while the database is busy, or a
/// backup may go without forward progress (busy, locked or restarted by a
/// concurrent commit), before giving up.
const LOCK_RETRY_TIMEOUT: Duration = Duration::from_secs(5);
/// Overall cap for one online backup so a steadily progressing copy of a large
/// database on slow storage is not aborted by the stall timeout.
const BACKUP_TOTAL_TIMEOUT: Duration = Duration::from_secs(600);
/// Suffix appended to a database path to form its open lock file.
const OPEN_LOCK_SUFFIX: &str = ".open.lock";
/// Open lock file inside a config root. Uninstall purge deletes it together
/// with the database it protects.
pub const DATABASE_OPEN_LOCK_FILE: &str = "aliases.db.open.lock";

/// One row produced by an override scan. Only metadata is stored; the raw
/// profile line is deliberately not part of this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverrideEntry {
    pub name: String,
    pub shell: crate::model::ShellKind,
    pub definition_kind: String,
    pub recoverable: bool,
}

pub struct Database {
    pub conn: Connection,
    /// Directory the database file lives in. `None` for in-memory and
    /// read-only handles, which cannot make reliability claims about storage.
    root: Option<PathBuf>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AliasError> {
        Self::open_mode(path.as_ref(), true)
    }

    /// Opens an existing database without creating `aliases.db` or its open
    /// lock file. Existing files use the same lock, snapshot, migration and
    /// rotation rules as [`Database::open`]; a missing file returns a
    /// configuration error and leaves the directory untouched. GUI read paths
    /// use this so a purged or unused configuration root never gets a fresh
    /// empty database.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self, AliasError> {
        Self::open_mode(path.as_ref(), false)
    }

    fn open_mode(path: &Path, create: bool) -> Result<Self, AliasError> {
        let root = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf);
        if !create && !path.exists() {
            return Err(AliasError::Config(format!(
                "database does not exist at {}; refusing to create it",
                path.display()
            )));
        }
        if create {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
        }
        // Serialize opening, snapshotting, migrating and rotation across
        // threads and processes. The GUI issues several Tauri commands at once
        // on startup and the CLI/TUI can open the same file concurrently;
        // without coordination one connection can snapshot a half-initialized
        // file, force a journal-mode switch under another connection, or prune
        // a backup another open just created. SQLite locks still protect the
        // migration transaction itself (see `migrations::migrate`).
        let _open_lock = FileLock::acquire_persistent(open_lock_path(path), OPEN_LOCK_TIMEOUT)?;

        // Capture existence before opening: `Connection::open` creates a new
        // file. A brand-new database has nothing to back up.
        let existed = path.exists();
        if !create && !existed {
            return Err(AliasError::Config(format!(
                "database does not exist at {}; refusing to create it",
                path.display()
            )));
        }
        let conn = if create {
            Connection::open(sqlite_path(path))?
        } else {
            Connection::open_with_flags(
                sqlite_path(path),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                    | rusqlite::OpenFlags::SQLITE_OPEN_URI
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?
        };
        Self::configure(&conn)?;

        let directory = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("backups/db");
        let backup = if existed {
            std::fs::create_dir_all(&directory)?;
            Some(write_database_backup(&conn, &directory)?)
        } else {
            None
        };
        let backup_version = backup.as_ref().and_then(|_| {
            conn.query_row("PRAGMA user_version", [], |row| row.get(0))
                .ok()
        });

        if let Err(error) = migrations::migrate(&conn) {
            drop(conn);
            if let (Some(backup), Some(backup_version)) = (backup.as_deref(), backup_version) {
                restore_after_failed_migration(path, backup, backup_version);
            }
            return Err(error);
        }
        // Rotate only once the new connection has migrated successfully: a
        // corrupt database must not prune the good history it fails to open.
        if let Some(backup) = backup.as_deref() {
            rotate_database_backups(&directory, backup, root.as_deref());
        }
        Ok(Self { conn, root })
    }

    /// Opens an existing, already-migrated database for short-lived background
    /// workers without creating or rotating `backups/db` snapshots and without
    /// taking the open-time backup lock. The application has already opened
    /// and migrated the shared database; this connection still applies the
    /// same pragmas (foreign keys, `busy_timeout`, synchronous, journal mode).
    ///
    /// A missing file or an older/newer schema is rejected rather than created
    /// or migrated in place: migrating an older schema must go through
    /// [`Database::open`] so the pre-migration backup is written first. The
    /// schema check happens before journal-mode setup so an old file is never
    /// modified by a worker open.
    pub fn open_without_backup(path: impl AsRef<Path>) -> Result<Self, AliasError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(AliasError::Config(format!(
                "database does not exist at {}; open it normally first",
                path.display()
            )));
        }
        let root = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf);
        // Never CREATE from a stat-then-open race: if the file disappeared
        // between exists() and open, fail instead of leaving an empty DB.
        let conn = Connection::open_with_flags(
            sqlite_path(path),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if current > migrations::CURRENT_VERSION {
            return Err(AliasError::SchemaTooNew);
        }
        if current < migrations::CURRENT_VERSION {
            return Err(AliasError::Config(format!(
                "database schema version {current} is older than {}; reopen it normally so a backup is created before migration",
                migrations::CURRENT_VERSION
            )));
        }
        Self::configure(&conn)?;
        Ok(Self { conn, root })
    }

    pub fn open_in_memory() -> Result<Self, AliasError> {
        let conn = Connection::open_in_memory()?;
        Self::configure(&conn)?;
        migrations::migrate(&conn)?;
        Ok(Self { conn, root: None })
    }

    /// Opens an existing database without backups, migrations, journal-mode
    /// changes or any other write. Only `busy_timeout` is configured. Used by
    /// read-only paths such as import preview so they cannot mutate storage.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, AliasError> {
        let conn = Connection::open_with_flags(
            sqlite_path(path.as_ref()),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        Ok(Self { conn, root: None })
    }

    /// Filesystem root the database was opened from, if any. Exposed to tests
    /// so the reliability wiring can be asserted against the same mapping.
    #[cfg(test)]
    fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    fn configure(conn: &Connection) -> Result<(), AliasError> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA synchronous = FULL;",
        )?;
        Self::prefer_wal(conn)
    }

    /// Selects WAL when the database supports it while keeping the previous
    /// DELETE fallback for filesystems that do not. Connections that find the
    /// database already in WAL only issue a read; requesting the mode switch
    /// unconditionally needs an exclusive lock and races with other opens.
    fn prefer_wal(conn: &Connection) -> Result<(), AliasError> {
        let started = Instant::now();
        loop {
            let attempt = (|| -> Result<(), rusqlite::Error> {
                let current: String =
                    conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
                if current.eq_ignore_ascii_case("wal") {
                    return Ok(());
                }
                let mode: String =
                    conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
                if mode.eq_ignore_ascii_case("wal") || mode.eq_ignore_ascii_case("delete") {
                    return Ok(());
                }
                // WAL is unsupported (for example in-memory databases or a
                // restricted filesystem): explicitly fall back to DELETE.
                conn.execute_batch("PRAGMA journal_mode = DELETE;")?;
                Ok(())
            })();
            match attempt {
                Ok(()) => return Ok(()),
                Err(error) if is_busy(&error) && started.elapsed() < LOCK_RETRY_TIMEOUT => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Reports storage that cannot guarantee crash-safe behaviour. Databases
    /// without a filesystem root (in-memory, read-only) never report it.
    pub fn reliability_error(&self) -> Option<AliasError> {
        let root = self.root.as_deref()?;
        reliability_error_for(crate::config::filesystem_reliability(root))
    }

    pub fn journal_mode(&self) -> Result<String, AliasError> {
        Ok(self
            .conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))?)
    }

    pub fn synchronous_mode(&self) -> Result<i64, AliasError> {
        Ok(self
            .conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))?)
    }

    pub fn busy_timeout_ms(&self) -> Result<i64, AliasError> {
        Ok(self
            .conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))?)
    }

    pub fn foreign_keys_enabled(&self) -> Result<bool, AliasError> {
        Ok(self
            .conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))?
            != 0)
    }

    pub fn insert_alias(&self, alias: &AliasRecord) -> Result<(), AliasError> {
        if self.get_alias_by_name(&alias.name)?.is_some() {
            return Err(AliasError::ExactNameConflict(alias.name.clone()));
        }
        if crate::model::contains_powershell(&alias.shells)
            && self.has_powershell_case_conflict(&alias.name, None)?
        {
            return Err(AliasError::CaseFoldConflict(alias.name.clone()));
        }
        let checksum = checked_checksum(alias)?;
        self.conn
            .execute(
                "INSERT INTO aliases (id,name,name_folded,description,target_type,executable,fixed_args_json,pass_args,working_directory,environment_json,shells_json,enabled,advanced_shell_mode,tags_json,path_mode,path_origin,created_at,updated_at,record_checksum,revision,restriction_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
                params![
                    alias.id.to_string(),
                    alias.name,
                    alias.name.to_lowercase(),
                    alias.description,
                    serde_json::to_string(&alias.target_type)?,
                    alias.executable,
                    serde_json::to_string(&alias.fixed_args)?,
                    alias.pass_args,
                    alias.working_directory,
                    serde_json::to_string(&alias.environment)?,
                    serde_json::to_string(&alias.shells)?,
                    alias.enabled,
                    alias.advanced_shell_mode,
                    serde_json::to_string(&alias.tags)?,
                    serde_json::to_string(&alias.path_mode)?,
                    serde_json::to_string(&alias.path_origin)?,
                    alias.created_at.to_rfc3339(),
                    alias.updated_at.to_rfc3339(),
                    checksum,
                    alias.revision,
                    serde_json::to_string(&alias.restriction)?,
                ],
            )
            .map_err(map_constraint)?;
        Ok(())
    }

    pub fn get_alias(&self, id: Uuid) -> Result<Option<AliasRecord>, AliasError> {
        self.fetch("id", &id.to_string())
    }

    /// Inserts all records in one transaction; any failure rolls back every
    /// record inserted by this call.
    pub fn insert_aliases_atomic(&self, aliases: &[AliasRecord]) -> Result<(), AliasError> {
        let transaction = self.conn.unchecked_transaction()?;
        for alias in aliases {
            self.insert_alias(alias)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Persists imported records in one transaction. `overwrite_existing` maps
    /// names that existed when the import was evaluated to their ids. Only
    /// those exact rows may be updated; a row inserted or replaced by another
    /// front end after the preview is a conflict, never a silent overwrite.
    pub fn import_aliases_atomic(
        &self,
        aliases: &[AliasRecord],
        overwrite_existing: &BTreeMap<String, Uuid>,
    ) -> Result<(), AliasError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for alias in aliases {
            if let Some(expected_id) = overwrite_existing.get(&alias.name).copied() {
                match self.get_alias_by_name(&alias.name)? {
                    Some(existing) if existing.id == expected_id => {
                        let mut record = alias.clone();
                        record.id = existing.id;
                        record.record_checksum = record_checksum(&record)?;
                        // Removing a shell from the overwritten record must retire
                        // the old name for that shell so the next sync emits cleanup.
                        for shell in existing
                            .shells
                            .iter()
                            .filter(|shell| !record.shells.contains(shell))
                        {
                            self.retire_name(
                                &existing.name,
                                shell,
                                existing.revision.saturating_add(1),
                            )?;
                        }
                        if !self.update_alias(&record)? {
                            return Err(AliasError::Config(format!(
                                "import overwrite could not update {}",
                                alias.name
                            )));
                        }
                        continue;
                    }
                    Some(_) => {
                        return Err(AliasError::AliasConflict(format!(
                            "import overwrite target changed after preview: {}",
                            alias.name
                        )))
                    }
                    None => {
                        // The row was deleted after preview; insert the imported
                        // record instead of silently resurrecting the old id.
                    }
                }
            }
            self.insert_alias(alias)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_alias_by_name(&self, name: &str) -> Result<Option<AliasRecord>, AliasError> {
        self.fetch("name", name)
    }

    /// SQL-backed mirror of `transfer::powershell_casefold_conflict` and the
    /// model's PowerShell rule. It queries the `name_folded` index, decodes
    /// each candidate's shells, and delegates the adapter check to
    /// `model::contains_powershell`.
    pub fn has_powershell_case_conflict(
        &self,
        name: &str,
        excluding: Option<Uuid>,
    ) -> Result<bool, AliasError> {
        let folded = name.to_lowercase();
        let mut statement = self
            .conn
            .prepare("SELECT id, shells_json FROM aliases WHERE name_folded = ?1")?;
        let rows = statement.query_map(params![folded], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, shells): (String, String) = row?;
            if excluding == Uuid::parse_str(&id).ok() {
                continue;
            }
            let shells: Vec<crate::model::ShellKind> = serde_json::from_str(&shells)?;
            if crate::model::contains_powershell(&shells) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn schema_version(&self) -> Result<i64, AliasError> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    pub fn shell_states(&self) -> Result<Vec<crate::model::ShellState>, AliasError> {
        let mut statement = self.conn.prepare("SELECT shell, applied_revision, file_checksum, loader_installed, status, last_error FROM shell_state ORDER BY shell")?;
        let rows = statement.query_map([], |row| {
            Ok(crate::model::ShellState {
                shell: serde_json::from_str(&row.get::<_, String>(0)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                applied_revision: row.get(1)?,
                file_checksum: row.get(2)?,
                loader_installed: row.get::<_, i64>(3)? != 0,
                status: serde_json::from_str(&row.get::<_, String>(4)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        4,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
                last_error: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(AliasError::from)
    }

    pub fn upsert_shell_state(&self, state: &crate::model::ShellState) -> Result<(), AliasError> {
        self.conn.execute(
            "INSERT INTO shell_state(shell, applied_revision, file_checksum, loader_installed, status, last_error) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(shell) DO UPDATE SET applied_revision=excluded.applied_revision,file_checksum=excluded.file_checksum,loader_installed=excluded.loader_installed,status=excluded.status,last_error=excluded.last_error",
            params![
                serde_json::to_string(&state.shell)?,
                state.applied_revision,
                state.file_checksum,
                state.loader_installed,
                serde_json::to_string(&state.status)?,
                state.last_error,
            ],
        )?;
        Ok(())
    }

    pub fn retire_name(
        &self,
        name: &str,
        shell: &crate::model::ShellKind,
        revision: i64,
    ) -> Result<(), AliasError> {
        self.conn.execute(
            "INSERT INTO retired_names(name, shell, definition_kind, retired_at_revision, retired_at) VALUES (?1,?2,'function',?3,datetime('now'))",
            params![name, serde_json::to_string(shell)?, revision],
        )?;
        Ok(())
    }

    pub fn managed_name_set(
        &self,
        shell: &crate::model::ShellKind,
    ) -> Result<crate::model::ManagedNameSet, AliasError> {
        let shell_json = serde_json::to_string(shell)?;
        let current = self
            .conn
            .prepare(
                "SELECT name FROM aliases WHERE enabled = 1 AND shells_json LIKE '%' || ?1 || '%'",
            )?
            .query_map(params![shell_json.trim_matches('"')], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        let retired = self
            .conn
            .prepare(
                "SELECT name FROM retired_names WHERE shell = ?1 ORDER BY retired_at_revision",
            )?
            .query_map(params![shell_json], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(crate::model::ManagedNameSet { current, retired })
    }

    pub fn max_retired_revision(&self) -> Result<i64, AliasError> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(retired_at_revision), 0) FROM retired_names",
            [],
            |row| row.get::<_, i64>(0),
        )?)
    }

    pub fn prune_retired_names(&self, minimum_revision: i64) -> Result<usize, AliasError> {
        Ok(self.conn.execute(
            "DELETE FROM retired_names WHERE retired_at_revision < ?1",
            params![minimum_revision],
        )?)
    }

    fn ensure_overrides_table(&self) -> Result<(), AliasError> {
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS overridden_definitions (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, shell TEXT NOT NULL, definition_kind TEXT NOT NULL, original_definition TEXT, recoverable INTEGER NOT NULL DEFAULT 0, captured_at TEXT NOT NULL)")?;
        Ok(())
    }

    pub fn overridden_definitions(&self) -> Result<Vec<serde_json::Value>, AliasError> {
        self.ensure_overrides_table()?;
        let mut statement = self.conn.prepare("SELECT name, shell, definition_kind, original_definition, recoverable, captured_at FROM overridden_definitions ORDER BY captured_at DESC")?;
        let rows = statement.query_map([], |row| {
            // `shell` is stored as a JSON string for round-tripping; expose the
            // plain shell name so the GUI never renders `"bash"` with quotes.
            let stored_shell: String = row.get(1)?;
            // Stored values are JSON strings whose serde spelling differs for
            // PowerShell (`power_shell7`); expose the canonical shell name.
            let shell = match serde_json::from_str::<crate::model::ShellKind>(&stored_shell) {
                Ok(kind) => kind.as_str().to_owned(),
                Err(_) => stored_shell.trim_matches('"').to_owned(),
            };
            // Read the raw column so the row shape stays aligned, but never
            // expose definitions over IPC (defense in depth).
            let _original_definition: Option<String> = row.get(3)?;
            Ok(serde_json::json!({
                "name": row.get::<_, String>(0)?,
                "shell": shell,
                "definition_kind": row.get::<_, String>(2)?,
                "recoverable": row.get::<_, i64>(4)? != 0,
                "captured_at": row.get::<_, String>(5)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(AliasError::from)
    }

    /// Records (or replaces) the override for one `(name, shell)` pair.
    ///
    /// Repeated scans must not accumulate duplicate rows, so the existing row
    /// is replaced inside a transaction.
    pub fn record_override(
        &self,
        name: &str,
        shell: &crate::model::ShellKind,
        original_definition: Option<&str>,
        recoverable: bool,
    ) -> Result<(), AliasError> {
        self.record_override_kind(name, shell, "function", original_definition, recoverable)
    }

    /// Like [`Database::record_override`], but records the shape that produced
    /// the match (`alias`, `function` or `set_alias`).
    pub fn record_override_kind(
        &self,
        name: &str,
        shell: &crate::model::ShellKind,
        definition_kind: &str,
        original_definition: Option<&str>,
        recoverable: bool,
    ) -> Result<(), AliasError> {
        self.ensure_overrides_table()?;
        let shell_json = serde_json::to_string(shell)?;
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM overridden_definitions WHERE name = ?1 AND shell = ?2",
            params![name, shell_json],
        )?;
        transaction.execute(
            "INSERT INTO overridden_definitions(name,shell,definition_kind,original_definition,recoverable,captured_at) VALUES (?1,?2,?3,?4,?5,datetime('now'))",
            params![name, shell_json, definition_kind, original_definition, recoverable],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Replaces every scan-produced override row atomically. Rows for aliases
    /// whose profile definition disappeared are removed because the table is
    /// cleared before the current findings are inserted.
    pub fn replace_overrides(&self, entries: &[OverrideEntry]) -> Result<(), AliasError> {
        self.ensure_overrides_table()?;
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute("DELETE FROM overridden_definitions", [])?;
        for entry in entries {
            let shell_json = serde_json::to_string(&entry.shell)?;
            transaction.execute(
                "INSERT INTO overridden_definitions(name,shell,definition_kind,original_definition,recoverable,captured_at) VALUES (?1,?2,?3,NULL,?4,datetime('now'))",
                params![entry.name, shell_json, entry.definition_kind, entry.recoverable],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Column list shared by `fetch` and `list_aliases`. A read-only handle may
    /// open a database that predates the restriction column (import preview
    /// never migrates), so fall back to a literal JSON `null` in that case.
    fn alias_columns(&self) -> Result<String, AliasError> {
        let has_restriction = self
            .conn
            .prepare("PRAGMA table_info(aliases)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .any(|name| name == "restriction_json");
        let restriction = if has_restriction {
            "restriction_json"
        } else {
            "'null'"
        };
        Ok(format!("id,name,description,target_type,executable,fixed_args_json,pass_args,working_directory,environment_json,shells_json,enabled,advanced_shell_mode,tags_json,path_mode,path_origin,created_at,updated_at,record_checksum,revision,{restriction}"))
    }

    fn fetch(&self, field: &str, value: &str) -> Result<Option<AliasRecord>, AliasError> {
        let sql = format!(
            "SELECT {} FROM aliases WHERE {field} = ?1",
            self.alias_columns()?
        );
        self.conn
            .query_row(&sql, params![value], row_to_alias)
            .optional()?
            .map(verify_checksum)
            .transpose()
    }

    pub fn list_aliases(&self) -> Result<Vec<AliasRecord>, AliasError> {
        let sql = format!(
            "SELECT {} FROM aliases ORDER BY name COLLATE BINARY",
            self.alias_columns()?
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([], row_to_alias)?;
        rows.map(|row| row.map_err(AliasError::from).and_then(verify_checksum))
            .collect()
    }

    pub fn update_alias(&self, alias: &AliasRecord) -> Result<bool, AliasError> {
        self.update_alias_inner(alias, None)
    }

    /// Optimistic-concurrency update: writes only while the stored revision is
    /// still `expected_revision`. The revision guard is part of the UPDATE, so
    /// a concurrent CLI/GUI write cannot be silently overwritten.
    pub fn update_alias_checked(
        &self,
        alias: &AliasRecord,
        expected_revision: i64,
    ) -> Result<bool, AliasError> {
        self.update_alias_inner(alias, Some(expected_revision))
    }

    fn update_alias_inner(
        &self,
        alias: &AliasRecord,
        expected_revision: Option<i64>,
    ) -> Result<bool, AliasError> {
        let stored = self
            .conn
            .query_row(
                "SELECT created_at, revision FROM aliases WHERE id = ?1",
                params![alias.id.to_string()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        let Some((stored_created_at, stored_revision)) = stored else {
            return Ok(false);
        };
        if let Some(expected) = expected_revision {
            if stored_revision != expected {
                return Err(AliasError::AliasConflict(format!(
                    "alias {} changed since revision {} (found {})",
                    alias.name, expected, stored_revision
                )));
            }
        }
        if self
            .conn
            .query_row(
                "SELECT id FROM aliases WHERE name = ?1 AND id != ?2",
                params![alias.name, alias.id.to_string()],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_some()
        {
            return Err(AliasError::ExactNameConflict(alias.name.clone()));
        }
        if crate::model::contains_powershell(&alias.shells)
            && self.has_powershell_case_conflict(&alias.name, Some(alias.id))?
        {
            return Err(AliasError::CaseFoldConflict(alias.name.clone()));
        }
        checked_checksum(alias)?;
        // created_at is DB-owned and immutable: callers only supply a checksum over the
        // record they built, so restore the stored timestamp before recomputing it.
        // The revision is likewise DB-owned and advances on every successful write.
        let mut record = alias.clone();
        record.created_at = DateTime::parse_from_rfc3339(&stored_created_at)
            .map(|value| value.with_timezone(&Utc))
            .map_err(|error| AliasError::Config(error.to_string()))?;
        record.revision = stored_revision.saturating_add(1);
        record.updated_at = Utc::now();
        let checksum = record_checksum(&record)?;
        let update_columns = "UPDATE aliases SET name=?2,name_folded=?3,description=?4,target_type=?5,executable=?6,fixed_args_json=?7,pass_args=?8,working_directory=?9,environment_json=?10,shells_json=?11,enabled=?12,advanced_shell_mode=?13,tags_json=?14,path_mode=?15,path_origin=?16,updated_at=?17,record_checksum=?18,revision=?19,restriction_json=?20 WHERE id=?1";
        let optional_text = |value: Option<String>| {
            value
                .map(rusqlite::types::Value::Text)
                .unwrap_or(rusqlite::types::Value::Null)
        };
        let values = vec![
            rusqlite::types::Value::Text(record.id.to_string()),
            rusqlite::types::Value::Text(record.name.clone()),
            rusqlite::types::Value::Text(record.name.to_lowercase()),
            rusqlite::types::Value::Text(record.description.clone()),
            rusqlite::types::Value::Text(serde_json::to_string(&record.target_type)?),
            rusqlite::types::Value::Text(record.executable.clone()),
            rusqlite::types::Value::Text(serde_json::to_string(&record.fixed_args)?),
            rusqlite::types::Value::Integer(record.pass_args as i64),
            optional_text(record.working_directory.clone()),
            rusqlite::types::Value::Text(serde_json::to_string(&record.environment)?),
            rusqlite::types::Value::Text(serde_json::to_string(&record.shells)?),
            rusqlite::types::Value::Integer(record.enabled as i64),
            rusqlite::types::Value::Integer(record.advanced_shell_mode as i64),
            rusqlite::types::Value::Text(serde_json::to_string(&record.tags)?),
            rusqlite::types::Value::Text(serde_json::to_string(&record.path_mode)?),
            rusqlite::types::Value::Text(serde_json::to_string(&record.path_origin)?),
            rusqlite::types::Value::Text(record.updated_at.to_rfc3339()),
            rusqlite::types::Value::Text(checksum),
            rusqlite::types::Value::Integer(record.revision),
            rusqlite::types::Value::Text(serde_json::to_string(&record.restriction)?),
        ];
        let changed = match expected_revision {
            Some(expected) => {
                let guarded = values
                    .iter()
                    .cloned()
                    .chain(std::iter::once(rusqlite::types::Value::Integer(expected)));
                self.conn
                    .execute(
                        &format!("{update_columns} AND revision=?21"),
                        rusqlite::params_from_iter(guarded),
                    )
                    .map_err(map_constraint)?
            }
            None => self
                .conn
                .execute(update_columns, rusqlite::params_from_iter(values))
                .map_err(map_constraint)?,
        };
        if expected_revision.is_some() && changed == 0 {
            return Err(AliasError::AliasConflict(format!(
                "alias {} changed during save",
                alias.name
            )));
        }
        Ok(changed == 1)
    }

    /// Revision-checked update that also writes the supplied tombstones in the
    /// same transaction. A conflict or validation failure rolls both back, so a
    /// refused rename cannot leave a stale retired name behind.
    pub fn update_alias_checked_with_tombstones(
        &self,
        alias: &AliasRecord,
        expected_revision: i64,
        tombstones: &[(String, ShellKind, i64)],
    ) -> Result<bool, AliasError> {
        // IMMEDIATE takes the write lock before the revision read. A DEFERRED
        // transaction could read an older WAL snapshot and then fail the write
        // with SQLITE_BUSY_SNAPSHOT instead of the intended conflict path.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let changed = self.update_alias_inner(alias, Some(expected_revision))?;
        if changed {
            for (name, shell, revision) in tombstones {
                tx.execute(
                    "INSERT INTO retired_names(name, shell, definition_kind, retired_at_revision, retired_at) VALUES (?1,?2,'function',?3,datetime('now'))",
                    params![name, serde_json::to_string(shell)?, revision],
                )?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn delete_alias(&self, id: Uuid) -> Result<bool, AliasError> {
        Ok(self
            .conn
            .execute("DELETE FROM aliases WHERE id=?1", params![id.to_string()])?
            == 1)
    }

    /// Deletes a record and records a tombstone for every shell it targeted in
    /// one transaction. `expected_revision` makes deletion conflict-safe: the
    /// record is left untouched when the stored revision has moved on.
    pub fn delete_alias_with_tombstones(
        &self,
        id: Uuid,
        expected_revision: Option<i64>,
    ) -> Result<bool, AliasError> {
        // IMMEDIATE takes the write lock before the revision read. A DEFERRED
        // transaction could read an older WAL snapshot and then fail the write
        // with SQLITE_BUSY_SNAPSHOT instead of the intended conflict path.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let stored = tx
            .query_row(
                "SELECT name, revision, shells_json FROM aliases WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((name, revision, shells_json)) = stored else {
            return Ok(false);
        };
        if let Some(expected) = expected_revision {
            if revision != expected {
                return Err(AliasError::AliasConflict(format!(
                    "alias {name} changed since revision {expected} (found {revision})"
                )));
            }
        }
        let shells: Vec<ShellKind> = serde_json::from_str(&shells_json)?;
        for shell in shells {
            tx.execute(
                "INSERT INTO retired_names(name, shell, definition_kind, retired_at_revision, retired_at) VALUES (?1,?2,'function',?3,datetime('now'))",
                params![
                    name,
                    serde_json::to_string(&shell)?,
                    revision.saturating_add(1)
                ],
            )?;
        }
        let deleted = tx.execute("DELETE FROM aliases WHERE id=?1", params![id.to_string()])?;
        tx.commit()?;
        Ok(deleted == 1)
    }

    pub fn transaction<T, F>(&mut self, operation: F) -> Result<T, AliasError>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T, AliasError>,
    {
        let transaction = self.conn.transaction()?;
        let result = operation(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }
}

/// Lock file that serializes `Database::open` for one database path. It is
/// kept on disk (see [`FileLock::acquire_persistent`]) so waiters never race
/// on an unlinked lock file.
fn open_lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(OPEN_LOCK_SUFFIX);
    PathBuf::from(name)
}

/// SQLite opens files through the Win32 path API, which rejects paths past
/// MAX_PATH. Rust's filesystem APIs transparently use verbatim (`\\?\`) paths,
/// so resolve the existing parent directory before handing a long path to
/// SQLite. Short paths and non-Windows platforms are returned unchanged.
fn sqlite_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        if path.as_os_str().encode_wide().count() >= 240 {
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                if let Ok(parent) = std::fs::canonicalize(parent) {
                    return parent.join(name);
                }
            }
        }
    }
    path.to_path_buf()
}

/// Reserves a unique backup file name. The name keeps the original
/// `aliases-<nanos>.db` shape so existing long-path budgets are not exceeded;
/// collisions within the same clock tick move to the next nanosecond.
fn next_backup_path(directory: &Path) -> Result<PathBuf, AliasError> {
    let base = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
    let mut offset = 0i64;
    loop {
        let candidate = directory.join(format!("aliases-{}.db", base.saturating_add(offset)));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                offset = offset.saturating_add(1);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Drives SQLite's backup step loop. SQLite restarts an in-progress backup
/// when another connection commits and then returns `More` again from the
/// first page, so a healthy copy of a large database may take longer than the
/// stall timeout while still making steady progress. The stall timeout only
/// applies while no forward progress (`remaining` strictly decreasing) is made;
/// a separate generous total timeout still bounds endless restart loops.
fn run_backup_steps(
    mut step: impl FnMut() -> Result<StepResult, rusqlite::Error>,
    mut remaining: impl FnMut() -> i32,
    stall_timeout: Duration,
    total_timeout: Duration,
) -> Result<(), AliasError> {
    let started = Instant::now();
    let mut last_progress = started;
    let mut previous_remaining: Option<i32> = None;
    loop {
        if started.elapsed() >= total_timeout || last_progress.elapsed() >= stall_timeout {
            return Err(AliasError::LockTimeout);
        }
        match step()? {
            StepResult::Done => return Ok(()),
            StepResult::More => {
                let remaining = remaining();
                let progressed = previous_remaining.is_none_or(|previous| remaining < previous);
                if progressed {
                    last_progress = Instant::now();
                } else {
                    // No forward progress since the last step (a restart or the
                    // final partial step): yield briefly while the stall
                    // deadline runs instead of spinning.
                    std::thread::sleep(Duration::from_millis(5));
                }
                previous_remaining = Some(remaining);
            }
            // `StepResult` is non-exhaustive: busy/locked (and any future
            // transient outcome) are retried without counting as progress.
            _ => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

/// Writes a transactionally consistent snapshot of `conn` into the backup
/// directory using SQLite's online backup API. A raw file copy misses pages
/// that are still in the WAL and can capture a half-written file while another
/// connection is migrating.
fn write_database_backup(conn: &Connection, directory: &Path) -> Result<PathBuf, AliasError> {
    let backup_path = next_backup_path(directory)?;
    let result = (|| -> Result<(), AliasError> {
        let mut destination = Connection::open(sqlite_path(&backup_path))?;
        let backup = Backup::new(conn, &mut destination)?;
        run_backup_steps(
            || backup.step(256),
            || backup.progress().remaining,
            LOCK_RETRY_TIMEOUT,
            BACKUP_TOTAL_TIMEOUT,
        )
    })();
    if let Err(error) = result {
        // Do not leave a partial snapshot behind for rotation to retain.
        let _ = std::fs::remove_file(&backup_path);
        return Err(error);
    }
    Ok(backup_path)
}

/// Failed migrations roll back inside their IMMEDIATE transaction, so the file
/// normally still has `backup_version`. Restore the snapshot only if that
/// invariant was violated (for example by a future non-transactional step),
/// and never overwrite a database another connection has already brought to
/// [`migrations::CURRENT_VERSION`] or a newer schema.
fn restore_after_failed_migration(path: &Path, backup: &Path, backup_version: i64) {
    let Ok(mut conn) = Connection::open(sqlite_path(path)) else {
        return;
    };
    let _ = conn.execute_batch("PRAGMA busy_timeout = 5000;");
    let Ok(current) = conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)) else {
        return;
    };
    if current >= migrations::CURRENT_VERSION || current == backup_version {
        return;
    }
    let _ = conn.restore(
        rusqlite::MAIN_DB,
        sqlite_path(backup),
        None::<fn(rusqlite::backup::Progress)>,
    );
}

fn is_busy(error: &rusqlite::Error) -> bool {
    crate::error::is_database_busy(error)
}

fn reliability_error_for(reliability: crate::config::FilesystemReliability) -> Option<AliasError> {
    match reliability {
        crate::config::FilesystemReliability::FallbackDelete => {
            Some(AliasError::UnreliableFilesystem)
        }
        crate::config::FilesystemReliability::Reliable
        | crate::config::FilesystemReliability::Unknown => None,
    }
}

/// Prunes the database backup directory to `AppConfig.backups.db_keep`,
/// counting the backup that was just written. Rotation is best-effort: a
/// failure here must never stop the database from opening.
fn rotate_database_backups(directory: &Path, newest: &Path, config_root: Option<&Path>) {
    let Some(config_root) = config_root else {
        return;
    };
    let config = crate::config::AppPaths {
        root: config_root.to_path_buf(),
    }
    .load_config()
    .unwrap_or_default();
    // `prune_oldest` keeps up to `keep` unprotected files and then leaves the
    // protected one in place, so reserve one slot for the fresh backup.
    let older_slots = config.backups.db_keep.saturating_sub(1);
    let _ = crate::rotation::prune_oldest(
        directory,
        older_slots,
        std::slice::from_ref(&newest.to_path_buf()),
    );
}

fn checked_checksum(alias: &AliasRecord) -> Result<String, AliasError> {
    let checksum = record_checksum(alias)?;
    if alias.record_checksum.is_empty() || alias.record_checksum == checksum {
        Ok(checksum)
    } else {
        Err(AliasError::ChecksumMismatch)
    }
}

fn verify_checksum(alias: AliasRecord) -> Result<AliasRecord, AliasError> {
    if alias.record_checksum == record_checksum(&alias)? {
        Ok(alias)
    } else {
        Err(AliasError::ChecksumMismatch)
    }
}

fn map_constraint(error: rusqlite::Error) -> AliasError {
    if crate::error::is_database_busy(&error) {
        // Lock contention is a timeout (exit 8), never an alias conflict.
        return AliasError::LockTimeout;
    }
    if let rusqlite::Error::SqliteFailure(code, _) = &error {
        if code.code == rusqlite::ErrorCode::ConstraintViolation {
            return AliasError::AliasConflict(error.to_string());
        }
    }
    // Read-only, disk-full, corrupt and other SQLite failures stay database
    // errors (exit 13) instead of being mislabeled as conflicts.
    AliasError::Database(error)
}

fn row_to_alias(row: &rusqlite::Row<'_>) -> rusqlite::Result<AliasRecord> {
    let parse = |column: usize| -> rusqlite::Result<String> { row.get(column) };
    let parse_json = |column: usize| -> rusqlite::Result<String> { row.get(column) };
    let parse_time = |column: usize| -> rusqlite::Result<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&parse(column)?)
            .map(|value| value.with_timezone(&Utc))
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    column,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })
    };
    Ok(AliasRecord {
        id: Uuid::from_str(&parse(0)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        name: parse(1)?,
        description: parse(2)?,
        target_type: serde_json::from_str(&parse(3)?).map_err(json_error(3))?,
        executable: parse(4)?,
        fixed_args: serde_json::from_str(&parse_json(5)?).map_err(json_error(5))?,
        pass_args: row.get::<_, i64>(6)? != 0,
        working_directory: row.get(7)?,
        environment: serde_json::from_str(&parse_json(8)?).map_err(json_error(8))?,
        shells: serde_json::from_str(&parse_json(9)?).map_err(json_error(9))?,
        enabled: row.get::<_, i64>(10)? != 0,
        advanced_shell_mode: row.get::<_, i64>(11)? != 0,
        tags: serde_json::from_str(&parse_json(12)?).map_err(json_error(12))?,
        path_mode: serde_json::from_str(&parse(13)?).map_err(json_error(13))?,
        path_origin: serde_json::from_str(&parse(14)?).map_err(json_error(14))?,
        created_at: parse_time(15)?,
        updated_at: parse_time(16)?,
        record_checksum: parse(17)?,
        revision: row.get(18)?,
        restriction: serde_json::from_str::<Option<PathRestriction>>(&parse_json(19)?)
            .map_err(json_error(19))?,
    })
}

fn json_error(column: usize) -> impl Fn(serde_json::Error) -> rusqlite::Error {
    move |error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(mut alias: AliasRecord) -> AliasRecord {
        alias.record_checksum = record_checksum(&alias).unwrap();
        alias
    }

    /// Unique, self-cleaning temp directory so a leftover database from an
    /// interrupted previous run cannot poison this one.
    fn temp_root(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-storage-{label}-{}-{}-{sequence}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn database_alias(name: &str) -> AliasRecord {
        checked(AliasRecord {
            name: name.into(),
            executable: "tool".into(),
            ..Default::default()
        })
    }

    #[test]
    fn restriction_round_trips_and_sql_null_maps_to_none() {
        let database = Database::open_in_memory().unwrap();
        let mut alias = database_alias("restricted");
        alias.restriction = Some(PathRestriction {
            mode: crate::model::RestrictionMode::Blacklist,
            paths: vec!["/tmp/cache".into()],
        });
        let alias = checked(alias);
        database.insert_alias(&alias).unwrap();
        let stored = database.get_alias(alias.id).unwrap().unwrap();
        assert_eq!(stored.restriction, alias.restriction);
        assert_eq!(record_checksum(&stored).unwrap(), stored.record_checksum);

        let plain = database_alias("plain");
        database.insert_alias(&plain).unwrap();
        assert_eq!(
            database.get_alias(plain.id).unwrap().unwrap().restriction,
            None
        );
        let raw: String = database
            .conn
            .query_row(
                "SELECT restriction_json FROM aliases WHERE id = ?1",
                params![plain.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "null");
    }

    #[test]
    fn read_only_handle_reads_a_pre_restriction_database() {
        let root = temp_root("legacy-readonly");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("aliases.db");
        let alias = database_alias("legacy");
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(crate::migrations::INITIAL)
                .unwrap();
            connection.execute_batch("PRAGMA user_version = 1").unwrap();
            connection
                .execute(
                    "INSERT INTO aliases (id,name,name_folded,description,target_type,executable,fixed_args_json,pass_args,working_directory,environment_json,shells_json,enabled,advanced_shell_mode,tags_json,path_mode,path_origin,created_at,updated_at,record_checksum,revision) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                    params![
                        alias.id.to_string(),
                        alias.name,
                        alias.name.to_lowercase(),
                        alias.description,
                        serde_json::to_string(&alias.target_type).unwrap(),
                        alias.executable,
                        serde_json::to_string(&alias.fixed_args).unwrap(),
                        alias.pass_args,
                        alias.working_directory,
                        serde_json::to_string(&alias.environment).unwrap(),
                        serde_json::to_string(&alias.shells).unwrap(),
                        alias.enabled,
                        alias.advanced_shell_mode,
                        serde_json::to_string(&alias.tags).unwrap(),
                        serde_json::to_string(&alias.path_mode).unwrap(),
                        serde_json::to_string(&alias.path_origin).unwrap(),
                        alias.created_at.to_rfc3339(),
                        alias.updated_at.to_rfc3339(),
                        alias.record_checksum,
                        alias.revision,
                    ],
                )
                .unwrap();
        }
        let database = Database::open_read_only(&path).unwrap();
        let listed = database.list_aliases().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "legacy");
        assert_eq!(listed[0].restriction, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn crud_and_ordering_work_in_memory() {
        let database = Database::open_in_memory().unwrap();
        let mut first = database_alias("zeta");
        let second = database_alias("alpha");
        database.insert_alias(&first).unwrap();
        database.insert_alias(&second).unwrap();
        assert_eq!(database.get_alias(first.id).unwrap().unwrap(), first);
        assert_eq!(
            database.get_alias_by_name("alpha").unwrap().unwrap(),
            second
        );
        assert_eq!(
            database
                .list_aliases()
                .unwrap()
                .iter()
                .map(|alias| alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "zeta"]
        );
        first.description = "updated".into();
        first.record_checksum = record_checksum(&first).unwrap();
        assert!(database.update_alias(&first).unwrap());
        assert_eq!(
            database.get_alias(first.id).unwrap().unwrap().description,
            "updated"
        );
        assert!(database.delete_alias(second.id).unwrap());
        assert!(database.get_alias(second.id).unwrap().is_none());
    }

    #[test]
    fn duplicate_names_have_a_distinct_exact_name_error() {
        let database = Database::open_in_memory().unwrap();
        let first = database_alias("same");
        let second = first.clone();
        database.insert_alias(&first).unwrap();
        assert!(matches!(
            database.insert_alias(&second),
            Err(AliasError::ExactNameConflict(name)) if name == "same"
        ));
    }

    #[test]
    fn powershell_case_conflicts_are_rejected_on_insert_and_update() {
        let database = Database::open_in_memory().unwrap();
        let first = AliasRecord {
            name: "Build".into(),
            executable: "tool".into(),
            shells: vec![crate::model::ShellKind::PowerShell7],
            ..Default::default()
        };
        database.insert_alias(&first).unwrap();
        let second = AliasRecord {
            name: "build".into(),
            executable: "tool".into(),
            shells: vec![crate::model::ShellKind::PowerShell5],
            ..Default::default()
        };
        assert!(matches!(
            database.insert_alias(&second),
            Err(AliasError::CaseFoldConflict(name)) if name == "build"
        ));

        let mut bash_alias = AliasRecord {
            name: "other".into(),
            executable: "tool".into(),
            ..Default::default()
        };
        database.insert_alias(&bash_alias).unwrap();
        bash_alias.name = "build".into();
        bash_alias.shells = vec![crate::model::ShellKind::PowerShell5];
        bash_alias.record_checksum = record_checksum(&bash_alias).unwrap();
        assert!(matches!(
            database.update_alias(&bash_alias),
            Err(AliasError::CaseFoldConflict(name)) if name == "build"
        ));
    }

    #[test]
    fn pure_bash_case_variants_can_coexist() {
        let database = Database::open_in_memory().unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "CM".into(),
                executable: "tool".into(),
                ..Default::default()
            })
            .unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "cm".into(),
                executable: "tool".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 2);
    }

    #[test]
    fn checksum_is_stored_and_tampering_is_detected() {
        let root = temp_root("checksum");
        let database = Database::open(root.join("aliases.db")).unwrap();
        let alias = database_alias("checked");
        database.insert_alias(&alias).unwrap();
        let stored = database.get_alias_by_name("checked").unwrap().unwrap();
        assert_eq!(stored.record_checksum, record_checksum(&stored).unwrap());
        database
            .conn
            .execute(
                "UPDATE aliases SET description = 'tampered' WHERE id = ?1",
                params![alias.id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            database.get_alias(alias.id),
            Err(AliasError::ChecksumMismatch)
        ));
        drop(database);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn supplied_wrong_checksums_are_rejected_on_insert_and_update() {
        let database = Database::open_in_memory().unwrap();
        let mut new_alias = AliasRecord {
            name: "bad-checksum".into(),
            executable: "tool".into(),
            ..Default::default()
        };
        new_alias.record_checksum = "not-the-record-checksum".into();
        assert!(matches!(
            database.insert_alias(&new_alias),
            Err(AliasError::ChecksumMismatch)
        ));

        let mut existing = database_alias("update-checksum");
        database.insert_alias(&existing).unwrap();
        existing.description = "changed".into();
        assert!(matches!(
            database.update_alias(&existing),
            Err(AliasError::ChecksumMismatch)
        ));
    }

    #[test]
    fn legacy_empty_checksum_is_rejected_when_read() {
        let database = Database::open_in_memory().unwrap();
        let id = Uuid::new_v4();
        let now = Utc::now();
        let legacy = AliasRecord {
            id,
            name: "legacy".into(),
            executable: "tool".into(),
            created_at: now,
            updated_at: now,
            ..Default::default()
        };
        database
            .conn
            .execute(
                "INSERT INTO aliases (id,name,name_folded,target_type,executable,fixed_args_json,pass_args,working_directory,environment_json,shells_json,enabled,advanced_shell_mode,tags_json,path_mode,path_origin,created_at,updated_at,record_checksum,revision) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
                params![
                    legacy.id.to_string(),
                    "legacy",
                    "legacy",
                    serde_json::to_string(&legacy.target_type).unwrap(),
                    "tool",
                    serde_json::to_string(&legacy.fixed_args).unwrap(),
                    legacy.pass_args,
                    legacy.working_directory,
                    serde_json::to_string(&legacy.environment).unwrap(),
                    serde_json::to_string(&legacy.shells).unwrap(),
                    legacy.enabled,
                    legacy.advanced_shell_mode,
                    serde_json::to_string(&legacy.tags).unwrap(),
                    serde_json::to_string(&legacy.path_mode).unwrap(),
                    serde_json::to_string(&legacy.path_origin).unwrap(),
                    legacy.created_at.to_rfc3339(),
                    legacy.updated_at.to_rfc3339(),
                    "",
                    legacy.revision,
                ],
            )
            .unwrap();
        assert!(matches!(
            database.get_alias_by_name("legacy"),
            Err(AliasError::ChecksumMismatch)
        ));
    }

    #[test]
    fn connection_pragmas_are_configured_for_durable_storage() {
        let database = Database::open_in_memory().unwrap();
        assert!(matches!(
            database
                .journal_mode()
                .unwrap()
                .to_ascii_lowercase()
                .as_str(),
            "wal" | "memory" | "delete"
        ));
        assert_eq!(database.synchronous_mode().unwrap(), 2);
        assert_eq!(database.busy_timeout_ms().unwrap(), 5000);
        assert!(database.foreign_keys_enabled().unwrap());
    }

    #[test]
    fn file_database_uses_wal_when_supported() {
        let root = temp_root("pragmas");
        let database = Database::open(root.join("aliases.db")).unwrap();
        assert!(matches!(
            database
                .journal_mode()
                .unwrap()
                .to_ascii_lowercase()
                .as_str(),
            "wal" | "delete"
        ));
        drop(database);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn migration_backup_is_created_before_reopening_existing_database() {
        let root = temp_root("backup");
        let path = root.join("aliases.db");
        drop(Database::open(&path).unwrap());
        drop(Database::open(&path).unwrap());
        let backups = std::fs::read_dir(root.join("backups/db"))
            .unwrap()
            .filter_map(Result::ok)
            .count();
        assert!(backups >= 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_on_newer_schema_preserves_the_existing_database_file() {
        let root = temp_root("schema-too-new");
        let path = root.join("aliases.db");
        let database = Database::open(&path).unwrap();
        database
            .conn
            .execute("PRAGMA user_version = 999", [])
            .unwrap();
        drop(database);
        assert!(matches!(
            Database::open(&path),
            Err(AliasError::SchemaTooNew)
        ));
        let reopened = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            reopened
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            999
        );
        drop(reopened);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn restore_after_failed_migration_restores_a_partially_migrated_database() {
        let root = temp_root("restore-partial");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("aliases.db");
        let backup = root.join("backup.db");
        {
            let connection = rusqlite::Connection::open(&backup).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE backup_marker(value TEXT); INSERT INTO backup_marker VALUES ('backup'); PRAGMA user_version = 0;",
                )
                .unwrap();
        }
        {
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE target_marker(value TEXT); INSERT INTO target_marker VALUES ('target'); PRAGMA user_version = 1;",
                )
                .unwrap();
        }

        // backup_version (0) < current (1) < CURRENT_VERSION (2): the only
        // shape that looks like a failed in-flight upgrade, so restore runs.
        restore_after_failed_migration(&path, &backup, 0);

        let restored = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            restored
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            0
        );
        let marker: String = restored
            .query_row("SELECT value FROM backup_marker", [], |row| row.get(0))
            .unwrap();
        assert_eq!(marker, "backup");
        assert_eq!(
            restored
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='target_marker'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0,
            "restore must replace the target schema with the backup"
        );
        drop(restored);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn restore_after_failed_migration_skips_current_or_newer_databases() {
        let root = temp_root("restore-skip");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("aliases.db");
        let backup = root.join("backup.db");
        {
            let connection = rusqlite::Connection::open(&backup).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE backup_marker(value TEXT); INSERT INTO backup_marker VALUES ('backup'); PRAGMA user_version = 1;",
                )
                .unwrap();
        }
        {
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE target_marker(value TEXT); INSERT INTO target_marker VALUES ('target'); PRAGMA user_version = 1;",
                )
                .unwrap();
        }

        let assert_target_intact = |expected_version: i64| {
            let connection = rusqlite::Connection::open(&path).unwrap();
            assert_eq!(
                connection
                    .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                expected_version
            );
            let marker: String = connection
                .query_row("SELECT value FROM target_marker", [], |row| row.get(0))
                .unwrap();
            assert_eq!(marker, "target");
            assert_eq!(
                connection
                    .query_row(
                        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='backup_marker'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )
                    .unwrap(),
                0
            );
        };

        // current == backup_version: the database is still at the snapshot's
        // version, so there is nothing a restore could recover.
        restore_after_failed_migration(&path, &backup, 1);
        assert_target_intact(1);

        // current == CURRENT_VERSION: another connection completed the
        // migration; restoring the old backup would clobber it.
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch("PRAGMA user_version = 2").unwrap();
        drop(connection);
        restore_after_failed_migration(&path, &backup, 0);
        assert_target_intact(2);

        // Newer schemas are never overwritten either.
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch("PRAGMA user_version = 999")
            .unwrap();
        drop(connection);
        restore_after_failed_migration(&path, &backup, 0);
        assert_target_intact(999);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn backup_step_loop_times_out_without_forward_progress() {
        let started = std::time::Instant::now();
        let result = run_backup_steps(
            || Ok(StepResult::More),
            || 256, // a restart without progress keeps the same page count
            Duration::from_millis(40),
            Duration::from_secs(5),
        );
        assert!(matches!(result, Err(AliasError::LockTimeout)));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "backup loop must stop at the stall deadline even while steps return More"
        );

        let mut steps = [
            StepResult::Busy,
            StepResult::More,
            StepResult::Locked,
            StepResult::Done,
        ]
        .into_iter();
        run_backup_steps(
            || Ok(steps.next().expect("scripted step")),
            || 0,
            Duration::from_secs(2),
            Duration::from_secs(10),
        )
        .unwrap();
    }

    #[test]
    fn backup_step_loop_allows_slow_progress_past_the_stall_timeout() {
        let remaining = std::cell::Cell::new(800);
        let started = std::time::Instant::now();
        let result = run_backup_steps(
            || {
                std::thread::sleep(Duration::from_millis(30));
                let current = remaining.get();
                if current > 0 {
                    remaining.set(current - 100);
                    Ok(StepResult::More)
                } else {
                    Ok(StepResult::Done)
                }
            },
            || remaining.get(),
            Duration::from_millis(200),
            Duration::from_secs(5),
        );
        result.unwrap();
        assert!(
            started.elapsed() > Duration::from_millis(200),
            "the copy must outlast the stall timeout while still progressing"
        );
    }

    #[test]
    fn backup_step_loop_enforces_the_overall_cap() {
        let remaining = std::cell::Cell::new(10_000);
        let started = std::time::Instant::now();
        let result = run_backup_steps(
            || {
                remaining.set(remaining.get() - 1);
                std::thread::sleep(Duration::from_millis(10));
                Ok(StepResult::More)
            },
            || remaining.get(),
            Duration::from_secs(60),
            Duration::from_millis(60),
        );
        assert!(matches!(result, Err(AliasError::LockTimeout)));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the overall cap must bound a copy that never finishes"
        );
    }

    #[test]
    fn open_lock_path_matches_the_manifest_deleted_by_purge() {
        assert_eq!(
            open_lock_path(Path::new("aliases.db")),
            PathBuf::from(DATABASE_OPEN_LOCK_FILE)
        );
    }

    #[test]
    fn open_existing_refuses_to_create_a_missing_database_or_open_lock() {
        let root = temp_root("open-existing-missing");
        let nested = root.join("nested");
        let path = nested.join("aliases.db");
        let error = Database::open_existing(&path)
            .err()
            .expect("a missing database must fail");
        assert!(
            matches!(&error, AliasError::Config(message) if message.contains("does not exist")),
            "{error}"
        );
        assert!(
            !nested.exists(),
            "missing parent directories are not created"
        );
        assert!(!path.exists(), "the database file must not be created");
        assert!(
            !nested.join(DATABASE_OPEN_LOCK_FILE).exists(),
            "the open lock file must not be created"
        );

        // An existing database opens normally and still creates backups.
        drop(Database::open(&path).unwrap());
        assert!(path.exists());
        assert!(nested.join(DATABASE_OPEN_LOCK_FILE).exists());
        let reopened = Database::open_existing(&path).unwrap();
        assert!(reopened.list_aliases().unwrap().is_empty());
        drop(reopened);
        let backups = std::fs::read_dir(nested.join("backups/db"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .count();
        assert!(backups >= 1, "existing opens keep the backup behaviour");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_creates_parent_directory_for_a_new_database() {
        let root = temp_root("parent");
        let path = root.join("nested").join("aliases.db");
        drop(Database::open(&path).unwrap());
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_state_round_trips_for_durable_doctor_reads() {
        let database = Database::open_in_memory().unwrap();
        let state = crate::model::ShellState {
            shell: crate::model::ShellKind::Bash,
            applied_revision: 1,
            file_checksum: "abc".into(),
            loader_installed: true,
            status: crate::model::ShellStatus::Stale,
            last_error: Some("generated file is old".into()),
        };
        database.upsert_shell_state(&state).unwrap();
        assert_eq!(database.shell_states().unwrap(), vec![state]);
    }

    #[test]
    fn auxiliary_shell_state_and_retired_names_are_stored() {
        let database = Database::open_in_memory().unwrap();
        let state = crate::model::ShellState {
            shell: crate::model::ShellKind::Bash,
            applied_revision: 1,
            file_checksum: "abc".into(),
            loader_installed: true,
            status: crate::model::ShellStatus::Ok,
            last_error: None,
        };
        database.upsert_shell_state(&state).unwrap();
        database
            .retire_name("old", &crate::model::ShellKind::Bash, 1)
            .unwrap();
        assert_eq!(
            database
                .managed_name_set(&crate::model::ShellKind::Bash)
                .unwrap()
                .retired,
            vec!["old"]
        );
        database
            .record_override("old", &crate::model::ShellKind::Bash, Some("fn"), true)
            .unwrap();
        assert_eq!(database.prune_retired_names(2).unwrap(), 1);
    }

    #[test]
    fn record_override_is_idempotent_per_name_and_shell_and_normalizes_shell() {
        use crate::model::ShellKind;

        let database = Database::open_in_memory().unwrap();
        database
            .record_override("gs", &ShellKind::Bash, Some("alias gs='git'"), true)
            .unwrap();
        // A second scan replaces the row instead of appending a duplicate.
        database
            .record_override("gs", &ShellKind::Bash, Some("alias gs='git status'"), true)
            .unwrap();
        let rows = database.overridden_definitions().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["shell"], "bash");
        assert_eq!(rows[0]["definition_kind"], "function");
        assert!(
            rows[0].get("original_definition").is_none(),
            "raw definitions must never cross the IPC boundary"
        );

        // A different shell is a distinct override.
        database
            .record_override("gs", &ShellKind::Zsh, None, false)
            .unwrap();
        let rows = database.overridden_definitions().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|row| row["shell"] == "zsh"));
        assert!(rows
            .iter()
            .all(|row| !row["shell"].as_str().unwrap().contains('"')));
        assert!(rows
            .iter()
            .all(|row| row.get("original_definition").is_none()));
    }

    #[test]
    fn replace_overrides_drops_rows_without_current_definitions() {
        use crate::model::ShellKind;

        let database = Database::open_in_memory().unwrap();
        let entries = vec![OverrideEntry {
            name: "gs".into(),
            shell: ShellKind::Bash,
            definition_kind: "alias".into(),
            recoverable: true,
        }];
        database.replace_overrides(&entries).unwrap();
        // A second identical scan keeps exactly one metadata row.
        database.replace_overrides(&entries).unwrap();
        let rows = database.overridden_definitions().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["definition_kind"], "alias");
        assert_eq!(rows[0]["shell"], "bash");
        assert!(rows[0].get("original_definition").is_none());

        // The definition disappeared from the rc file: the row must go away.
        database.replace_overrides(&[]).unwrap();
        assert!(database.overridden_definitions().unwrap().is_empty());
    }

    #[test]
    fn record_override_kind_round_trips_and_stays_unique() {
        use crate::model::ShellKind;

        let database = Database::open_in_memory().unwrap();
        database
            .record_override_kind("gs", &ShellKind::Bash, "alias", None, true)
            .unwrap();
        database
            .record_override_kind("gs", &ShellKind::Bash, "function", None, false)
            .unwrap();
        let rows = database.overridden_definitions().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["definition_kind"], "function");
        assert_eq!(rows[0]["recoverable"], false);
        assert!(rows[0].get("original_definition").is_none());
    }

    #[test]
    fn failed_transaction_rolls_back() {
        let mut database = Database::open_in_memory().unwrap();
        let result: Result<(), AliasError> = database.transaction(|transaction| {
            transaction
                .execute(
                    "INSERT INTO aliases (id,name,name_folded,target_type,executable,fixed_args_json,shells_json,created_at,updated_at) VALUES ('x','rollback','rollback','native_executable','tool','[]','[\"bash\"]',datetime('now'),datetime('now'))",
                    [],
                )
                .map_err(AliasError::from)?;
            Err(AliasError::InvalidAliasName)
        });
        assert!(result.is_err());
        assert!(database.get_alias_by_name("rollback").unwrap().is_none());
    }

    #[test]
    fn insert_aliases_atomic_rolls_back_every_record_on_failure() {
        let database = Database::open_in_memory().unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "taken".into(),
                executable: "git".into(),
                ..Default::default()
            })
            .unwrap();
        let first = AliasRecord {
            name: "first".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let duplicate = AliasRecord {
            name: "taken".into(),
            executable: "git".into(),
            ..Default::default()
        };
        assert!(database.insert_aliases_atomic(&[first, duplicate]).is_err());
        assert_eq!(
            database
                .list_aliases()
                .unwrap()
                .iter()
                .map(|alias| alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["taken"]
        );
    }

    #[test]
    fn open_read_only_reads_without_backups_or_writes() {
        let root = temp_root("readonly");
        let path = root.join("aliases.db");
        {
            let database = Database::open(&path).unwrap();
            database
                .insert_alias(&AliasRecord {
                    name: "gs".into(),
                    executable: "git".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        let database = Database::open_read_only(&path).unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
        assert!(!root.join("backups/db").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_without_backup_reads_and_writes_without_creating_or_rotating_backups() {
        let root = temp_root("no-backup");
        let path = root.join("aliases.db");
        {
            let database = Database::open(&path).unwrap();
            database
                .insert_alias(&AliasRecord {
                    name: "gs".into(),
                    executable: "git".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        // A second startup open creates the backup history we must not touch.
        drop(Database::open(&path).unwrap());
        let dir = root.join("backups/db");
        let before = std::fs::read_dir(&dir).unwrap().count();
        assert!(before >= 1, "startup open should have written a backup");

        for index in 0..3 {
            let database = Database::open_without_backup(&path).unwrap();
            assert_eq!(database.busy_timeout_ms().unwrap(), 5000);
            assert!(database.foreign_keys_enabled().unwrap());
            assert_eq!(database.synchronous_mode().unwrap(), 2);
            assert!(matches!(
                database
                    .journal_mode()
                    .unwrap()
                    .to_ascii_lowercase()
                    .as_str(),
                "wal" | "delete"
            ));
            database
                .insert_alias(&AliasRecord {
                    name: format!("worker-{index}"),
                    executable: "tool".into(),
                    ..Default::default()
                })
                .unwrap();
        }

        let after = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(
            after, before,
            "worker opens must neither create nor rotate database backups"
        );
        let check = Database::open_without_backup(&path).unwrap();
        assert_eq!(check.list_aliases().unwrap().len(), 4);
        drop(check);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_without_backup_still_rejects_a_newer_schema_without_creating_backups() {
        let root = temp_root("no-backup-schema");
        let path = root.join("aliases.db");
        let database = Database::open(&path).unwrap();
        database
            .conn
            .execute("PRAGMA user_version = 999", [])
            .unwrap();
        drop(database);
        let dir = root.join("backups/db");
        let before = std::fs::read_dir(&dir).map(|it| it.count()).unwrap_or(0);
        assert!(matches!(
            Database::open_without_backup(&path),
            Err(AliasError::SchemaTooNew)
        ));
        let after = std::fs::read_dir(&dir).map(|it| it.count()).unwrap_or(0);
        assert_eq!(after, before);
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn open_without_backup_rejects_missing_or_older_schema_without_writing() {
        let root = temp_root("no-backup-old");
        // Missing file: never create it implicitly.
        let missing = root.join("missing.db");
        assert!(Database::open_without_backup(&missing).is_err());
        assert!(!missing.exists());

        // Older schema: reject before any journal-mode/migration write.
        let path = root.join("aliases.db");
        let database = Database::open(&path).unwrap();
        database
            .conn
            .execute("PRAGMA user_version = 1", [])
            .unwrap();
        drop(database);
        let dir = root.join("backups/db");
        let before = std::fs::read_dir(&dir).map(|it| it.count()).unwrap_or(0);
        let connection = Connection::open(&path).unwrap();
        let version_before: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        drop(connection);
        let error = Database::open_without_backup(&path).err().unwrap();
        assert!(
            error.to_string().contains("older"),
            "clear old-schema error expected: {error}"
        );
        let connection = Connection::open(&path).unwrap();
        let version_after: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version_before, 1);
        assert_eq!(version_after, 1, "worker open must not migrate in place");
        drop(connection);
        let after = std::fs::read_dir(&dir).map(|it| it.count()).unwrap_or(0);
        assert_eq!(after, before, "no backup created or rotated");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn in_memory_database_reports_no_reliability_error() {
        let database = Database::open_in_memory().unwrap();
        assert!(database.root().is_none());
        assert!(database.reliability_error().is_none());
    }

    #[test]
    fn file_database_reliability_error_matches_the_filesystem_mapping() {
        let root = temp_root("reliability");
        let database = Database::open(root.join("aliases.db")).unwrap();
        let filesystem = database.root().expect("file databases know their root");
        let expected =
            reliability_error_for(crate::config::filesystem_reliability(filesystem)).is_some();
        assert_eq!(database.reliability_error().is_some(), expected);
        drop(database);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn fallback_delete_reliability_maps_to_unreliable_filesystem() {
        use crate::config::FilesystemReliability;
        assert!(matches!(
            reliability_error_for(FilesystemReliability::FallbackDelete),
            Some(AliasError::UnreliableFilesystem)
        ));
        assert!(reliability_error_for(FilesystemReliability::Reliable).is_none());
        assert!(reliability_error_for(FilesystemReliability::Unknown).is_none());
    }

    fn backup_names(directory: &Path) -> std::collections::BTreeSet<String> {
        std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_file())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn reopening_a_database_rotates_old_backups_to_the_configured_limit() {
        let root = temp_root("rotate");
        let path = root.join("aliases.db");
        {
            let database = Database::open(&path).unwrap();
            database
                .insert_alias(&AliasRecord {
                    name: "kept".into(),
                    executable: "git".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        let mut config = crate::config::AppConfig::default();
        config.backups.db_keep = 2;
        config
            .save(&crate::config::AppPaths { root: root.clone() })
            .unwrap();
        let backups = root.join("backups/db");
        std::fs::create_dir_all(&backups).unwrap();
        for index in 0..10 {
            std::fs::write(backups.join(format!("aliases-fake-{index}.db")), "fake").unwrap();
        }
        let before = backup_names(&backups);
        let database = Database::open(&path).unwrap();
        let after = backup_names(&backups);
        assert_eq!(
            after.len(),
            2,
            "expected exactly db_keep (2) backups, found {after:?}"
        );
        let fresh = after
            .iter()
            .find(|name| !before.contains(*name))
            .expect("the newly created backup must be retained");
        assert!(fresh.starts_with("aliases-") && fresh.ends_with(".db"));
        assert_eq!(
            database
                .get_alias_by_name("kept")
                .unwrap()
                .map(|alias| alias.name),
            Some("kept".to_string())
        );
        drop(database);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_migration_does_not_prune_existing_backups() {
        let root = temp_root("corrupt");
        let path = root.join("aliases.db");
        let database = Database::open(&path).unwrap();
        database
            .conn
            .execute("PRAGMA user_version = 999", [])
            .unwrap();
        drop(database);
        let backups = root.join("backups/db");
        std::fs::create_dir_all(&backups).unwrap();
        let mut seeded = std::collections::BTreeSet::new();
        for index in 0..10 {
            let name = format!("aliases-good-{index}.db");
            std::fs::write(backups.join(&name), "good").unwrap();
            seeded.insert(name);
        }
        assert!(matches!(
            Database::open(&path),
            Err(AliasError::SchemaTooNew)
        ));
        let after = backup_names(&backups);
        assert!(
            seeded.is_subset(&after),
            "a failed open pruned good backups: {after:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bundled_sqlite_contains_the_wal_reset_corruption_fix() {
        let database = Database::open_in_memory().unwrap();
        let version: String = database
            .conn
            .query_row("SELECT sqlite_version()", [], |row| row.get(0))
            .unwrap();
        let parts = version
            .split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>();
        let tuple = (
            *parts.first().unwrap_or(&0),
            *parts.get(1).unwrap_or(&0),
            *parts.get(2).unwrap_or(&0),
        );
        assert!(
            tuple >= (3, 51, 3),
            "bundled SQLite {version} predates the WAL-reset database corruption fix (>=3.51.3 required)"
        );
    }

    #[test]
    fn import_aliases_atomic_rolls_back_mid_batch_conflicts() {
        let database = Database::open_in_memory().unwrap();
        let mut first = AliasRecord {
            name: "one".into(),
            executable: "first".into(),
            ..Default::default()
        };
        first.record_checksum = record_checksum(&first).unwrap();
        let mut duplicate = AliasRecord {
            name: "one".into(),
            executable: "second".into(),
            ..Default::default()
        };
        duplicate.record_checksum = record_checksum(&duplicate).unwrap();
        assert!(database
            .import_aliases_atomic(&[first, duplicate], &BTreeMap::new())
            .is_err());
        assert!(database.list_aliases().unwrap().is_empty());
    }

    #[test]
    fn import_aliases_atomic_does_not_overwrite_a_row_inserted_after_preview() {
        let database = Database::open_in_memory().unwrap();
        let mut winner = AliasRecord {
            name: "one".into(),
            executable: "external".into(),
            ..Default::default()
        };
        winner.record_checksum = record_checksum(&winner).unwrap();
        database.insert_alias(&winner).unwrap();
        let mut incoming = AliasRecord {
            name: "one".into(),
            executable: "imported".into(),
            ..Default::default()
        };
        incoming.record_checksum = record_checksum(&incoming).unwrap();
        // Preview saw no row for "one"; another front end inserted `winner`
        // before our BEGIN IMMEDIATE. Inserting must conflict, not update.
        assert!(matches!(
            database.import_aliases_atomic(&[incoming], &BTreeMap::new()),
            Err(AliasError::ExactNameConflict(name)) if name == "one"
        ));
        assert_eq!(
            database
                .get_alias_by_name("one")
                .unwrap()
                .unwrap()
                .executable,
            "external"
        );
    }

    #[test]
    fn import_aliases_atomic_overwrite_updates_existing_rows() {
        let database = Database::open_in_memory().unwrap();
        let mut original = AliasRecord {
            name: "gs".into(),
            executable: "old".into(),
            shells: vec![ShellKind::Bash, ShellKind::Zsh],
            ..Default::default()
        };
        original.record_checksum = record_checksum(&original).unwrap();
        database.insert_alias(&original).unwrap();
        let mut incoming = original.clone();
        incoming.id = Uuid::new_v4();
        incoming.executable = "new".into();
        incoming.shells = vec![ShellKind::Bash];
        incoming.record_checksum = record_checksum(&incoming).unwrap();
        let overwrite = BTreeMap::from([("gs".to_string(), original.id)]);
        database
            .import_aliases_atomic(std::slice::from_ref(&incoming), &overwrite)
            .unwrap();
        let saved = database.get_alias(original.id).unwrap().unwrap();
        assert_eq!(saved.id, original.id);
        assert_eq!(saved.executable, "new");
        assert_eq!(saved.revision, original.revision + 1);
        assert!(database.get_alias(incoming.id).unwrap().is_none());
        assert_eq!(database.list_aliases().unwrap().len(), 1);
        let zsh = database.managed_name_set(&ShellKind::Zsh).unwrap();
        assert_eq!(zsh.retired, vec!["gs".to_string()]);
    }

    #[test]
    fn map_constraint_separates_busy_constraints_and_other_database_errors() {
        let busy = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::DatabaseBusy,
                extended_code: 5,
            },
            Some("database is locked".into()),
        );
        assert!(matches!(map_constraint(busy), AliasError::LockTimeout));

        let locked = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::DatabaseLocked,
                extended_code: 6,
            },
            Some("database table is locked".into()),
        );
        assert!(matches!(map_constraint(locked), AliasError::LockTimeout));

        let constraint = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::ConstraintViolation,
                extended_code: 2067,
            },
            Some("UNIQUE constraint failed: aliases.name".into()),
        );
        assert!(matches!(
            map_constraint(constraint),
            AliasError::AliasConflict(message) if message.contains("UNIQUE constraint failed")
        ));

        for code in [
            rusqlite::ErrorCode::ReadOnly,
            rusqlite::ErrorCode::DatabaseCorrupt,
            rusqlite::ErrorCode::DiskFull,
        ] {
            let error = rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error {
                    code,
                    extended_code: 0,
                },
                Some("other failure".into()),
            );
            assert!(
                matches!(map_constraint(error), AliasError::Database(_)),
                "{code:?} must stay a database error"
            );
        }

        let type_error = rusqlite::Error::InvalidQuery;
        assert!(matches!(
            map_constraint(type_error),
            AliasError::Database(_)
        ));
    }

    #[test]
    fn map_constraint_maps_a_real_sqlite_unique_violation_to_alias_conflict() {
        let database = Database::open_in_memory().unwrap();
        database
            .conn
            .execute_batch(
                "CREATE TABLE unique_probe (name TEXT UNIQUE);
                 INSERT INTO unique_probe (name) VALUES ('dup');",
            )
            .unwrap();
        // Bypass insert_alias's friendly name pre-check so SQLite itself emits
        // the UNIQUE constraint error that map_constraint classifies.
        let error = database
            .conn
            .execute("INSERT INTO unique_probe (name) VALUES ('dup')", [])
            .unwrap_err();
        let mapped = map_constraint(error);
        assert!(
            matches!(&mapped, AliasError::AliasConflict(message) if message.contains("UNIQUE constraint failed")),
            "{mapped}"
        );
    }
}
