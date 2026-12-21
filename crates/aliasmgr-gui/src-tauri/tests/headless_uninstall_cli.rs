//! End-to-end tests for the installer uninstall helper mode of the GUI binary.
//!
//! Each test spawns the real `aliasmgr-gui` binary with `--uninstall` and an
//! isolated temporary config root/home, so the process exits through the
//! headless path before Tauri is initialized. No real user profile, registry
//! key, environment variable or installer is touched.

use aliasmgr_core::shells::common::{install_loader, render_loader, END_MARKER, START_MARKER};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_aliasmgr-gui");

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "aliasmgr-gui-headless-cli-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn managed_profile(path: &Path, before: &str, after: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let loader = render_loader(Path::new("/tmp/generated-for-test.sh"));
    fs::write(
        path,
        format!("{before}{}{after}", install_loader("", &loader).unwrap()),
    )
    .unwrap();
}

fn seed_root(root: &Path) -> PathBuf {
    for relative in [
        "generated/bash.sh",
        "generated/zsh.sh",
        "generated/powershell5.ps1",
        "generated/powershell7.ps1",
    ] {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "generated\n").unwrap();
    }
    let target = root.join("targets/tool.py");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "print('keep')\n").unwrap();
    fs::write(root.join("aliases.db"), "db\n").unwrap();
    fs::write(root.join("aliases.db.open.lock"), "pid=1\n").unwrap();
    fs::write(root.join("operation.journal"), "state=completed\n").unwrap();
    fs::write(root.join("config.toml"), "[runtime]\n").unwrap();
    fs::create_dir_all(root.join("backups/rc")).unwrap();
    fs::write(root.join("backups/rc/old.bak"), "old backup\n").unwrap();
    fs::write(root.join("unrelated.txt"), "user file\n").unwrap();
    target
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn helper_retain_and_purge_exit_codes_and_data_boundaries() {
    let temp = TempDir::new("modes");
    let root = temp.path.join("cfg");
    let home = temp.path.join("home");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    let target = seed_root(&root);
    let bash = home.join(".bashrc");
    managed_profile(&bash, "user before\n", "user after\n");
    let log = temp.path.join("uninstall.log");

    let output = run(&[
        "--uninstall",
        "--retain",
        "--yes",
        "--config-dir",
        root.to_str().unwrap(),
        "--user-profile",
        home.to_str().unwrap(),
        "--log",
        log.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("event=result mode=retain status=ok"));
    assert!(text.contains("loader_blocks_removed=1"));
    assert!(text.contains("files_retained=7"));
    let log_text = fs::read_to_string(&log).unwrap();
    assert_eq!(log_text, text);
    assert!(!text.contains(&temp.path.to_string_lossy().to_string()));
    assert!(!text.contains("tool.py"));
    let retained = fs::read_to_string(&bash).unwrap();
    assert_eq!(retained, "user before\nuser after\n");
    assert!(root.join("aliases.db").exists());
    assert!(root.join("aliases.db.open.lock").exists());
    assert!(root.join("generated/bash.sh").exists());
    assert!(root.join("operation.journal").exists());
    assert!(root.join("config.toml").exists());
    assert!(root.join("backups/rc/old.bak").exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");

    // Malformed marker blocks purge with exit 6 and leaves everything intact.
    let malformed = format!("before\n{END_MARKER}\nuser\n{START_MARKER}\nafter\n");
    fs::write(&bash, &malformed).unwrap();
    let output = run(&[
        "--uninstall",
        "--purge-aliases",
        "--yes",
        "--config-dir",
        root.to_str().unwrap(),
        "--user-profile",
        home.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(6), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("status=blocked code=loader_unsafe exit=6"));
    assert_eq!(fs::read_to_string(&bash).unwrap(), malformed);
    assert!(root.join("aliases.db").exists());
    assert!(root.join("generated/bash.sh").exists());

    // Fix the profile and purge; only the whitelist is deleted.
    managed_profile(&bash, "user before\n", "user after\n");
    let output = run(&[
        "--uninstall",
        "--purge-aliases",
        "--yes",
        "--config-dir",
        root.to_str().unwrap(),
        "--user-profile",
        home.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("event=result mode=purge status=ok"));
    assert!(text.contains("files_removed=7"));
    assert!(text.contains("files_retained=0"));
    for relative in [
        "generated/bash.sh",
        "generated/zsh.sh",
        "generated/powershell5.ps1",
        "generated/powershell7.ps1",
        "aliases.db",
        "aliases.db.open.lock",
        "operation.journal",
    ] {
        assert!(!root.join(relative).exists(), "{relative} must be purged");
    }
    assert!(root.join("config.toml").exists());
    assert!(root.join("backups/rc/old.bak").exists());
    assert!(root.join("unrelated.txt").exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
    assert_eq!(
        fs::read_to_string(&bash).unwrap(),
        "user before\nuser after\n"
    );
}

#[test]
fn helper_requires_yes_for_purge_and_rejects_bad_arguments() {
    let temp = TempDir::new("args");
    let root = temp.path.join("cfg");
    let home = temp.path.join("home");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    seed_root(&root);
    let bash = home.join(".bashrc");
    managed_profile(&bash, "user\n", "");
    let before = fs::read_to_string(&bash).unwrap();

    let output = run(&[
        "--uninstall",
        "--purge-aliases",
        "--config-dir",
        root.to_str().unwrap(),
        "--user-profile",
        home.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(14),
        "stderr: {}",
        stderr(&output)
    );
    assert!(stdout(&output).contains("code=confirmation_required"));
    assert_eq!(fs::read_to_string(&bash).unwrap(), before);
    assert!(root.join("aliases.db").exists());

    let output = run(&["--uninstall", "--retain", "--purge-aliases"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("conflicts"));

    let output = run(&["--uninstall", "--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unknown argument"));

    let output = run(&["--uninstall", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("--purge-aliases"));
    assert!(stdout(&output).contains("--config-dir"));

    // System-profile context is refused with exit 12 and touches nothing.
    let system_home = temp.path.join("Windows/System32/config/systemprofile");
    fs::create_dir_all(&system_home).unwrap();
    let system_bash = system_home.join(".bashrc");
    managed_profile(&system_bash, "system\n", "");
    let system_before = fs::read_to_string(&system_bash).unwrap();
    let output = run(&[
        "--uninstall",
        "--retain",
        "--yes",
        "--config-dir",
        root.to_str().unwrap(),
        "--user-profile",
        system_home.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(12),
        "stderr: {}",
        stderr(&output)
    );
    assert!(stdout(&output).contains("code=system_profile_context"));
    assert_eq!(fs::read_to_string(&system_bash).unwrap(), system_before);
    assert!(root.join("aliases.db").exists());
}

#[test]
fn helper_discovers_config_root_and_profile_from_child_environment_only() {
    let temp = TempDir::new("env");
    let home = temp.path.join("home");
    fs::create_dir_all(&home).unwrap();
    let (root, mut command) = if cfg!(windows) {
        let local = temp.path.join("localappdata");
        let roaming = temp.path.join("appdata");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&roaming).unwrap();
        let root = local.join("alias-manager");
        fs::create_dir_all(&root).unwrap();
        let mut command = Command::new(BIN);
        command
            .env_remove("ALIASMGR_CONFIG_DIR")
            .env("LOCALAPPDATA", &local)
            .env("APPDATA", &roaming)
            .env("USERPROFILE", &home)
            .env("HOME", &home);
        (root, command)
    } else {
        let xdg = temp.path.join("xdg");
        fs::create_dir_all(&xdg).unwrap();
        let root = xdg.join("alias-manager");
        fs::create_dir_all(&root).unwrap();
        let mut command = Command::new(BIN);
        command
            .env_remove("ALIASMGR_CONFIG_DIR")
            .env("XDG_CONFIG_HOME", &xdg)
            .env("HOME", &home);
        (root, command)
    };
    let target = seed_root(&root);
    let bash = home.join(".bashrc");
    let zsh = home.join(".zshrc");
    managed_profile(&bash, "env user\n", "");
    managed_profile(&zsh, "env zsh\n", "");

    // HOME/USERPROFILE are set only for the child process, never the test or
    // the system environment. Default mode is retain; --yes is optional.
    let output = command.args(["--uninstall"]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("event=result mode=retain status=ok"));
    assert!(text.contains("loader_blocks_removed=2"));
    assert_eq!(fs::read_to_string(&bash).unwrap(), "env user\n");
    assert_eq!(fs::read_to_string(&zsh).unwrap(), "env zsh\n");
    assert!(!fs::read_to_string(&bash).unwrap().contains(START_MARKER));
    assert!(root.join("aliases.db").exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
}

#[test]
fn helper_refuses_relative_env_root_and_supports_log_temp() {
    let temp = TempDir::new("env-guards");
    let root = temp.path.join("cfg");
    let home = temp.path.join("home");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    let target = seed_root(&root);
    let bash = home.join(".bashrc");
    managed_profile(&bash, "user\n", "");
    let before = fs::read_to_string(&bash).unwrap();

    // Environment-derived relative config root is refused with exit 12 and
    // never created relative to the working directory.
    let output = Command::new(BIN)
        .current_dir(&temp.path)
        .env("ALIASMGR_CONFIG_DIR", "relative-aliasmgr-root")
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .args([
            "--uninstall",
            "--retain",
            "--yes",
            "--user-profile",
            home.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(12),
        "stderr: {}",
        stderr(&output)
    );
    assert!(stdout(&output).contains("code=relative_config_root"));
    assert!(!temp.path.join("relative-aliasmgr-root").exists());
    assert_eq!(fs::read_to_string(&bash).unwrap(), before);

    // --log-temp writes the no-secret summary under the child's temp directory
    // (the same mechanism NSIS/MSI use); the child env is isolated.
    let child_temp = temp.path.join("child-temp");
    fs::create_dir_all(&child_temp).unwrap();
    let mut command = Command::new(BIN);
    command
        .env_remove("ALIASMGR_CONFIG_DIR")
        .env("TMP", &child_temp)
        .env("TEMP", &child_temp)
        .env("TMPDIR", &child_temp)
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .args([
            "--uninstall",
            "--retain",
            "--yes",
            "--config-dir",
            root.to_str().unwrap(),
            "--user-profile",
            home.to_str().unwrap(),
            "--log-temp",
        ]);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let log_path = child_temp.join("aliasmgr-uninstall.log");
    let log = fs::read_to_string(&log_path)
        .unwrap_or_else(|error| panic!("missing log {}: {error}", log_path.display()));
    assert_eq!(log, stdout(&output));
    assert!(log.contains("event=result mode=retain status=ok"));
    assert!(!log.contains(&temp.path.to_string_lossy().to_string()));
    assert!(!log.contains("tool.py"));
    assert!(root.join("aliases.db").exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
}
