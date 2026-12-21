//! Headless uninstall helper for the Windows installers (NSIS `setup.exe` and MSI).
//!
//! The installed GUI binary doubles as the installer cleanup helper: when the
//! first argument is `--uninstall`, `main` dispatches here before Tauri starts
//! and the shared `aliasmgr_core::uninstall` retain/purge logic runs
//! non-interactively. No second CLI binary is bundled, and the same safety
//! rules (marker validation, profile backups, purge whitelist, blocker abort,
//! target-file protection) apply as in the GUI, TUI and CLI.
//!
//! Output is a small machine-readable summary without paths, environment
//! values or target paths so it can be written to the installer log safely.
//! Exit codes are stable: see the `EXIT_*` constants.

use aliasmgr_core::{
    config::AppPaths,
    error::AliasError,
    uninstall::{apply_uninstall_for_with_home, plan_uninstall_for_with_home, UninstallMode},
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub const USAGE: &str = "\
Alias Manager installer uninstall helper

Usage:
  aliasmgr-gui.exe --uninstall [--retain | --purge-aliases] [--yes]
                   [--config-dir <PATH>] [--user-profile <PATH>]
                   [--log <PATH> | --log-temp] [--notify-on-failure]

Modes:
  --retain          Remove marked loader blocks and keep all alias data (default).
  --purge-aliases   Also delete generated/*, aliases.db, aliases.db.open.lock and operation.journal.
                    Requires --yes; backups, config.toml and referenced target
                    files are never deleted. --purge is accepted as an alias.

Targeting:
  --config-dir <PATH>    Config root; defaults to ALIASMGR_CONFIG_DIR or the
                         platform default (%LOCALAPPDATA%\\alias-manager).
  --user-profile <PATH>  Home directory used to resolve default shell profiles;
                         defaults to the current user environment.

Diagnostics:
  --log <PATH>           Write the same no-secret summary lines to PATH.
  --log-temp             Write the summary to %TEMP%\\aliasmgr-uninstall.log.
  --notify-on-failure    Show a native warning with residual locations when the
                         cleanup fails (used by interactive MSI uninstalls).

Exit codes:
  0  cleanup completed (including nothing to clean)
  1  configuration or other core error (CLI-style mapping)
  2  invalid arguments
  4  core resource not found
  6  blocked by unsafe/unpaired loader markers
  7  permission denied
  12 refused/unsupported environment: SYSTEM/other-user profile context,
     environment-derived relative config root, or unsupported shell state
  13 cleanup failed or a profile was unreadable
  14 purge requested without --yes
";

pub const EXIT_OK: i32 = 0;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_UNSAFE: i32 = 6;
pub const EXIT_UNSUPPORTED_ENVIRONMENT: i32 = 12;
pub const EXIT_CLEANUP_FAILED: i32 = 13;
pub const EXIT_CONFIRMATION_REQUIRED: i32 = 14;

const LOG_FILE_NAME: &str = "aliasmgr-uninstall.log";
const RESIDUAL_LOCATIONS: &str = "\
- shell profiles: check Bash/Zsh/PowerShell profile files for leftover Alias Manager markers
- alias data: %LOCALAPPDATA%\\alias-manager (aliases.db, aliases.db.open.lock, generated\\, operation.journal)
- kept on purpose: config.toml, backups\\ and every referenced target file";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogTarget {
    None,
    File(PathBuf),
    TempFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallRequest {
    pub mode: UninstallMode,
    pub yes: bool,
    pub config_dir: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub log: LogTarget,
    pub notify_on_failure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedAction {
    Help,
    Run(UninstallRequest),
}

/// True when the process was started in installer helper mode. Only an exact
/// leading `--uninstall` switches modes; every other invocation keeps the
/// normal Tauri GUI behavior.
pub fn is_uninstall_invocation<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    args.into_iter()
        .next()
        .map(|arg| arg.as_ref() == OsStr::new("--uninstall"))
        .unwrap_or(false)
}

fn non_empty(value: OsString) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err("path argument must not be empty".to_string());
    }
    Ok(PathBuf::from(value))
}

/// Parses arguments after the program name. The first argument must be
/// `--uninstall`.
pub fn parse_args<I, S>(args: I) -> Result<ParsedAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_os_string())
        .collect();
    let Some(first) = args.first() else {
        return Err("missing --uninstall".to_string());
    };
    if first != OsStr::new("--uninstall") {
        return Err("the installer helper must be invoked with --uninstall".to_string());
    }

    let mut mode: Option<UninstallMode> = None;
    let mut yes = false;
    let mut config_dir: Option<PathBuf> = None;
    let mut user_profile: Option<PathBuf> = None;
    let mut log = LogTarget::None;
    let mut notify_on_failure = false;

    let mut index = 1;
    while index < args.len() {
        let raw = &args[index];
        let arg = raw.to_string_lossy();
        match arg.as_ref() {
            "-h" | "--help" => return Ok(ParsedAction::Help),
            "--retain" => {
                if mode == Some(UninstallMode::Purge) {
                    return Err("--retain conflicts with --purge-aliases".to_string());
                }
                mode = Some(UninstallMode::Retain);
            }
            "--purge-aliases" | "--purge" => {
                if mode == Some(UninstallMode::Retain) {
                    return Err("--purge-aliases conflicts with --retain".to_string());
                }
                mode = Some(UninstallMode::Purge);
            }
            "--yes" => yes = true,
            "--notify-on-failure" => notify_on_failure = true,
            "--log-temp" => log = LogTarget::TempFile,
            "--config-dir" | "--user-profile" | "--log" => {
                index += 1;
                let value = args
                    .get(index)
                    .cloned()
                    .ok_or_else(|| format!("{arg} requires a path argument"))?;
                let path = non_empty(value)?;
                match arg.as_ref() {
                    "--config-dir" => config_dir = Some(path),
                    "--user-profile" => user_profile = Some(path),
                    _ => log = LogTarget::File(path),
                }
            }
            other if other.starts_with("--config-dir=") => {
                config_dir = Some(non_empty(OsString::from(&other["--config-dir=".len()..]))?);
            }
            other if other.starts_with("--user-profile=") => {
                user_profile = Some(non_empty(OsString::from(
                    &other["--user-profile=".len()..],
                ))?);
            }
            other if other.starts_with("--log=") => {
                log = LogTarget::File(non_empty(OsString::from(&other["--log=".len()..]))?);
            }
            "--" => {
                return Err("unexpected positional arguments".to_string());
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument: {other}"));
            }
            _ => return Err("unexpected positional argument".to_string()),
        }
        index += 1;
    }

    Ok(ParsedAction::Run(UninstallRequest {
        mode: mode.unwrap_or(UninstallMode::Retain),
        yes,
        config_dir,
        user_profile,
        log,
        notify_on_failure,
    }))
}

struct Reporter<'a> {
    out: &'a mut dyn Write,
    log: Option<File>,
}

impl<'a> Reporter<'a> {
    fn new(out: &'a mut dyn Write, target: &LogTarget) -> Self {
        let log = match target {
            LogTarget::None => None,
            LogTarget::File(path) => File::create(path).ok(),
            LogTarget::TempFile => File::create(std::env::temp_dir().join(LOG_FILE_NAME)).ok(),
        };
        Self { out, log }
    }

    fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
        if let Some(file) = self.log.as_mut() {
            let _ = writeln!(file, "{text}");
            let _ = file.flush();
        }
    }
}

fn contains_system_profile_component(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(part) => part.to_string_lossy().eq_ignore_ascii_case("systemprofile"),
        _ => false,
    })
}

fn is_system_user() -> bool {
    std::env::var_os("USERNAME")
        .map(|value| value.to_string_lossy().eq_ignore_ascii_case("SYSTEM"))
        .unwrap_or(false)
}

fn fallback_notice(mode: UninstallMode, exit_code: i32, code: &str) -> String {
    format!(
        "Alias Manager uninstall cleanup did not finish.\n\n\
Mode: {} (exit code {exit_code}, {code})\n\n\
Alias Manager application files will still be removed, but some cleanup may be incomplete:\n\
{RESIDUAL_LOCATIONS}\n\n\
Fix the problem (for example an unreadable or malformed shell profile) and run the cleanup again, \
or reinstall Alias Manager and use its Uninstall screen. A summary log may be at \
%TEMP%\\{LOG_FILE_NAME}.",
        mode.as_str()
    )
}

fn alias_error_code(error: &AliasError) -> &'static str {
    match error {
        AliasError::UnsafePath | AliasError::TargetMissing(_) => "unsafe_path",
        AliasError::PermissionDenied => "permission_denied",
        AliasError::ConfirmationRequired => "confirmation_required",
        AliasError::Config(_) => "config_error",
        AliasError::Io(_) => "io_error",
        AliasError::NotFound(_) => "not_found",
        AliasError::AliasConflict(_)
        | AliasError::ExactNameConflict(_)
        | AliasError::CaseFoldConflict(_)
        | AliasError::NameReserved => "alias_conflict",
        AliasError::InvalidAliasName
        | AliasError::InvalidAliasRecord(_)
        | AliasError::InvalidArgTemplate
        | AliasError::AdvancedModeUnsupported => "invalid_alias",
        AliasError::LockTimeout => "lock_timeout",
        AliasError::SyntaxCheck(_) => "syntax_check",
        AliasError::PartialSync(_) => "partial_sync",
        AliasError::SchemaTooNew | AliasError::ShellNotInstalled | AliasError::ShellNotReady(_) => {
            "unsupported_environment"
        }
        AliasError::ChecksumMismatch
        | AliasError::Database(_)
        | AliasError::Serialization(_)
        | AliasError::UnreliableFilesystem => "storage_error",
    }
}

fn alias_error_exit_code(error: &AliasError) -> i32 {
    // Mirrors the CLI exit-code table (crates/aliasmgr-cli/src/exit_code.rs)
    // so installer callers and the CLI report the same category.
    match error {
        AliasError::AliasConflict(_)
        | AliasError::ExactNameConflict(_)
        | AliasError::CaseFoldConflict(_)
        | AliasError::NameReserved => 3,
        AliasError::NotFound(_) => 4,
        AliasError::TargetMissing(_) | AliasError::UnsafePath => EXIT_UNSAFE,
        AliasError::InvalidAliasName
        | AliasError::InvalidAliasRecord(_)
        | AliasError::InvalidArgTemplate
        | AliasError::AdvancedModeUnsupported => 5,
        AliasError::PermissionDenied => 7,
        AliasError::LockTimeout => 8,
        AliasError::SyntaxCheck(_) => 9,
        AliasError::PartialSync(_) => 10,
        AliasError::SchemaTooNew | AliasError::ShellNotInstalled | AliasError::ShellNotReady(_) => {
            EXIT_UNSUPPORTED_ENVIRONMENT
        }
        AliasError::ChecksumMismatch
        | AliasError::Database(_)
        | AliasError::Serialization(_)
        | AliasError::Io(_)
        | AliasError::UnreliableFilesystem => EXIT_CLEANUP_FAILED,
        AliasError::ConfirmationRequired => EXIT_CONFIRMATION_REQUIRED,
        AliasError::Config(_) => 1,
    }
}

/// Runs the parsed helper request. `notify` is called with a residual-location
/// warning when `--notify-on-failure` is set and the cleanup fails; tests use
/// a recording closure instead of a native message box.
pub fn run_request(
    request: &UninstallRequest,
    out: &mut dyn Write,
    notify: &mut dyn FnMut(&str),
) -> i32 {
    let mut reporter = Reporter::new(out, &request.log);
    reporter.line(&format!("event=start mode={}", request.mode.as_str()));

    if request.mode.is_purge() && !request.yes {
        reporter.line(&format!(
            "event=result mode=purge status=error code=confirmation_required exit={EXIT_CONFIRMATION_REQUIRED}"
        ));
        return EXIT_CONFIRMATION_REQUIRED;
    }

    for (label, path) in [
        ("--config-dir", request.config_dir.as_deref()),
        ("--user-profile", request.user_profile.as_deref()),
    ] {
        let Some(path) = path else {
            continue;
        };
        if !path.is_absolute() {
            reporter.line(&format!(
                "event=result mode={} status=error code=invalid_arguments exit={EXIT_USAGE}",
                request.mode.as_str()
            ));
            let _ = writeln!(reporter.out, "error: {label} must be an absolute path");
            return EXIT_USAGE;
        }
    }

    let paths = AppPaths::discover(request.config_dir.as_deref());
    if !paths.root.is_absolute() {
        reporter.line(&format!(
            "event=result mode={} status=error code=relative_config_root exit={EXIT_UNSUPPORTED_ENVIRONMENT}",
            request.mode.as_str()
        ));
        let _ = writeln!(
            reporter.out,
            "error: refusing a relative config root; pass --config-dir with an absolute path"
        );
        return EXIT_UNSUPPORTED_ENVIRONMENT;
    }

    // Never target the Windows SYSTEM profile by accident. NSIS/MSI run the
    // helper either as the original user (per-user install / elevated UAC
    // consent) or, in managed environments, as SYSTEM. The SYSTEM profile is
    // not the user's data and cleaning it could silently leave the real user's
    // data behind; refuse instead and let the installer warn about residuals.
    let effective_home = request
        .user_profile
        .clone()
        .or_else(aliasmgr_core::config::home_dir);
    if contains_system_profile_component(&paths.root)
        || effective_home
            .as_deref()
            .map(contains_system_profile_component)
            .unwrap_or(false)
        || (request.user_profile.is_none() && is_system_user())
    {
        reporter.line(&format!(
            "event=result mode={} status=error code=system_profile_context exit={EXIT_UNSUPPORTED_ENVIRONMENT}",
            request.mode.as_str()
        ));
        let _ = writeln!(
            reporter.out,
            "error: refusing to clean the SYSTEM/other-user profile; pass --config-dir and --user-profile for the original user"
        );
        if request.notify_on_failure {
            notify(&fallback_notice(
                request.mode,
                EXIT_UNSUPPORTED_ENVIRONMENT,
                "system_profile_context",
            ));
        }
        return EXIT_UNSUPPORTED_ENVIRONMENT;
    }

    let plan = plan_uninstall_for_with_home(&paths, request.mode, request.user_profile.as_deref());
    for warning in &plan.warnings {
        reporter.line(&format!(
            "event=warning mode={} code={}",
            request.mode.as_str(),
            warning.code
        ));
    }
    if let Some(blocker) = plan.blockers.first() {
        let exit_code = if blocker.code == "loader_unsafe" {
            EXIT_UNSAFE
        } else {
            EXIT_CLEANUP_FAILED
        };
        reporter.line(&format!(
            "event=result mode={} status=blocked code={} exit={exit_code}",
            request.mode.as_str(),
            blocker.code
        ));
        if request.notify_on_failure {
            notify(&fallback_notice(
                request.mode,
                exit_code,
                blocker.code.as_str(),
            ));
        }
        return exit_code;
    }

    match apply_uninstall_for_with_home(&paths, request.mode, request.user_profile.as_deref()) {
        Ok(report) => {
            if let Some(error) = report.errors.first() {
                reporter.line(&format!(
                    "event=error mode={} code={}",
                    request.mode.as_str(),
                    error.code
                ));
                reporter.line(&format!(
                    "event=result mode={} status=error code={} exit={EXIT_CLEANUP_FAILED}",
                    request.mode.as_str(),
                    error.code
                ));
                if request.notify_on_failure {
                    notify(&fallback_notice(
                        request.mode,
                        EXIT_CLEANUP_FAILED,
                        error.code.as_str(),
                    ));
                }
                return EXIT_CLEANUP_FAILED;
            }
            reporter.line(&format!(
                "event=result mode={} status=ok loader_blocks_removed={} profile_backups={} files_removed={} files_retained={} backups_retained={} config_retained={} targets_untouched={}",
                request.mode.as_str(),
                report.removed_loader_blocks.len(),
                report.profile_backups.len(),
                report.removed_files.len(),
                report.retained_files.len(),
                report.retained_backups.len(),
                report.config_retained,
                report.target_files_never_deleted
            ));
            EXIT_OK
        }
        Err(error) => {
            let code = alias_error_code(&error);
            let exit_code = alias_error_exit_code(&error);
            reporter.line(&format!(
                "event=result mode={} status=error code={code} exit={exit_code}",
                request.mode.as_str()
            ));
            if request.notify_on_failure {
                notify(&fallback_notice(request.mode, exit_code, code));
            }
            exit_code
        }
    }
}

#[cfg(windows)]
fn show_warning(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            box_type: u32,
        ) -> i32;
    }
    let wide = |value: &str| -> Vec<u16> {
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let text = wide(message);
    let caption = wide("Alias Manager");
    // MB_OK (0) | MB_ICONWARNING (0x30) | MB_SETFOREGROUND | MB_TOPMOST.
    const BOX_TYPE: u32 = 0x0000_0030 | 0x0001_0000 | 0x0004_0000;
    // SAFETY: both pointers reference live, null-terminated UTF-16 buffers for
    // the duration of the synchronous call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            BOX_TYPE,
        );
    }
}

#[cfg(not(windows))]
fn show_warning(message: &str) {
    let _ = writeln!(std::io::stderr(), "{message}");
}

/// Entry point used by `main` before Tauri starts. Returns the process exit code.
pub fn main_from_env() -> i32 {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(args) {
        Ok(ParsedAction::Help) => {
            let _ = writeln!(std::io::stdout(), "{USAGE}");
            EXIT_OK
        }
        Ok(ParsedAction::Run(request)) => {
            let mut notify = |message: &str| show_warning(message);
            run_request(&request, &mut std::io::stdout(), &mut notify)
        }
        Err(message) => {
            let _ = writeln!(std::io::stderr(), "error: {message}");
            let _ = writeln!(std::io::stderr(), "{USAGE}");
            EXIT_USAGE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aliasmgr_core::config::AppConfig;
    use aliasmgr_core::shells::common::{install_loader, render_loader, END_MARKER, START_MARKER};
    use std::fs;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "aliasmgr-gui-headless-{label}-{}-{}",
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
        fs::create_dir_all(root.join("backups/db")).unwrap();
        fs::write(root.join("backups/db/old.db"), "old db\n").unwrap();
        fs::write(root.join("unrelated.txt"), "user file\n").unwrap();
        target
    }

    fn explicit_config(root: &Path, home: &Path) -> AppConfig {
        let mut config = AppConfig::default();
        config.backups.rc_keep = 2;
        config.shells.powershell5_profile_path = Some(home.join("custom-ps5.ps1"));
        config.shells.powershell7_profile_path = Some(home.join("custom-ps7.ps1"));
        config
            .save(&AppPaths {
                root: root.to_path_buf(),
            })
            .unwrap();
        config
    }

    fn request(mode: UninstallMode, root: &Path, home: &Path) -> UninstallRequest {
        UninstallRequest {
            mode,
            yes: true,
            config_dir: Some(root.to_path_buf()),
            user_profile: Some(home.to_path_buf()),
            log: LogTarget::None,
            notify_on_failure: false,
        }
    }

    fn parse(argv: &[&str]) -> Result<ParsedAction, String> {
        parse_args(argv.iter().copied())
    }

    #[test]
    fn invocation_and_argument_parsing_contract() {
        assert!(is_uninstall_invocation(["--uninstall"]));
        assert!(is_uninstall_invocation([
            "--uninstall".to_string(),
            "--retain".to_string()
        ]));
        assert!(!is_uninstall_invocation(Vec::<String>::new()));
        assert!(!is_uninstall_invocation(["--version"]));
        assert!(!is_uninstall_invocation(["uninstall"]));

        let ParsedAction::Run(default) = parse(&["--uninstall"]).unwrap() else {
            panic!("expected run");
        };
        assert_eq!(default.mode, UninstallMode::Retain);
        assert!(!default.yes);
        assert!(default.config_dir.is_none());
        assert_eq!(default.log, LogTarget::None);

        let ParsedAction::Run(retain) = parse(&["--uninstall", "--retain", "--yes"]).unwrap()
        else {
            panic!("expected run");
        };
        assert_eq!(retain.mode, UninstallMode::Retain);
        assert!(retain.yes);

        for flag in ["--purge-aliases", "--purge"] {
            let ParsedAction::Run(purge) = parse(&[
                "--uninstall",
                flag,
                "--yes",
                "--config-dir",
                "/tmp/cfg",
                "--user-profile=/tmp/home",
                "--log=/tmp/log",
                "--notify-on-failure",
                "--log-temp",
            ])
            .unwrap() else {
                panic!("expected run");
            };
            assert_eq!(purge.mode, UninstallMode::Purge);
            assert_eq!(purge.config_dir, Some(PathBuf::from("/tmp/cfg")));
            assert_eq!(purge.user_profile, Some(PathBuf::from("/tmp/home")));
            assert_eq!(purge.log, LogTarget::TempFile);
            assert!(purge.notify_on_failure);
        }

        let ParsedAction::Run(separate) = parse(&[
            "--uninstall",
            "--purge-aliases",
            "--config-dir",
            "C:/cfg dir",
            "--user-profile",
            "C:/home dir",
            "--log",
            "C:/log dir/out.log",
        ])
        .unwrap() else {
            panic!("expected run");
        };
        assert_eq!(separate.config_dir, Some(PathBuf::from("C:/cfg dir")));
        assert_eq!(separate.user_profile, Some(PathBuf::from("C:/home dir")));
        assert_eq!(
            separate.log,
            LogTarget::File(PathBuf::from("C:/log dir/out.log"))
        );

        assert_eq!(
            parse(&["--uninstall", "--help"]).unwrap(),
            ParsedAction::Help
        );
        assert_eq!(parse(&["--uninstall", "-h"]).unwrap(), ParsedAction::Help);

        for bad in [
            vec!["--retain"],
            vec!["--uninstall", "--retain", "--purge-aliases"],
            vec!["--uninstall", "--purge", "--retain"],
            vec!["--uninstall", "--unknown"],
            vec!["--uninstall", "positional"],
            vec!["--uninstall", "--"],
            vec!["--uninstall", "--config-dir"],
            vec!["--uninstall", "--user-profile"],
            vec!["--uninstall", "--log"],
            vec!["--uninstall", "--config-dir", ""],
            vec!["--uninstall", "--user-profile="],
            vec!["--uninstall", "--log="],
            vec!["--uninstall", "--config-dir="],
        ] {
            assert!(parse(&bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn purge_without_yes_fails_with_confirmation_code_and_changes_nothing() {
        let temp = TempDir::new("no-yes");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        let target = seed_root(&root);
        let bash = home.join(".bashrc");
        managed_profile(&bash, "before\n", "after\n");
        let before = fs::read_to_string(&bash).unwrap();
        let mut req = request(UninstallMode::Purge, &root, &home);
        req.yes = false;
        let mut out = Vec::new();
        let mut notices = Vec::new();
        let mut notify = |message: &str| notices.push(message.to_string());
        assert_eq!(run_request(&req, &mut out, &mut notify), 14);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("code=confirmation_required"));
        assert!(notices.is_empty());
        assert_eq!(fs::read_to_string(&bash).unwrap(), before);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(target.exists());
    }

    #[test]
    fn invalid_arguments_exit_2_without_touching_files() {
        let temp = TempDir::new("bad-args");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        seed_root(&root);
        let bash = home.join(".bashrc");
        managed_profile(&bash, "before\n", "");
        let before = fs::read_to_string(&bash).unwrap();

        for relative in ["cfg", "./cfg", "relative"] {
            let mut req = request(UninstallMode::Retain, Path::new(relative), &home);
            req.config_dir = Some(PathBuf::from(relative));
            let mut out = Vec::new();
            let mut no_notify = |_: &str| {};
            assert_eq!(run_request(&req, &mut out, &mut no_notify), 2);
            assert!(String::from_utf8(out)
                .unwrap()
                .contains("code=invalid_arguments"));
        }
        let mut req = request(UninstallMode::Retain, &root, Path::new("relative-home"));
        req.user_profile = Some(PathBuf::from("relative-home"));
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 2);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert_eq!(fs::read_to_string(&bash).unwrap(), before);
    }

    #[test]
    fn retain_removes_loaders_keeps_data_backups_config_and_targets() {
        let temp = TempDir::new("retain");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        let target = seed_root(&root);
        explicit_config(&root, &home);
        let bash = home.join(".bashrc");
        let zsh = home.join(".zshrc");
        let ps5 = home.join("custom-ps5.ps1");
        let ps7 = home.join("custom-ps7.ps1");
        managed_profile(&bash, "user before\n", "user after\n");
        managed_profile(&zsh, "zsh user\n", "");
        managed_profile(&ps5, "ps5 user\n", "");
        managed_profile(&ps7, "ps7 user\n", "");

        let req = request(UninstallMode::Retain, &root, &home);
        let mut out = Vec::new();
        let mut notices = Vec::new();
        let mut notify = |message: &str| notices.push(message.to_string());
        assert_eq!(run_request(&req, &mut out, &mut notify), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("event=result mode=retain status=ok"));
        assert!(text.contains("loader_blocks_removed=4"));
        assert!(text.contains("files_removed=0"));
        assert!(text.contains("files_retained=7"));
        assert!(text.contains("config_retained=true"));
        assert!(text.contains("targets_untouched=true"));
        assert!(!text.contains(&temp.path.to_string_lossy().to_string()));
        assert!(!text.contains("tool.py"));
        assert!(!text.contains("user before"));

        for (path, expected) in [
            (&bash, "user before\nuser after\n"),
            (&zsh, "zsh user\n"),
            (&ps5, "ps5 user\n"),
            (&ps7, "ps7 user\n"),
        ] {
            let content = fs::read_to_string(path).unwrap();
            assert_eq!(content, expected, "{}", path.display());
            assert!(!content.contains(START_MARKER));
            assert!(!content.contains(END_MARKER));
            assert!(path.parent().unwrap().join("backups/rc").is_dir());
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
        assert!(root.join("config.toml").exists());
        assert!(root.join("aliases.db").exists());
        assert!(root.join("aliases.db.open.lock").exists());
        assert!(root.join("operation.journal").exists());
        assert!(root.join("backups/rc/old.bak").exists());
        assert!(root.join("backups/db/old.db").exists());
        assert!(!root.join("backups/rc").read_dir().unwrap().next().is_none());
        for relative in [
            "generated/bash.sh",
            "generated/zsh.sh",
            "generated/powershell5.ps1",
            "generated/powershell7.ps1",
        ] {
            assert!(root.join(relative).exists(), "{relative} retained");
        }
        // Idempotent second run: no removals, no new backups.
        let mut out2 = Vec::new();
        assert_eq!(run_request(&req, &mut out2, &mut notify), 0);
        let text2 = String::from_utf8(out2).unwrap();
        assert!(text2.contains("loader_blocks_removed=0"));
        assert!(text2.contains("profile_backups=0"));
        assert!(notices.is_empty());
    }

    #[test]
    fn purge_deletes_only_whitelist_and_keeps_backups_config_and_targets() {
        let temp = TempDir::new("purge");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        let target = seed_root(&root);
        explicit_config(&root, &home);
        let bash = home.join(".bashrc");
        managed_profile(&bash, "user\n", "");

        let req = request(UninstallMode::Purge, &root, &home);
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("event=result mode=purge status=ok"));
        assert!(text.contains("files_removed=7"));
        assert!(text.contains("files_retained=0"));
        assert!(text.contains("config_retained=true"));
        assert!(text.contains("targets_untouched=true"));
        assert_eq!(fs::read_to_string(&bash).unwrap(), "user\n");
        for relative in [
            "generated/bash.sh",
            "generated/zsh.sh",
            "generated/powershell5.ps1",
            "generated/powershell7.ps1",
            "aliases.db",
            "aliases.db.open.lock",
            "operation.journal",
        ] {
            assert!(!root.join(relative).exists(), "{relative} purged");
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
        assert!(root.join("config.toml").exists());
        assert!(root.join("backups/rc/old.bak").exists());
        assert!(root.join("backups/db/old.db").exists());
        assert!(root.join("unrelated.txt").exists());
        assert!(home.join("backups/rc").is_dir());
    }

    #[test]
    fn malformed_profile_blocks_with_exit_6_and_no_writes() {
        let temp = TempDir::new("unsafe");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        seed_root(&root);
        explicit_config(&root, &home);
        let bash = home.join(".bashrc");
        let malformed = format!("before\n{END_MARKER}\nuser\n{START_MARKER}\nafter\n");
        fs::write(&bash, &malformed).unwrap();
        let zsh = home.join(".zshrc");
        managed_profile(&zsh, "zsh\n", "");
        let zsh_before = fs::read_to_string(&zsh).unwrap();

        let req = request(UninstallMode::Purge, &root, &home);
        let mut out = Vec::new();
        let mut notices = Vec::new();
        let mut notify = |message: &str| notices.push(message.to_string());
        let mut with_notify = req.clone();
        with_notify.notify_on_failure = true;
        assert_eq!(run_request(&with_notify, &mut out, &mut notify), 6);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("status=blocked code=loader_unsafe exit=6"));
        assert!(text.contains("event=result mode=purge"));
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("did not finish"));
        assert!(notices[0].contains("%LOCALAPPDATA%\\alias-manager"));
        assert!(notices[0].contains("backups\\"));
        assert!(notices[0].contains("referenced target file"));
        assert!(!notices[0].contains(&temp.path.to_string_lossy().to_string()));

        assert_eq!(fs::read_to_string(&bash).unwrap(), malformed);
        assert_eq!(fs::read_to_string(&zsh).unwrap(), zsh_before);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(root.join("operation.journal").exists());
        assert!(root.join("config.toml").exists());
        assert!(!home.join("backups/rc").exists());
    }

    #[test]
    fn unreadable_profile_blocks_with_exit_13_and_no_purge() {
        let temp = TempDir::new("unreadable");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        seed_root(&root);
        explicit_config(&root, &home);
        let ps7 = home.join("custom-ps7.ps1");
        fs::write(&ps7, [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();

        let req = request(UninstallMode::Purge, &root, &home);
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 13);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("status=blocked code=loader_unreadable exit=13"));
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert_eq!(fs::read(&ps7).unwrap(), [0xFFu8, 0xFE, 0x00, 0x80]);
    }

    #[test]
    fn runtime_failure_returns_13_reports_error_and_skips_purge_after_loader_failure() {
        let temp = TempDir::new("runtime");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        seed_root(&root);
        explicit_config(&root, &home);
        let bash = home.join(".bashrc");
        managed_profile(&bash, "user\n", "");
        // A regular file where the backup directory belongs makes the rewrite fail.
        let backup_blocker = home.join("backups/rc");
        fs::create_dir_all(backup_blocker.parent().unwrap()).unwrap();
        fs::write(&backup_blocker, "not a dir\n").unwrap();

        let req = request(UninstallMode::Purge, &root, &home);
        let mut out = Vec::new();
        let mut notices = Vec::new();
        let mut notify = |message: &str| notices.push(message.to_string());
        let mut with_notify = req.clone();
        with_notify.notify_on_failure = true;
        assert_eq!(run_request(&with_notify, &mut out, &mut notify), 13);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("event=error mode=purge code=loader_write_failed"));
        assert!(text.contains("status=error code=loader_write_failed exit=13"));
        assert_eq!(notices.len(), 1);
        assert!(fs::read_to_string(&bash).unwrap().contains(START_MARKER));
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(root.join("operation.journal").exists());
    }

    #[test]
    fn invalid_config_is_a_warning_and_cleanup_still_runs() {
        let temp = TempDir::new("bad-config");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        seed_root(&root);
        fs::write(root.join("config.toml"), "not = [valid toml\n").unwrap();
        let bash = home.join(".bashrc");
        managed_profile(&bash, "before\n", "after\n");

        let req = request(UninstallMode::Purge, &root, &home);
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("event=warning mode=purge code=config_invalid"));
        assert!(text.contains("status=ok"));
        assert!(!root.join("aliases.db").exists());
        assert!(!root.join("generated/bash.sh").exists());
        assert!(root.join("config.toml").exists());
        assert_eq!(fs::read_to_string(&bash).unwrap(), "before\nafter\n");
    }

    #[test]
    fn log_file_contains_summary_without_paths_or_secrets() {
        let temp = TempDir::new("log");
        let root = temp.path.join("cfg");
        let home = temp.path.join("home");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&home).unwrap();
        let target = seed_root(&root);
        explicit_config(&root, &home);
        let bash = home.join(".bashrc");
        managed_profile(&bash, "secret-ish user content\n", "");
        let log_path = temp.path.join("installer-uninstall.log");

        let mut req = request(UninstallMode::Retain, &root, &home);
        req.log = LogTarget::File(log_path.clone());
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 0);
        assert_eq!(
            fs::read_to_string(&log_path).unwrap(),
            String::from_utf8(out).unwrap()
        );
        let log = fs::read_to_string(&log_path).unwrap();
        assert!(log.contains("event=start mode=retain"));
        assert!(log.contains("event=result mode=retain status=ok"));
        assert!(!log.contains(&temp.path.to_string_lossy().to_string()));
        assert!(!log.contains("tool.py"));
        assert!(!log.contains("secret-ish"));
        assert!(!log.contains("USERPROFILE"));
        assert!(!log.contains("LOCALAPPDATA="));
        assert!(target.exists());
    }

    #[test]
    fn system_profile_context_is_refused_with_exit_12() {
        let temp = TempDir::new("systemprofile");
        let root = temp.path.join("cfg");
        fs::create_dir_all(&root).unwrap();
        let target = seed_root(&root);
        let system_home = temp.path.join("Windows/System32/config/systemprofile");
        fs::create_dir_all(&system_home).unwrap();
        let bash = system_home.join(".bashrc");
        managed_profile(&bash, "system\n", "");
        let before = fs::read_to_string(&bash).unwrap();

        let req = request(UninstallMode::Retain, &root, &system_home);
        let mut out = Vec::new();
        let mut no_notify = |_: &str| {};
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 12);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("code=system_profile_context"));
        assert_eq!(fs::read_to_string(&bash).unwrap(), before);
        assert!(root.join("aliases.db").exists());
        assert!(target.exists());

        // A config root inside systemprofile is refused as well.
        let system_root = temp
            .path
            .join("Windows/System32/config/systemprofile/AppData/Local/alias-manager");
        fs::create_dir_all(&system_root).unwrap();
        let mut req = request(UninstallMode::Purge, &system_root, &temp.path.join("home"));
        req.user_profile = None;
        let mut out = Vec::new();
        assert_eq!(run_request(&req, &mut out, &mut no_notify), 12);
        assert!(String::from_utf8(out)
            .unwrap()
            .contains("code=system_profile_context"));

        // Relative env/default config root is refused too.
        let rel_root = PathBuf::from("relative-aliasmgr-root");
        let req = UninstallRequest {
            mode: UninstallMode::Retain,
            yes: true,
            config_dir: Some(rel_root.clone()),
            user_profile: Some(temp.path.join("home")),
            log: LogTarget::None,
            notify_on_failure: false,
        };
        let mut out = Vec::new();
        // Explicit relative paths are argument errors (2); env-derived relative
        // roots are environment refusals (12). Both are non-zero guards.
        assert!(matches!(
            run_request(&req, &mut out, &mut no_notify),
            2 | 12
        ));
    }

    #[test]
    fn helper_module_path_guards_are_case_insensitive() {
        assert!(contains_system_profile_component(Path::new(
            r"C:\Windows\System32\config\SystemProfile\AppData"
        )));
        assert!(contains_system_profile_component(Path::new(
            "/var/lib/systemprofile"
        )));
        assert!(!contains_system_profile_component(Path::new(
            "/home/systemprofile-user"
        )));
    }

    #[test]
    fn core_error_exit_mapping_matches_cli_contract() {
        assert_eq!(alias_error_exit_code(&AliasError::UnsafePath), 6);
        assert_eq!(
            alias_error_exit_code(&AliasError::TargetMissing("x".into())),
            6
        );
        assert_eq!(alias_error_exit_code(&AliasError::NotFound("x".into())), 4);
        assert_eq!(alias_error_exit_code(&AliasError::ConfirmationRequired), 14);
        assert_eq!(alias_error_exit_code(&AliasError::PermissionDenied), 7);
        assert_eq!(
            alias_error_exit_code(&AliasError::Io(std::io::Error::other("x"))),
            13
        );
        assert_eq!(alias_error_exit_code(&AliasError::Config("x".into())), 1);
        assert_eq!(alias_error_exit_code(&AliasError::SchemaTooNew), 12);
        assert_eq!(alias_error_code(&AliasError::UnsafePath), "unsafe_path");
        assert_eq!(
            alias_error_code(&AliasError::Config("x".into())),
            "config_error"
        );
        assert_eq!(
            alias_error_code(&AliasError::Io(std::io::Error::other("x"))),
            "io_error"
        );
    }
}
