//! Concurrency and snapshot regressions for the shared SQLite database.
//!
//! GUI startup issues several Tauri commands at once (`list_aliases`,
//! `tag_counts`, ...), and each one opens the same database file. These tests
//! exercise the core `Database::open` path from many threads and from
//! independent processes against fresh, v1 and already-migrated databases.
//! Every test uses an isolated temp directory and never touches a real config
//! root.

use aliasmgr_core::{
    config::{AppConfig, AppPaths},
    error::AliasError,
    migrations::{CURRENT_VERSION, INITIAL, RESTRICTION},
    model::{record_checksum, AliasRecord},
    storage::Database,
};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Barrier},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "aliasmgr-db-concurrency-{label}-{}-{}-{sequence}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn checked_alias(name: &str) -> AliasRecord {
    let mut alias = AliasRecord {
        name: name.into(),
        executable: "tool".into(),
        ..Default::default()
    };
    alias.record_checksum = record_checksum(&alias).unwrap();
    alias
}

fn sha256_hex(sql: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(sql.as_bytes());
    format!("{:x}", digest.finalize())
}

fn schema_migrations(connection: &Connection) -> Vec<(i64, String)> {
    let mut statement = connection
        .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn backup_files(root: &Path) -> Vec<PathBuf> {
    let directory = root.join("backups/db");
    let Ok(entries) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// Creates a schema-v1 database with one persisted alias and the legacy
/// migration bookkeeping row used by the v1 upgrade test.
fn seed_v1_database(path: &Path, alias: &AliasRecord) {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(INITIAL).unwrap();
    connection
        .execute(
            "INSERT INTO schema_migrations(version, applied_at, checksum) VALUES (1, datetime('now'), 'legacy')",
            [],
        )
        .unwrap();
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
    connection.execute_batch("PRAGMA user_version = 1").unwrap();
}

fn alias_columns(connection: &Connection) -> Vec<String> {
    let mut statement = connection.prepare("PRAGMA table_info(aliases)").unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn raw_user_version(path: &Path) -> i64 {
    let connection = Connection::open(path).unwrap();
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

const FRESH_THREADS: usize = 8;
const FRESH_ROUNDS: usize = 4;

#[test]
fn concurrent_open_of_fresh_database_succeeds_and_migrates_once() {
    for round in 0..FRESH_ROUNDS {
        let root = TempDir::new(&format!("fresh-{round}"));
        let path = root.path.join("aliases.db");
        let barrier = Arc::new(Barrier::new(FRESH_THREADS));
        let handles: Vec<_> = (0..FRESH_THREADS)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                let path = path.clone();
                thread::spawn(move || {
                    barrier.wait();
                    match Database::open(&path) {
                        Ok(database) => Ok((
                            database.schema_version().unwrap(),
                            database.journal_mode().unwrap(),
                            database.synchronous_mode().unwrap(),
                            database.busy_timeout_ms().unwrap(),
                            database.foreign_keys_enabled().unwrap(),
                        )),
                        Err(error) => Err(error.to_string()),
                    }
                })
            })
            .collect();

        let mut failures = Vec::new();
        for handle in handles {
            match handle.join().expect("open thread panicked") {
                Ok((version, journal, synchronous, busy_timeout, foreign_keys)) => {
                    assert_eq!(version, CURRENT_VERSION, "round {round}");
                    // WAL is preferred, with the documented DELETE fallback on
                    // filesystems where SQLite cannot enable it.
                    assert!(
                        matches!(journal.to_ascii_lowercase().as_str(), "wal" | "delete"),
                        "round {round}: unexpected journal mode {journal}"
                    );
                    assert_eq!(synchronous, 2, "round {round}");
                    assert_eq!(busy_timeout, 5000, "round {round}");
                    assert!(foreign_keys, "round {round}");
                }
                Err(error) => failures.push(error),
            }
        }
        assert!(
            failures.is_empty(),
            "round {round}: concurrent Database::open failed: {failures:?}"
        );

        let database = Database::open(&path).unwrap();
        assert_eq!(database.schema_version().unwrap(), CURRENT_VERSION);
        let applied = schema_migrations(&database.conn);
        assert_eq!(
            applied,
            vec![(1, sha256_hex(INITIAL)), (2, sha256_hex(RESTRICTION)),],
            "round {round}: pending migrations must be recorded exactly once with their checksums"
        );

        let backups = backup_files(&root.path);
        assert!(
            !backups.is_empty(),
            "round {round}: reopen must leave backups"
        );
        assert!(
            backups.len() <= AppConfig::default().backups.db_keep,
            "round {round}: rotation must keep at most db_keep backups: {backups:?}"
        );
        for backup in &backups {
            let snapshot = Database::open_read_only(backup).unwrap_or_else(|error| {
                panic!(
                    "round {round}: backup {} is not a readable snapshot: {error}",
                    backup.display()
                )
            });
            assert_eq!(
                snapshot.schema_version().unwrap(),
                CURRENT_VERSION,
                "round {round}: backup {} is not a complete migrated snapshot",
                backup.display()
            );
            assert!(snapshot.list_aliases().unwrap().is_empty());
        }

        // The database stays writable after the startup race.
        let alias = checked_alias("after-race");
        database.insert_alias(&alias).unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
    }
}

#[test]
fn concurrent_open_upgrades_v1_database_once_and_preserves_data() {
    let root = TempDir::new("v1-upgrade");
    let path = root.path.join("aliases.db");
    let alias = checked_alias("legacy");
    seed_v1_database(&path, &alias);
    assert_eq!(raw_user_version(&path), 1);
    assert!(!alias_columns(&Connection::open(&path).unwrap()).contains(&"restriction_json".into()));

    let barrier = Arc::new(Barrier::new(FRESH_THREADS));
    let handles: Vec<_> = (0..FRESH_THREADS)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            thread::spawn(move || {
                barrier.wait();
                match Database::open(&path) {
                    Ok(database) => Ok(database.schema_version().unwrap()),
                    Err(error) => Err(error.to_string()),
                }
            })
        })
        .collect();

    let mut failures = Vec::new();
    for handle in handles {
        match handle.join().expect("upgrade thread panicked") {
            Ok(version) => assert_eq!(version, CURRENT_VERSION),
            Err(error) => failures.push(error),
        }
    }
    assert!(
        failures.is_empty(),
        "concurrent v1 upgrade failed: {failures:?}"
    );

    let database = Database::open(&path).unwrap();
    assert_eq!(database.schema_version().unwrap(), CURRENT_VERSION);
    assert_eq!(
        schema_migrations(&database.conn),
        vec![(1, "legacy".to_string()), (2, sha256_hex(RESTRICTION))],
        "the v1 migration row must be preserved and v2 applied once"
    );
    let columns = alias_columns(&database.conn);
    assert_eq!(
        columns
            .iter()
            .filter(|column| *column == "restriction_json")
            .count(),
        1,
        "v2 migration must add the column exactly once: {columns:?}"
    );
    let stored = database
        .get_alias(alias.id)
        .unwrap()
        .expect("legacy row must survive the upgrade");
    assert_eq!(stored.name, "legacy");
    assert_eq!(stored.restriction, None);

    for backup in backup_files(&root.path) {
        let snapshot = Database::open_read_only(&backup)
            .unwrap_or_else(|error| panic!("backup {} is unreadable: {error}", backup.display()));
        let version = snapshot.schema_version().unwrap();
        assert!(
            version == 1 || version == CURRENT_VERSION,
            "unexpected backup schema version {version} in {}",
            backup.display()
        );
        let names: Vec<String> = snapshot
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| alias.name)
            .collect();
        assert_eq!(
            names,
            vec!["legacy".to_string()],
            "backup {} lost the legacy row",
            backup.display()
        );
    }
}

