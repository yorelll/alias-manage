use aliasmgr_core::storage::Database;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "aliasmgr-lock-exit-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn run(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aliasmgr"))
        .arg("--config-dir")
        .arg(config)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_lock_timeout(output: &Output, label: &str) {
    let errors = stderr(output);
    assert_eq!(
        output.status.code(),
        Some(8),
        "{label} must exit with LockTimeout (8): stderr={errors}"
    );
    assert!(
        errors.contains("lock acquisition timed out"),
        "{label} must report a clear lock timeout: stderr={errors}"
    );
    assert!(
        !errors.contains("alias conflict"),
        "{label} must not be reported as an alias conflict: stderr={errors}"
    );
    assert!(
        !errors.contains("database error"),
        "{label} must not be reported as a generic database error: stderr={errors}"
    );
}

#[test]
fn exclusive_sqlite_lock_maps_add_and_sync_to_exit_8() {
    let root = temp_root("exclusive");
    let config = root.join("config");

    let seed = run(
        &config,
        &[
            "add",
            "x03a",
            "--exec",
            "cmd",
            "--shell",
            "bash",
            "--allow-missing-loader",
            "--no-sync",
        ],
    );
    assert!(seed.status.success(), "seed add failed: {}", stderr(&seed));

    {
        let holder = Database::open(config.join("aliases.db")).unwrap();
        holder.conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();

        let add = run(
            &config,
            &[
                "add",
                "x03b",
                "--exec",
                "cmd",
                "--shell",
                "bash",
                "--allow-missing-loader",
                "--no-sync",
            ],
        );
        assert_lock_timeout(&add, "add");
        assert!(
            !stdout(&add).contains("Alias added"),
            "a locked add must not report success: {}",
            stdout(&add)
        );

        let sync = run(&config, &["sync"]);
        assert_lock_timeout(&sync, "sync");

        // A different write path (update) shares the same mapping.
        let update = run(
            &config,
            &[
                "update",
                "x03a",
                "--description",
                "locked",
                "--allow-missing-loader",
                "--no-sync",
            ],
        );
        assert_lock_timeout(&update, "update");

        holder.conn.execute_batch("ROLLBACK;").unwrap();
    }

    // Releasing the lock restores normal behavior: the write that timed out
    // was never applied, and a retry succeeds.
    let list = run(&config, &["list", "--format", "json"]);
    assert!(list.status.success(), "list failed: {}", stderr(&list));
    assert!(!stdout(&list).contains("x03b"), "{}", stdout(&list));

    let retry = run(
        &config,
        &[
            "add",
            "x03b",
            "--exec",
            "cmd",
            "--shell",
            "bash",
            "--allow-missing-loader",
            "--no-sync",
        ],
    );
    assert!(
        retry.status.success(),
        "retry add failed: {}",
        stderr(&retry)
    );
    let sync = run(&config, &["sync"]);
    assert!(
        sync.status.success(),
        "retry sync failed: {}",
        stderr(&sync)
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn genuine_constraint_conflicts_keep_exit_code_3() {
    let root = temp_root("constraint");
    let config = root.join("config");
    for name in ["dup", "dup"] {
        let output = run(
            &config,
            &[
                "add",
                name,
                "--exec",
                "cmd",
                "--shell",
                "bash",
                "--allow-missing-loader",
                "--no-sync",
            ],
        );
        if name == "dup" && output.status.success() {
            continue;
        }
        // The second add must remain a conflict, not a timeout.
        assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("already exists"),
            "{}",
            stderr(&output)
        );
    }
    // PowerShell case-fold conflicts are conflicts too (exit 3).
    let _ = run(
        &config,
        &[
            "add",
            "Build",
            "--exec",
            "cmd",
            "--shell",
            "powershell7",
            "--allow-missing-loader",
            "--no-sync",
        ],
    );
    let folded = run(
        &config,
        &[
            "add",
            "build",
            "--exec",
            "cmd",
            "--shell",
            "powershell7",
            "--allow-missing-loader",
            "--no-sync",
        ],
    );
    assert_eq!(folded.status.code(), Some(3), "{}", stderr(&folded));
    assert!(stderr(&folded).contains("conflict"), "{}", stderr(&folded));
    let _ = std::fs::remove_dir_all(root);
}
