use thiserror::Error;

#[derive(Debug, Error)]
pub enum AliasError {
    #[error("invalid alias name")]
    InvalidAliasName,
    #[error("invalid alias record: {0}")]
    InvalidAliasRecord(String),
    #[error("invalid argument template")]
    InvalidArgTemplate,
    #[error("advanced shell mode is unsupported")]
    AdvancedModeUnsupported,
    #[error("alias conflict: {0}")]
    AliasConflict(String),
    #[error("exact alias name already exists: {0}")]
    ExactNameConflict(String),
    #[error("PowerShell case-fold alias conflict: {0}")]
    CaseFoldConflict(String),
    #[error("checksum mismatch")]
    ChecksumMismatch,
    #[error("name is reserved")]
    NameReserved,
    #[error("target is missing: {0}")]
    TargetMissing(String),
    #[error("alias not found: {0}")]
    NotFound(String),
    #[error("confirmation required: this operation needs interactive confirmation")]
    ConfirmationRequired,
    #[error("database schema is newer than this program")]
    SchemaTooNew,
    #[error("lock acquisition timed out")]
    LockTimeout,
    #[error("permission denied")]
    PermissionDenied,
    #[error("unsafe path")]
    UnsafePath,
    #[error("filesystem reliability cannot be established")]
    UnreliableFilesystem,
    #[error("configuration error: {0}")]
    Config(String),
    #[error("shell is not installed")]
    ShellNotInstalled,
    #[error("shell integration is not ready: {0}")]
    ShellNotReady(String),
    #[error("generated file failed syntax check: {0}")]
    SyntaxCheck(String),
    #[error("sync failed for some shells: {0}")]
    PartialSync(String),
    #[error("database error: {0}")]
    Database(rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// True when SQLite reported lock contention (`SQLITE_BUSY`/`SQLITE_LOCKED`,
/// including busy-snapshot and shared-cache variants). These are transient
/// concurrency conditions documented as exit code 8 (`LockTimeout`), not alias
/// conflicts or database corruption.
pub fn is_database_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(code, _)
            if matches!(
                code.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

/// Converts SQLite errors at every `?` boundary. Lock contention maps to
/// `LockTimeout` (exit 8) so add/update/remove/sync all share the documented
/// contract; everything else stays a `Database` error (exit 13).
impl From<rusqlite::Error> for AliasError {
    fn from(error: rusqlite::Error) -> Self {
        if is_database_busy(&error) {
            AliasError::LockTimeout
        } else {
            AliasError::Database(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::ErrorCode;

    fn sqlite_failure(code: ErrorCode, extended_code: i32, message: &str) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code,
                extended_code,
            },
            Some(message.to_string()),
        )
    }

    #[test]
    fn sqlite_lock_contention_maps_to_lock_timeout_with_documented_message() {
        for (code, extended_code, message) in [
            (ErrorCode::DatabaseBusy, 5, "database is locked"),
            (
                ErrorCode::DatabaseBusy,
                517,
                "database is locked (snapshot)",
            ),
            (ErrorCode::DatabaseLocked, 6, "database table is locked"),
            (ErrorCode::DatabaseLocked, 262, "database table is locked"),
        ] {
            let error = sqlite_failure(code, extended_code, message);
            assert!(is_database_busy(&error), "{message}");
            let mapped: AliasError = error.into();
            assert!(matches!(mapped, AliasError::LockTimeout), "{message}");
            assert_eq!(mapped.to_string(), "lock acquisition timed out");
        }
    }

    #[test]
    fn other_sqlite_failures_stay_database_errors() {
        for (code, extended_code, message) in [
            (
                ErrorCode::ConstraintViolation,
                2067,
                "UNIQUE constraint failed",
            ),
            (
                ErrorCode::ReadOnly,
                8,
                "attempt to write a readonly database",
            ),
            (
                ErrorCode::DatabaseCorrupt,
                11,
                "database disk image is malformed",
            ),
            (ErrorCode::DiskFull, 13, "database or disk is full"),
        ] {
            let error = sqlite_failure(code, extended_code, message);
            assert!(!is_database_busy(&error), "{message}");
            let mapped: AliasError = error.into();
            assert!(
                matches!(&mapped, AliasError::Database(inner) if inner.to_string().contains(message)),
                "{message}: {mapped}"
            );
            assert!(mapped.to_string().starts_with("database error: "));
        }
    }
}
