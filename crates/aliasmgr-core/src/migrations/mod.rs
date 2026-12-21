use crate::error::AliasError;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: i64 = 2;
pub const INITIAL: &str = include_str!("0001_initial.sql");
pub const RESTRICTION: &str = include_str!("0002_restriction.sql");

/// Ordered migrations. Each entry is applied once, in order, when the database
/// is older than the entry's version. A v1 database therefore runs only the
/// restriction migration instead of replaying `0001_initial.sql`.
const MIGRATIONS: &[(i64, &str)] = &[(1, INITIAL), (2, RESTRICTION)];

pub fn migrate(connection: &Connection) -> Result<(), AliasError> {
    let current: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current > CURRENT_VERSION {
        return Err(AliasError::SchemaTooNew);
    }
    if current == CURRENT_VERSION {
        return Ok(());
    }
    // Another connection or process can migrate the same file between the
    // fast-path read above and this write lock. BEGIN IMMEDIATE serializes
    // writers (respecting busy_timeout), and user_version is re-read inside
    // the transaction so every pending migration is applied exactly once.
    // A deferred transaction could instead read the old version, then fail its
    // first write with SQLITE_BUSY or duplicate `schema_migrations` rows.
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)?;
    let current: i64 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current > CURRENT_VERSION {
        return Err(AliasError::SchemaTooNew);
    }
    for (version, sql) in MIGRATIONS.iter().filter(|(version, _)| *version > current) {
        transaction.execute_batch(sql)?;
        let mut digest = Sha256::new();
        digest.update(sql.as_bytes());
        let checksum = format!("{:x}", digest.finalize());
        transaction.execute(
            "INSERT INTO schema_migrations(version, applied_at, checksum) VALUES (?1, datetime('now'), ?2)",
            rusqlite::params![version, checksum],
        )?;
    }
    if current < CURRENT_VERSION {
        transaction.execute_batch(&format!("PRAGMA user_version = {CURRENT_VERSION}"))?;
    }
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_schema_is_rejected_without_creating_tables() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("PRAGMA user_version = 999")
            .unwrap();
        assert!(matches!(
            migrate(&connection),
            Err(AliasError::SchemaTooNew)
        ));
        assert!(
            connection
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='aliases'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap()
                == 0
        );
    }

    fn applied_versions(connection: &Connection) -> Vec<i64> {
        let mut statement = connection
            .prepare("SELECT version FROM schema_migrations ORDER BY version")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn user_version(connection: &Connection) -> i64 {
        connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    fn checksum(sql: &str) -> String {
        let mut digest = Sha256::new();
        digest.update(sql.as_bytes());
        format!("{:x}", digest.finalize())
    }

    fn temp_database_path(label: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-migrations-{label}-{}-{}-{sequence}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root.join("aliases.db")
    }

    /// Opens `threads` independent connections before releasing them together
    /// so every connection observes the same initial schema state.
    fn concurrent_migrate(path: &std::path::Path, threads: usize) -> Vec<Result<(), AliasError>> {
        use std::sync::{Arc, Barrier};
        let connections: Vec<Connection> = (0..threads)
            .map(|_| {
                let connection = Connection::open(path).unwrap();
                connection
                    .execute_batch("PRAGMA busy_timeout = 5000;")
                    .unwrap();
                connection
            })
            .collect();
        let barrier = Arc::new(Barrier::new(threads));
        let handles: Vec<_> = connections
            .into_iter()
            .map(|connection| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    migrate(&connection)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("migrate thread panicked"))
            .collect()
    }

    #[test]
    fn fresh_database_records_every_migration() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        assert_eq!(applied_versions(&connection), vec![1, 2]);
        assert_eq!(user_version(&connection), CURRENT_VERSION);
        let checksums: Vec<(i64, String)> = connection
            .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            checksums,
            vec![(1, checksum(INITIAL)), (2, checksum(RESTRICTION))]
        );
    }

    #[test]
    fn concurrent_migrate_on_fresh_file_applies_each_migration_once() {
        let path = temp_database_path("fresh");
        let results = concurrent_migrate(&path, 8);
        let failures: Vec<_> = results
            .into_iter()
            .filter_map(|result| result.err().map(|error| error.to_string()))
            .collect();
        assert!(
            failures.is_empty(),
            "concurrent migrate failed: {failures:?}"
        );
        let connection = Connection::open(&path).unwrap();
        assert_eq!(applied_versions(&connection), vec![1, 2]);
        assert_eq!(user_version(&connection), CURRENT_VERSION);
        drop(connection);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn concurrent_migrate_on_v1_file_upgrades_once_and_preserves_history() {
        let path = temp_database_path("v1");
        {
            let connection = Connection::open(&path).unwrap();
            connection.execute_batch(INITIAL).unwrap();
            connection
                .execute(
                    "INSERT INTO schema_migrations(version, applied_at, checksum) VALUES (1, datetime('now'), 'legacy')",
                    [],
                )
                .unwrap();
            connection.execute_batch("PRAGMA user_version = 1").unwrap();
        }
        let results = concurrent_migrate(&path, 8);
        let failures: Vec<_> = results
            .into_iter()
            .filter_map(|result| result.err().map(|error| error.to_string()))
            .collect();
        assert!(
            failures.is_empty(),
            "concurrent v1 upgrade failed: {failures:?}"
        );
        let connection = Connection::open(&path).unwrap();
        assert_eq!(applied_versions(&connection), vec![1, 2]);
        assert_eq!(user_version(&connection), CURRENT_VERSION);
        let legacy_checksum: String = connection
            .query_row(
                "SELECT checksum FROM schema_migrations WHERE version = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(legacy_checksum, "legacy");
        let columns: Vec<String> = connection
            .prepare("PRAGMA table_info(aliases)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            columns
                .iter()
                .filter(|column| *column == "restriction_json")
                .count(),
            1,
            "restriction column must be added exactly once: {columns:?}"
        );
        drop(connection);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn concurrent_migrate_on_newer_schema_is_rejected_without_writes() {
        let path = temp_database_path("too-new");
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch("PRAGMA user_version = 999")
                .unwrap();
        }
        let results = concurrent_migrate(&path, 6);
        assert_eq!(results.len(), 6);
        for result in results {
            assert!(
                matches!(result, Err(AliasError::SchemaTooNew)),
                "newer schema must be rejected: {result:?}"
            );
        }
        let connection = Connection::open(&path).unwrap();
        assert_eq!(user_version(&connection), 999);
        assert_eq!(
            connection
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='aliases'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        drop(connection);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v1_database_upgrades_without_replaying_the_initial_migration() {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(INITIAL).unwrap();
        connection
            .execute(
                "INSERT INTO schema_migrations(version, applied_at, checksum) VALUES (1, datetime('now'), 'legacy')",
                [],
            )
            .unwrap();
        connection.execute_batch("PRAGMA user_version = 1").unwrap();

        migrate(&connection).unwrap();

        assert_eq!(applied_versions(&connection), vec![1, 2]);
        connection
            .execute(
                "INSERT INTO aliases (id,name,name_folded,target_type,executable,fixed_args_json,shells_json,created_at,updated_at) VALUES ('x','legacy','legacy','native_executable','tool','[]','[\"bash\"]',datetime('now'),datetime('now'))",
                [],
            )
            .unwrap();
        let restriction: String = connection
            .query_row(
                "SELECT restriction_json FROM aliases WHERE id='x'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(restriction, "null");
    }
}