const PROCESS_HELPER_TEST: &str = "process_open_helper_entry";

/// Child-process entry point used by the multi-process open test. It is a
/// no-op during a normal test run (the driver env var is absent).
#[test]
fn process_open_helper_entry() {
    let Ok(target) = std::env::var("ALIASMGR_PROC_OPEN_TARGET") else {
        return;
    };
    let start_ms: u64 = std::env::var("ALIASMGR_PROC_OPEN_START_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    if start_ms > now_ms {
        thread::sleep(Duration::from_millis(start_ms - now_ms));
    }
    let alias_name = std::env::var("ALIASMGR_PROC_OPEN_ALIAS").expect("alias env var");
    let database =
        Database::open(&target).unwrap_or_else(|error| panic!("child open failed: {error}"));
    assert_eq!(database.schema_version().unwrap(), CURRENT_VERSION);
    let alias = checked_alias(&alias_name);
    database
        .insert_alias(&alias)
        .unwrap_or_else(|error| panic!("child insert failed: {error}"));
}

#[test]
fn concurrent_open_from_separate_processes_shares_one_database() {
    const CHILDREN: usize = 4;
    let root = TempDir::new("processes");
    let path = root.path.join("aliases.db");
    let exe = std::env::current_exe().unwrap();
    let start_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 1500;

    let children: Vec<_> = (0..CHILDREN)
        .map(|index| {
            Command::new(&exe)
                .arg("--exact")
                .arg(PROCESS_HELPER_TEST)
                .arg("--nocapture")
                .arg("--test-threads=1")
                .env("ALIASMGR_PROC_OPEN_TARGET", &path)
                .env("ALIASMGR_PROC_OPEN_START_MS", start_ms.to_string())
                .env("ALIASMGR_PROC_OPEN_ALIAS", format!("proc-{index}"))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();

    let mut failures = Vec::new();
    for (index, child) in children.into_iter().enumerate() {
        let output = child.wait_with_output().unwrap();
        if !output.status.success() {
            failures.push(format!(
                "child {index} exited with {:?}\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "concurrent process open failed:\n{}",
        failures.join("\n---\n")
    );

    let database = Database::open(&path).unwrap();
    assert_eq!(database.schema_version().unwrap(), CURRENT_VERSION);
    assert_eq!(
        schema_migrations(&database.conn),
        vec![(1, sha256_hex(INITIAL)), (2, sha256_hex(RESTRICTION))]
    );
    let names: Vec<String> = database
        .list_aliases()
        .unwrap()
        .into_iter()
        .map(|alias| alias.name)
        .collect();
    assert_eq!(
        names,
        vec![
            "proc-0".to_string(),
            "proc-1".to_string(),
            "proc-2".to_string(),
            "proc-3".to_string()
        ],
        "every process write must survive concurrent startup"
    );
    for backup in backup_files(&root.path) {
        let snapshot = Database::open_read_only(&backup)
            .unwrap_or_else(|error| panic!("backup {} is unreadable: {error}", backup.display()));
        assert_eq!(
            snapshot.schema_version().unwrap(),
            CURRENT_VERSION,
            "backup {} was captured from an incomplete database",
            backup.display()
        );
    }
}

#[test]
fn reopen_backup_captures_wal_only_committed_data() {
    let root = TempDir::new("wal-backup");
    let path = root.path.join("aliases.db");
    let writer = Database::open(&path).unwrap();
    let journal = writer.journal_mode().unwrap().to_ascii_lowercase();
    if journal != "wal" {
        // WAL is preferred but not required (for example SMB/NFS temp roots
        // fall back to DELETE); the WAL-only premise only exists in WAL mode.
        eprintln!(
            "skipping reopen_backup_captures_wal_only_committed_data: journal_mode={journal}"
        );
        return;
    }
    let alias = checked_alias("wal-only");
    writer.insert_alias(&alias).unwrap();

    // Keep the writer connection open: the committed row lives in the WAL and
    // has not been checkpointed into the main database file yet. The backup
    // taken by a second open must still be a complete snapshot.
    let reader = Database::open(&path).unwrap();
    assert_eq!(
        reader.get_alias_by_name("wal-only").unwrap().unwrap().id,
        alias.id
    );
    let backups = backup_files(&root.path);
    assert_eq!(backups.len(), 1, "expected one backup: {backups:?}");
    let snapshot = Database::open_read_only(&backups[0])
        .unwrap_or_else(|error| panic!("backup is unreadable: {error}"));
    let names: Vec<String> = snapshot
        .list_aliases()
        .unwrap()
        .into_iter()
        .map(|alias| alias.name)
        .collect();
    assert_eq!(
        names,
        vec!["wal-only".to_string()],
        "backup {} is missing committed WAL data",
        backups[0].display()
    );
    drop(snapshot);
    drop(reader);
    drop(writer);
}

#[test]
fn concurrent_reopens_rotate_backups_without_losing_snapshots() {
    const REOPENS: usize = 6;
    const KEEP: usize = 3;
    let root = TempDir::new("rotate");
    let path = root.path.join("aliases.db");
    {
        let database = Database::open(&path).unwrap();
        database.insert_alias(&checked_alias("kept")).unwrap();
    }
    let mut config = AppConfig::default();
    config.backups.db_keep = KEEP;
    config
        .save(&AppPaths {
            root: root.path.clone(),
        })
        .unwrap();

    let barrier = Arc::new(Barrier::new(REOPENS));
    let handles: Vec<_> = (0..REOPENS)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            thread::spawn(move || {
                barrier.wait();
                match Database::open(&path) {
                    Ok(database) => {
                        let names: Vec<String> = database
                            .list_aliases()
                            .unwrap()
                            .into_iter()
                            .map(|alias| alias.name)
                            .collect();
                        assert_eq!(names, vec!["kept".to_string()]);
                        database.schema_version().unwrap()
                    }
                    Err(error) => panic!("concurrent reopen failed: {error}"),
                }
            })
        })
        .collect();
    for handle in handles {
        assert_eq!(
            handle.join().expect("reopen thread panicked"),
            CURRENT_VERSION
        );
    }

    let backups = backup_files(&root.path);
    assert_eq!(
        backups.len(),
        KEEP,
        "rotation must keep exactly db_keep backups: {backups:?}"
    );
    let names: BTreeSet<String> = backups
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names.len(),
        KEEP,
        "backup names must be unique: {backups:?}"
    );
    for backup in &backups {
        let snapshot = Database::open_read_only(backup)
            .unwrap_or_else(|error| panic!("backup {} is unreadable: {error}", backup.display()));
        assert_eq!(snapshot.schema_version().unwrap(), CURRENT_VERSION);
        let aliases = snapshot.list_aliases().unwrap();
        assert_eq!(
            aliases
                .iter()
                .map(|alias| alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["kept"],
            "backup {} lost the existing row",
            backup.display()
        );
    }
}

#[test]
fn reopen_and_backup_work_for_long_paths() {
    let base = TempDir::new("long-path");
    // Two 120-char components stay below the 255-char component limit while
    // pushing both the database and backup paths past 260 chars even when the
    // ambient temp directory is as short as `C:\tmp`.
    let root = base.path.join("d".repeat(120)).join("e".repeat(120));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("aliases.db");
    if cfg!(windows) {
        assert!(
            path.as_os_str().len() > 260,
            "long-path test database path is too short: {}",
            path.display()
        );
    }

    let writer = Database::open(&path).unwrap();
    let alias = checked_alias("long-path");
    writer.insert_alias(&alias).unwrap();

    let reader = Database::open(&path).unwrap();
    assert_eq!(
        reader.get_alias_by_name("long-path").unwrap().unwrap().id,
        alias.id
    );
    let backups = backup_files(&root);
    assert_eq!(backups.len(), 1, "expected one backup: {backups:?}");
    if cfg!(windows) {
        assert!(
            backups[0].as_os_str().len() > 260,
            "long-path test backup path is too short: {}",
            backups[0].display()
        );
    }
    let snapshot = Database::open_read_only(&backups[0])
        .unwrap_or_else(|error| panic!("backup is unreadable: {error}"));
    assert_eq!(
        snapshot
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| alias.name)
            .collect::<Vec<_>>(),
        vec!["long-path".to_string()]
    );
    drop(snapshot);
    drop(reader);
    drop(writer);
}

#[test]
fn concurrent_open_on_newer_schema_is_rejected_without_clobbering() {
    const THREADS: usize = 6;
    let root = TempDir::new("too-new");
    let path = root.path.join("aliases.db");
    {
        let database = Database::open(&path).unwrap();
        database
            .conn
            .execute("PRAGMA user_version = 999", [])
            .unwrap();
    }
    let backups_dir = root.path.join("backups/db");
    fs::create_dir_all(&backups_dir).unwrap();
    let mut seeded = BTreeSet::new();
    for index in 0..8 {
        let name = format!("aliases-good-{index}.db");
        fs::write(backups_dir.join(&name), "good").unwrap();
        seeded.insert(name);
    }

    let barrier = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            thread::spawn(move || {
                barrier.wait();
                match Database::open(&path) {
                    Err(AliasError::SchemaTooNew) => None,
                    Ok(_) => Some("unexpected successful open".to_string()),
                    Err(error) => Some(error.to_string()),
                }
            })
        })
        .collect();
    let failures: Vec<_> = handles
        .into_iter()
        .filter_map(|handle| handle.join().expect("schema-too-new thread panicked"))
        .collect();
    assert!(
        failures.is_empty(),
        "newer schemas must fail with SchemaTooNew only: {failures:?}"
    );
    assert_eq!(raw_user_version(&path), 999);
    let after: BTreeSet<String> = backup_files(&root.path)
        .into_iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(
        seeded.is_subset(&after),
        "a failed open pruned existing backups: {after:?}"
    );
    let connection = Connection::open(&path).unwrap();
    assert!(alias_columns(&connection).contains(&"restriction_json".to_string()));
}
