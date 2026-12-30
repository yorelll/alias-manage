//! Shared shell-integration setup used by the CLI, TUI and GUI.
//!
//! The module owns the small amount of policy that used to be duplicated at
//! each front end: which shells the user enabled (`shells.enabled`), how a
//! detected executable maps to a loader target, and what a confirmed setup
//! action does. Path resolution, marker handling, backups, atomic writes, the
//! sync lock and the operation journal all stay in `integration` and `sync`.

pub use crate::integration::LoaderBlockState;
use crate::{
    config::{AppConfig, AppPaths},
    detection::{self, ShellDetectionSource, ShellInstallation},
    error::AliasError,
    integration::{self, LoaderOutcome, LoaderTarget},
    model::{ShellKind, SUPPORTED_SHELLS},
    sync::{self, SyncRun},
};
use std::path::{Path, PathBuf};

/// The user's enabled intent, parsed from the stable spellings stored in
/// `config.toml`. Unknown or outdated spellings are ignored on read (loading a
/// configuration is permissive); `AppConfig::validate` rejects them on save.
pub fn enabled_shells(config: &AppConfig) -> Vec<ShellKind> {
    SUPPORTED_SHELLS
        .iter()
        .filter(|kind| {
            config
                .shells
                .enabled
                .iter()
                .any(|value| value.trim() == kind.as_str())
        })
        .cloned()
        .collect()
}

/// Replaces `shells.enabled` with the requested shells and saves the shared
/// configuration atomically. Does not install loaders or sync; callers that
/// want the full setup action use [`apply_shell_setup`]. Never enables a shell
/// that was not explicitly requested.
pub fn set_enabled_shells(paths: &AppPaths, shells: &[ShellKind]) -> Result<AppConfig, AliasError> {
    for kind in shells {
        if !SUPPORTED_SHELLS.contains(kind) {
            return Err(AliasError::Config(format!(
                "unsupported shell for integration: {}",
                kind.as_str()
            )));
        }
    }
    let mut config = paths.load_config()?;
    config.shells.enabled = SUPPORTED_SHELLS
        .iter()
        .filter(|kind| shells.contains(kind))
        .map(|kind| kind.as_str().to_string())
        .collect();
    config.validate()?;
    config.save(paths)?;
    Ok(config)
}

/// Re-reads configuration and adds or removes exactly one shell. Intended for
/// per-shell toggles so a concurrent enable from another entry point is never
/// dropped by a stale whole-list replacement. Disabling records the current
/// executable in `shells.seen`, so the startup prompt does not immediately
/// offer to enable the same shell again.
pub fn set_shell_enabled(
    paths: &AppPaths,
    kind: &ShellKind,
    enabled: bool,
) -> Result<AppConfig, AliasError> {
    if !SUPPORTED_SHELLS.contains(kind) {
        return Err(AliasError::Config(format!(
            "unsupported shell for integration: {}",
            kind.as_str()
        )));
    }
    let mut config = paths.load_config()?;
    let mut shells = enabled_shells(&config);
    if enabled {
        if !shells.contains(kind) {
            shells.push(kind.clone());
        }
    } else {
        shells.retain(|candidate| candidate != kind);
    }
    config.shells.enabled = SUPPORTED_SHELLS
        .iter()
        .filter(|candidate| shells.contains(candidate))
        .map(|candidate| candidate.as_str().to_string())
        .collect();
    if !enabled {
        record_seen_for(&mut config, kind);
    } else if let Ok(target) = integration::loader_target(&config, paths, kind.as_str()) {
        record_profile_history(&mut config, kind, &target.path);
    }
    config.validate()?;
    config.save(paths)?;
    Ok(config)
}

/// Records the current executable for detected shells so the GUI does not
/// prompt about them again until the executable changes.
pub fn mark_shells_seen(paths: &AppPaths, shells: &[ShellKind]) -> Result<AppConfig, AliasError> {
    let mut config = paths.load_config()?;
    for kind in SUPPORTED_SHELLS.iter().filter(|kind| shells.contains(kind)) {
        record_seen_for(&mut config, kind);
    }
    config.validate()?;
    config.save(paths)?;
    Ok(config)
}

fn record_seen_for(config: &mut AppConfig, kind: &ShellKind) {
    let installation = detection::detect_shell(config, kind);
    if installation.detected {
        if let Some(executable) = installation.executable {
            config.shells.seen.insert(
                kind.as_str().to_string(),
                executable.to_string_lossy().into_owned(),
            );
        }
    }
}

/// True when a detected shell's current executable was already dismissed for
/// this configuration. A different executable (reinstall/new path) is not
/// suppressed, so genuinely new installs still get one prompt.
pub fn shell_prompt_dismissed(config: &AppConfig, installation: &ShellInstallation) -> bool {
    let Some(executable) = installation.executable.as_ref() else {
        return false;
    };
    config
        .shells
        .seen
        .get(installation.kind.as_str())
        .is_some_and(|seen| Path::new(seen) == executable)
}

/// Loader status for one shell. `Unavailable` means this platform/config has
/// no profile target yet (for example PowerShell 5.1 on Linux), which the UI
/// must resolve by asking for a profile path rather than by installing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderStatus {
    Installed,
    Missing,
    Unavailable,
    Error { code: String, detail: String },
}

impl LoaderStatus {
    pub fn is_installed(&self) -> bool {
        matches!(self, LoaderStatus::Installed)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            LoaderStatus::Installed => "installed",
            LoaderStatus::Missing => "missing",
            LoaderStatus::Unavailable => "unavailable",
            LoaderStatus::Error { .. } => "error",
        }
    }
}

/// The user-visible next step for a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupAction {
    /// Detected and already integrated; confirming only persists user intent.
    Enable,
    /// Detected; install the loader block and sync after confirmation.
    InstallLoader,
    /// Not detected, or no profile target exists yet; ask for executable and
    /// profile/RC paths.
    NeedsPath,
    /// Windows WSL bash. Its profile lives inside the distribution, so Alias
    /// Manager must not write a Windows profile for it.
    WslManual,
}

impl SetupAction {
    pub fn as_str(self) -> &'static str {
        match self {
            SetupAction::Enable => "enable",
            SetupAction::InstallLoader => "install_loader",
            SetupAction::NeedsPath => "needs_path",
            SetupAction::WslManual => "wsl_manual",
        }
    }
}

/// Read-only plan for one shell. Building a plan never writes configuration,
/// profiles or generated files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSetupPlan {
    pub kind: ShellKind,
    pub detected: bool,
    pub executable: Option<PathBuf>,
    pub source: ShellDetectionSource,
    pub wsl: bool,
    pub enabled: bool,
    pub loader_target: Option<PathBuf>,
    pub loader_status: LoaderStatus,
    pub action: SetupAction,
}

/// Preview of the marked loader block and its target path. Returned before a
/// confirmed install so the user can see exactly which file would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderPreview {
    pub target: PathBuf,
    pub powershell: bool,
    pub block: String,
}

/// Options for a confirmed setup action. `sync` defaults to false; the CLI
/// doctor passes `true` because "enable" means "ready in the next shell".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellSetupOptions {
    pub executable: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    pub sync: bool,
}

impl ShellSetupOptions {
    pub fn syncing() -> Self {
        Self {
            sync: true,
            ..Self::default()
        }
    }
}

/// Per-step outcome of a confirmed setup action. Loader and sync failures are
/// reported here after the configuration was saved, so a caller can show the
/// exact failing step instead of claiming the integration is healthy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSetupOutcome {
    pub kind: ShellKind,
    pub enabled: bool,
    pub executable: Option<PathBuf>,
    pub loader_target: Option<PathBuf>,
    pub loader_changed: bool,
    pub loader_installed: bool,
    pub loader_error: Option<String>,
    pub loader_error_code: Option<String>,
    pub sync: Option<SyncRun>,
    pub sync_error: Option<String>,
    pub warnings: Vec<String>,
}

impl ShellSetupOutcome {
    pub fn has_errors(&self) -> bool {
        self.loader_error.is_some()
            || self.sync_error.is_some()
            || self.sync.as_ref().map(SyncRun::failed).unwrap_or(false)
    }
}

/// One reason a target shell cannot load aliases yet. Interactive front ends
/// share this check so the GUI, TUI and CLI cannot disagree about what
/// "ready" means (`enabled` intent plus a verifiable loader block). Path,
/// marker and error-code rules still live in `integration`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellReadinessProblem {
    pub kind: ShellKind,
    /// Stable code: `shell_disabled`, `loader_missing` or a `loader_*` code.
    pub code: &'static str,
    pub message: String,
    pub loader_target: Option<PathBuf>,
}

/// Preflights the requested target shells without writing anything. Unknown
/// shells are ignored (aliases only support the four `SUPPORTED_SHELLS`), and
/// the returned problems use canonical shell order.
pub fn shell_readiness_problems(
    config: &AppConfig,
    paths: &AppPaths,
    shells: &[ShellKind],
) -> Result<Vec<ShellReadinessProblem>, AliasError> {
    shell_readiness_problems_with(config, paths, shells, true)
}

/// Same as [`shell_readiness_problems`] with an explicit loader probe toggle.
/// The CLI uses `check_loader = false` for `--no-sync` (the enabled intent is
/// still required, but the loader check is deferred to the later sync).
pub fn shell_readiness_problems_with(
    config: &AppConfig,
    paths: &AppPaths,
    shells: &[ShellKind],
    check_loader: bool,
) -> Result<Vec<ShellReadinessProblem>, AliasError> {
    let targets = SUPPORTED_SHELLS
        .iter()
        .filter(|kind| shells.contains(kind))
        .cloned()
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let enabled = enabled_shells(config);
    let mut problems = Vec::new();
    for kind in targets {
        if !enabled.contains(&kind) {
            let target = integration::loader_target(config, paths, kind.as_str())
                .ok()
                .map(|target| target.path);
            problems.push(ShellReadinessProblem {
                message: format!("{} integration is not enabled", kind.label()),
                kind,
                code: "shell_disabled",
                loader_target: target,
            });
            continue;
        }
        if !check_loader {
            continue;
        }
        match integration::loader_status_with_config(config, paths, kind.as_str()) {
            Ok(outcome) if outcome.installed => {}
            Ok(outcome) => problems.push(ShellReadinessProblem {
                message: format!(
                    "{} loader block is not installed at {}",
                    kind.label(),
                    outcome.target.display()
                ),
                kind,
                code: "loader_missing",
                loader_target: Some(outcome.target),
            }),
            Err(error) => {
                let target = integration::loader_target(config, paths, kind.as_str())
                    .ok()
                    .map(|target| target.path);
                problems.push(ShellReadinessProblem {
                    message: format!(
                        "{} loader cannot be verified ({}: {error})",
                        kind.label(),
                        integration::loader_error_code(&error)
                    ),
                    kind,
                    code: integration::loader_error_code(&error),
                    loader_target: target,
                });
            }
        }
    }
    Ok(problems)
}

/// Sentinel accepted by [`plan_shell_setup`] and [`apply_shell_setup`] in the
/// executable/profile override slots. It means "remove the configured override
/// and use detection/platform defaults again". A real relative path is never
/// valid (overrides must be absolute), so this value cannot collide with one.
pub const CLEAR_OVERRIDE: &str = "__aliasmgr_default__";

fn is_clear_override(path: &Path) -> bool {
    path == Path::new(CLEAR_OVERRIDE)
}

fn normalize_override(label: &str, path: &Path) -> Result<PathBuf, AliasError> {
    if path.as_os_str().is_empty() {
        return Err(AliasError::Config(format!("{label} must not be empty")));
    }
    let expanded = crate::config::expand_home_path(path);
    if !expanded.is_absolute() {
        return Err(AliasError::Config(format!(
            "{label} must be absolute; use ~/... to expand the home directory (got {})",
            path.display()
        )));
    }
    Ok(expanded)
}

/// Remembers a profile/RC path for `kind` so uninstall can still find a
/// marker block left behind after an override is changed or cleared.
fn record_profile_history(config: &mut AppConfig, kind: &ShellKind, path: &Path) {
    let entry = config
        .shells
        .previous_profiles
        .entry(kind.as_str().to_string())
        .or_default();
    if !entry.iter().any(|existing| existing == path) {
        entry.push(path.to_path_buf());
    }
}

fn apply_overrides(
    config: &mut AppConfig,
    kind: &ShellKind,
    executable: Option<&Path>,
    profile: Option<&Path>,
) -> Result<(), AliasError> {
    if let Some(path) = executable {
        if is_clear_override(path) {
            config.shells.executables.remove(kind.as_str());
        } else {
            let path = normalize_override(&format!("executable path for {}", kind.as_str()), path)?;
            config
                .shells
                .executables
                .insert(kind.as_str().to_string(), path);
        }
    }
    if let Some(path) = profile {
        let slot = match kind {
            ShellKind::Bash => &mut config.shells.bash_rc_path,
            ShellKind::Zsh => &mut config.shells.zsh_rc_path,
            ShellKind::PowerShell5 => &mut config.shells.powershell5_profile_path,
            ShellKind::PowerShell7 => &mut config.shells.powershell7_profile_path,
            _ => {
                return Err(AliasError::Config(format!(
                    "unsupported shell for integration: {}",
                    kind.as_str()
                )))
            }
        };
        let previous = slot.clone();
        if is_clear_override(path) {
            *slot = None;
        } else {
            *slot = Some(normalize_override(
                &format!("profile path for {}", kind.as_str()),
                path,
            )?);
        }
        if let Some(previous) = previous {
            if slot.as_deref() != Some(previous.as_path()) {
                record_profile_history(config, kind, &previous);
            }
        }
    }
    Ok(())
}

fn effective_config(
    config: &AppConfig,
    kind: &ShellKind,
    executable: Option<&Path>,
    profile: Option<&Path>,
) -> Result<AppConfig, AliasError> {
    let mut effective = config.clone();
    apply_overrides(&mut effective, kind, executable, profile)?;
    Ok(effective)
}

/// Plans one shell without writing anything. `executable_override` and
/// `profile_override` are previewed in memory; callers that want to persist
/// them use [`apply_shell_setup`] or the settings editor.
pub fn plan_shell_setup(
    config: &AppConfig,
    paths: &AppPaths,
    kind: &ShellKind,
    executable_override: Option<&Path>,
    profile_override: Option<&Path>,
) -> Result<ShellSetupPlan, AliasError> {
    let effective = effective_config(config, kind, executable_override, profile_override)?;
    let installation = detection::detect_shell(&effective, kind);
    plan_with_installation(&effective, paths, &installation)
}

/// Same as [`plan_shell_setup`] but reuses an installation row from
/// [`detection::detect_shells`], so setup UIs do not probe versions twice.
pub fn plan_shell_setup_with_installation(
    config: &AppConfig,
    paths: &AppPaths,
    kind: &ShellKind,
    installation: &ShellInstallation,
    executable_override: Option<&Path>,
    profile_override: Option<&Path>,
) -> Result<ShellSetupPlan, AliasError> {
    let effective = effective_config(config, kind, executable_override, profile_override)?;
    plan_with_installation(&effective, paths, installation)
}

fn plan_with_installation(
    config: &AppConfig,
    paths: &AppPaths,
    installation: &ShellInstallation,
) -> Result<ShellSetupPlan, AliasError> {
    let target = integration::loader_target(config, paths, installation.kind.as_str());
    let (loader_target, loader_status) = match target {
        Ok(LoaderTarget { path, .. }) => {
            let status = match integration::loader_status_with_config(
                config,
                paths,
                installation.kind.as_str(),
            ) {
                Ok(outcome) if outcome.installed => LoaderStatus::Installed,
                Ok(_) => LoaderStatus::Missing,
                Err(error) => LoaderStatus::Error {
                    code: integration::loader_error_code(&error).to_string(),
                    detail: error.to_string(),
                },
            };
            (Some(path), status)
        }
        Err(AliasError::ShellNotInstalled) => (None, LoaderStatus::Unavailable),
        Err(error) => (
            None,
            LoaderStatus::Error {
                code: integration::loader_error_code(&error).to_string(),
                detail: error.to_string(),
            },
        ),
    };
    let action = if installation.wsl {
        SetupAction::WslManual
    } else if !installation.detected || loader_target.is_none() {
        SetupAction::NeedsPath
    } else if loader_status.is_installed() {
        SetupAction::Enable
    } else {
        SetupAction::InstallLoader
    };
    Ok(ShellSetupPlan {
        kind: installation.kind.clone(),
        detected: installation.detected,
        executable: installation.executable.clone(),
        source: installation.source,
        wsl: installation.wsl,
        enabled: enabled_shells(config).contains(&installation.kind),
        loader_target,
        loader_status,
        action,
    })
}

/// Returns the marked loader block and target path without writing. `Ok(None)`
/// means this platform/configuration has no resolvable profile yet.
pub fn preview_loader(
    config: &AppConfig,
    paths: &AppPaths,
    kind: &ShellKind,
    executable_override: Option<&Path>,
    profile_override: Option<&Path>,
) -> Result<Option<LoaderPreview>, AliasError> {
    let effective = effective_config(config, kind, executable_override, profile_override)?;
    match integration::expected_loader_for(&effective, paths, kind.as_str()) {
        Ok((target, block)) => Ok(Some(LoaderPreview {
            target: target.path,
            powershell: target.powershell,
            block,
        })),
        Err(AliasError::ShellNotInstalled) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Default profile/RC path for a shell, including configured overrides. Used
/// as the prefilled value in path prompts.
pub fn default_profile_path(
    config: &AppConfig,
    paths: &AppPaths,
    kind: &ShellKind,
) -> Option<PathBuf> {
    integration::loader_target(config, paths, kind.as_str())
        .ok()
        .map(|target| target.path)
}

/// Confirmed setup: persist enabled intent and any path overrides, install the
/// loader when possible, then sync the shell. The caller must have obtained
/// explicit confirmation before calling this.
pub fn apply_shell_setup(
    paths: &AppPaths,
    kind: &ShellKind,
    options: &ShellSetupOptions,
) -> Result<ShellSetupOutcome, AliasError> {
    if !SUPPORTED_SHELLS.contains(kind) {
        return Err(AliasError::Config(format!(
            "unsupported shell for integration: {}",
            kind.as_str()
        )));
    }
    let mut config = paths.load_config()?;
    apply_overrides(
        &mut config,
        kind,
        options.executable.as_deref(),
        options.profile.as_deref(),
    )?;
    let installation = detection::detect_shell(&config, kind);
    if installation.wsl {
        return Err(AliasError::ShellNotReady(format!(
            "{} resolves to the WSL launcher; run aliasmgr doctor inside the WSL distribution",
            kind.label()
        )));
    }
    if !installation.detected {
        return Err(AliasError::ShellNotReady(format!(
            "{} executable was not found; provide the executable path in doctor",
            kind.label()
        )));
    }
    let target = match integration::loader_target(&config, paths, kind.as_str()) {
        Ok(target) => target,
        Err(AliasError::ShellNotInstalled) => {
            return Err(AliasError::ShellNotReady(format!(
                "{} has no profile path on this platform; provide one in doctor",
                kind.label()
            )))
        }
        Err(error) => return Err(error),
    };

    let mut enabled = enabled_shells(&config);
    if !enabled.contains(kind) {
        enabled.push(kind.clone());
        enabled = SUPPORTED_SHELLS
            .iter()
            .filter(|candidate| enabled.contains(candidate))
            .cloned()
            .collect();
    }
    config.shells.enabled = enabled
        .iter()
        .map(|candidate| candidate.as_str().to_string())
        .collect();
    record_profile_history(&mut config, kind, &target.path);
    config.validate()?;
    config.save(paths)?;

    let mut warnings = Vec::new();
    let (loader_changed, loader_installed, loader_error, loader_error_code) =
        match integration::install_loader_with_config(&config, paths, kind.as_str()) {
            Ok(LoaderOutcome {
                changed, installed, ..
            }) => (changed, installed, None, None),
            Err(error) => (
                false,
                false,
                Some(error.to_string()),
                Some(integration::loader_error_code(&error).to_string()),
            ),
        };
    if let Some(code) = &loader_error_code {
        warnings.push(format!("loader install failed ({code})"));
    }

    let (sync_run, sync_error) = if options.sync {
        match sync::sync_shells(&paths.root, std::slice::from_ref(kind)) {
            Ok(run) => (Some(run), None),
            Err(error) => (None, Some(error.to_string())),
        }
    } else {
        (None, None)
    };

    Ok(ShellSetupOutcome {
        kind: kind.clone(),
        enabled: true,
        executable: installation.executable,
        loader_target: Some(target.path),
        loader_changed,
        loader_installed,
        loader_error,
        loader_error_code,
        sync: sync_run,
        sync_error,
        warnings,
    })
}

/// Per-shell loader operation offered by the GUI and TUI settings panels.
/// These are the advanced single-shell actions; first-run/enable/doctor still
/// use [`plan_shell_setup`] / [`apply_shell_setup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderAction {
    /// Install the marked loader block when missing, or replace/relocate a
    /// stale, hand-edited, relocated or other-config-root block. Equivalent to
    /// the CLI `shell install` ordering: enable intent only after success.
    InstallRepair,
    /// Remove the marked loader block (leaving other profile content intact)
    /// and then disable the shell. Equivalent to CLI `shell uninstall` order.
    Uninstall,
}

impl LoaderAction {
    pub fn as_str(self) -> &'static str {
        match self {
            LoaderAction::InstallRepair => "install_repair",
            LoaderAction::Uninstall => "uninstall",
        }
    }

    /// Parses the stable IPC/CLI spelling. Unknown values are rejected so a
    /// typo can never be treated as a destructive or enabling operation.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "install_repair" => Some(LoaderAction::InstallRepair),
            "uninstall" => Some(LoaderAction::Uninstall),
            _ => None,
        }
    }
}

/// What the operation will do to the managed block in the profile/RC file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderBlockChange {
    /// The profile will not be modified by this action.
    None,
    /// No managed block exists; the expected block will be appended (creating
    /// the profile and parent directory when needed).
    Write,
    /// An existing managed block will be replaced or relocated to the end.
    Replace,
    /// The managed block will be removed; all other profile content stays.
    Remove,
}

impl LoaderBlockChange {
    pub fn as_str(self) -> &'static str {
        match self {
            LoaderBlockChange::None => "none",
            LoaderBlockChange::Write => "write",
            LoaderBlockChange::Replace => "replace",
            LoaderBlockChange::Remove => "remove",
        }
    }
}

/// Backup/retention impact of a loader operation. Profile writes keep a
/// timestamped copy under `<profile parent>/backups/rc` (rotated to the
/// effective retention limit), matching `common::write_profile_content_with_keep`.
/// A freshly created backup is always protected, so the effective limit is
/// `backups.rc_keep.max(1)` even when `rc_keep` is configured as 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderBackupPreview {
    /// Directory where a backup is written when the profile is rewritten.
    pub directory: Option<PathBuf>,
    /// Effective maximum retained profile backups: `backups.rc_keep.max(1)`.
    pub keep: usize,
    /// True only when an existing profile will actually be rewritten; a new
    /// profile, an unchanged block or a read-only plan never creates a backup.
    pub will_create: bool,
}

/// Reason a loader action cannot be applied from the shared API. Stable
/// `code` values: `wsl_manual`, `loader_unavailable`, `loader_unsafe`,
/// `loader_unreadable`, `loader_permission`, `loader_io`, `loader_config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderActionBlocker {
    pub code: String,
    pub detail: String,
}

/// Read-only impact preview for one shell loader operation. Building a plan
/// never writes configuration, profiles, backups, generated files or the
/// database. Apply only after the user has explicitly confirmed this preview.
///
/// Invariants shown to the user: the alias database, generated files and the
/// user's target executables/files are never modified or deleted by a loader
/// action; only the marked block in the resolved profile/RC target, the
/// `shells.enabled` intent and (when uninstall disables a detected shell) the
/// `shells.seen` dismissal snapshot change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderActionPlan {
    pub kind: ShellKind,
    pub action: LoaderAction,
    /// Resolved profile/RC target, or `None` when no target exists/validates.
    pub target: Option<PathBuf>,
    /// Current state of the managed block (missing, valid, stale, written for
    /// another config root, unreadable, unsafe, unavailable or config error).
    pub current: LoaderBlockState,
    /// Other supported shells whose profile path resolves to the same target.
    /// One managed block can source only one generated file; this is a caveat,
    /// not an automatic refusal (matching the CLI).
    pub shared_with: Vec<ShellKind>,
    pub enabled: bool,
    pub detected: bool,
    pub wsl: bool,
    /// Expected managed block for `InstallRepair` (never written by planning).
    pub block: Option<String>,
    /// Managed block currently in the profile when markers are safely paired;
    /// shown in the preview as the block that would be replaced/removed.
    pub current_block: Option<String>,
    /// Block change if confirmed. `None` when the action is blocked.
    pub block_change: LoaderBlockChange,
    /// Enabled-intent change if confirmed: `Some(true)` enables,
    /// `Some(false)` disables, `None` leaves intent unchanged.
    pub enabled_change: Option<bool>,
    pub backup: LoaderBackupPreview,
    /// Set when this operation is refused before writing anything.
    pub blocked: Option<LoaderActionBlocker>,
}

impl LoaderActionPlan {
    pub fn can_apply(&self) -> bool {
        self.blocked.is_none()
    }

    pub fn is_shared(&self) -> bool {
        !self.shared_with.is_empty()
    }
}

/// Plans one loader install/repair/remove operation without writing anything.
/// The caller must obtain explicit confirmation for the returned plan before
/// calling [`apply_loader_action`].
pub fn plan_loader_action(
    config: &AppConfig,
    paths: &AppPaths,
    kind: &ShellKind,
    action: LoaderAction,
) -> Result<LoaderActionPlan, AliasError> {
    let installation = detection::detect_shell(config, kind);
    plan_loader_action_with_installation(config, paths, &installation, action)
}

/// Same as [`plan_loader_action`] but reuses an installation row the caller
/// already detected, avoiding a second bounded version probe.
pub fn plan_loader_action_with_installation(
    config: &AppConfig,
    paths: &AppPaths,
    installation: &ShellInstallation,
    action: LoaderAction,
) -> Result<LoaderActionPlan, AliasError> {
    let kind = &installation.kind;
    if !SUPPORTED_SHELLS.contains(kind) {
        return Err(AliasError::Config(format!(
            "unsupported shell for integration: {}",
            kind.as_str()
        )));
    }
    let inspection = integration::inspect_loader_with_config(config, paths, kind.as_str());
    let target = inspection.target.clone();
    let shared_with = match &target {
        Some(path) => SUPPORTED_SHELLS
            .iter()
            .filter(|other| *other != kind)
            .filter(|other| {
                integration::loader_target(config, paths, other.as_str())
                    .map(|candidate| integration::same_loader_target(&candidate.path, path))
                    .unwrap_or(false)
            })
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    let enabled = enabled_shells(config).contains(kind);
    let blocked = if installation.wsl {
        Some(LoaderActionBlocker {
            code: "wsl_manual".to_string(),
            detail: format!(
                "{} resolves to the WSL launcher; run aliasmgr doctor inside the WSL distribution",
                kind.label()
            ),
        })
    } else {
        match &inspection.state {
            LoaderBlockState::Unavailable => Some(LoaderActionBlocker {
                code: "loader_unavailable".to_string(),
                detail: format!(
                    "{} has no profile/RC target on this platform; configure a profile path first",
                    kind.label()
                ),
            }),
            LoaderBlockState::Unsafe { detail } => Some(LoaderActionBlocker {
                code: "loader_unsafe".to_string(),
                detail: detail.clone(),
            }),
            LoaderBlockState::Unreadable { code, detail } => Some(LoaderActionBlocker {
                code: code.clone(),
                detail: detail.clone(),
            }),
            LoaderBlockState::Error { code, detail } => Some(LoaderActionBlocker {
                code: code.clone(),
                detail: detail.clone(),
            }),
            LoaderBlockState::Missing
            | LoaderBlockState::Valid
            | LoaderBlockState::Stale
            | LoaderBlockState::OtherConfigRoot => None,
        }
    };
    let (block_change, enabled_change) = if blocked.is_some() {
        (LoaderBlockChange::None, None)
    } else {
        match action {
            LoaderAction::InstallRepair => {
                let change = match inspection.state {
                    LoaderBlockState::Valid => LoaderBlockChange::None,
                    LoaderBlockState::Missing => LoaderBlockChange::Write,
                    LoaderBlockState::Stale | LoaderBlockState::OtherConfigRoot => {
                        LoaderBlockChange::Replace
                    }
                    _ => LoaderBlockChange::None,
                };
                let intent = if enabled { None } else { Some(true) };
                (change, intent)
            }
            LoaderAction::Uninstall => {
                let change = match inspection.state {
                    LoaderBlockState::Missing => LoaderBlockChange::None,
                    LoaderBlockState::Valid
                    | LoaderBlockState::Stale
                    | LoaderBlockState::OtherConfigRoot => LoaderBlockChange::Remove,
                    _ => LoaderBlockChange::None,
                };
                let intent = if enabled { Some(false) } else { None };
                (change, intent)
            }
        }
    };
    let profile_exists = target.as_ref().is_some_and(|path| path.exists());
    let block_changes_profile = matches!(
        block_change,
        LoaderBlockChange::Write | LoaderBlockChange::Replace | LoaderBlockChange::Remove
    );
    let backup = LoaderBackupPreview {
        directory: target
            .as_ref()
            .map(|path| integration::profile_backup_dir(path)),
        keep: integration::effective_rc_backup_keep(config.backups.rc_keep),
        will_create: blocked.is_none() && block_changes_profile && profile_exists,
    };
    let block = if action == LoaderAction::InstallRepair {
        inspection.expected_block.clone()
    } else {
        None
    };
    Ok(LoaderActionPlan {
        kind: kind.clone(),
        action,
        target,
        current: inspection.state,
        shared_with,
        enabled,
        detected: installation.detected,
        wsl: installation.wsl,
        block,
        current_block: inspection.current_block,
        block_change,
        enabled_change,
        backup,
        blocked,
    })
}

/// Per-step result of a confirmed loader action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderActionOutcome {
    pub kind: ShellKind,
    pub action: LoaderAction,
    pub target: PathBuf,
    /// True when the profile content actually changed.
    pub loader_changed: bool,
    /// What actually happened to the managed block (`None` when unchanged).
    pub block_change: LoaderBlockChange,
    /// Whether the expected block is installed after the action.
    pub loader_installed: bool,
    /// Enabled intent after the action.
    pub enabled: bool,
    /// True when this action changed `shells.enabled` for this shell.
    pub enabled_changed: bool,
    /// True when an existing profile was backed up before being rewritten.
    pub backup_created: bool,
    /// Backup directory when a backup was created.
    pub backup_dir: Option<PathBuf>,
}

/// Confirmed loader action. The caller must have shown the plan preview and
/// obtained explicit confirmation first.
///
/// Ordering matches the CLI: install writes the loader first and enables only
/// after it succeeds; uninstall removes the loader first and disables only
/// after it succeeds. A failure therefore leaves `shells.enabled` unchanged.
/// For install/repair the profile write and the enable write are one
/// rollback-protected step: if saving the configuration fails, the profile
/// and any profile backup created or pruned by this call are restored. For
/// uninstall, if the profile removal succeeds but saving the configuration
/// then fails, the removal is already applied while intent stays unchanged;
/// callers should re-read shell status after any error. Both actions are
/// idempotent and only touch the marked block, `shells.enabled` and (when
/// uninstall disables a detected shell) the `shells.seen` dismissal snapshot;
/// they never modify the alias database, generated files or user target files.
pub fn apply_loader_action(
    paths: &AppPaths,
    kind: &ShellKind,
    action: LoaderAction,
) -> Result<LoaderActionOutcome, AliasError> {
    if !SUPPORTED_SHELLS.contains(kind) {
        return Err(AliasError::Config(format!(
            "unsupported shell for integration: {}",
            kind.as_str()
        )));
    }
    let config = paths.load_config()?;
    // Recompute the impact against the current shared config for WSL refusal
    // and backup bookkeeping; the integration functions below re-read the
    // profile immediately before writing.
    let plan = plan_loader_action(&config, paths, kind, action)?;
    if let Some(blocker) = plan
        .blocked
        .as_ref()
        .filter(|blocker| blocker.code == "wsl_manual")
    {
        return Err(AliasError::ShellNotReady(blocker.detail.clone()));
    }
    let existed_before = plan.target.as_ref().is_some_and(|path| path.exists());
    let backup_dir = plan
        .target
        .as_ref()
        .map(|path| integration::profile_backup_dir(path));
    let before_enabled = plan.enabled;
    let (outcome, saved) = match action {
        LoaderAction::InstallRepair => {
            integration::install_loader_with_rollback(paths, kind.as_str(), |_config, _outcome| {
                set_shell_enabled(paths, kind, true)
            })?
        }
        LoaderAction::Uninstall => {
            let outcome = integration::uninstall_loader(paths, kind.as_str())?;
            let saved = set_shell_enabled(paths, kind, false)?;
            (outcome, saved)
        }
    };
    let enabled = enabled_shells(&saved).contains(kind);
    let backup_created = outcome.changed && existed_before;
    let block_change = if outcome.changed {
        match action {
            LoaderAction::InstallRepair => plan.block_change,
            LoaderAction::Uninstall => LoaderBlockChange::Remove,
        }
    } else {
        LoaderBlockChange::None
    };
    Ok(LoaderActionOutcome {
        kind: kind.clone(),
        action,
        target: outcome.target,
        loader_changed: outcome.changed,
        block_change,
        loader_installed: outcome.installed,
        enabled,
        enabled_changed: enabled != before_enabled,
        backup_created,
        backup_dir: if backup_created { backup_dir } else { None },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Database;
    use std::fs;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-shell-setup-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// Marks a fake executable runnable on Unix (detection requires 0o111).
    fn mark_executable(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let _ = path;
        }
    }

    fn fake_executable(root: &Path) -> PathBuf {
        let path = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&path);
        path
    }

    /// Restores a process-wide OS variable when dropped. Only used in tests
    /// holding `crate::ENV_LOCK`, so parallel tests never observe the change.
    struct EnvGuard {
        key: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &Path) -> Self {
            let previous = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    fn save_config(paths: &AppPaths, config: &AppConfig) {
        config.save(paths).unwrap();
    }

    fn configured_bash(root: &Path) -> (AppPaths, AppConfig) {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config
            .shells
            .executables
            .insert("bash".into(), fake_executable(root));
        config.save(&paths).unwrap();
        (paths, config)
    }

    #[test]
    fn enabled_shells_uses_stable_spellings_and_canonical_order() {
        let mut config = AppConfig::default();
        config.shells.enabled = vec![
            "powershell7".into(),
            "bash".into(),
            "power_shell5".into(),
            "fish".into(),
            "bash".into(),
        ];
        assert_eq!(
            enabled_shells(&config),
            vec![ShellKind::Bash, ShellKind::PowerShell7]
        );
        config.shells.enabled = vec!["zsh".into(), "powershell5".into()];
        assert_eq!(
            enabled_shells(&config),
            vec![ShellKind::Zsh, ShellKind::PowerShell5]
        );
    }

    #[test]
    fn set_enabled_shells_persists_deduplicated_canonical_values() {
        let root = temp_root("enabled");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("custom-bashrc"));
        config.save(&paths).unwrap();

        let saved = set_enabled_shells(
            &paths,
            &[
                ShellKind::PowerShell7,
                ShellKind::Bash,
                ShellKind::PowerShell7,
            ],
        )
        .unwrap();
        assert_eq!(
            saved.shells.enabled,
            vec!["bash".to_string(), "powershell7".to_string()]
        );
        let reloaded = paths.load_config().unwrap();
        assert_eq!(reloaded.shells.enabled, saved.shells.enabled);
        assert_eq!(
            reloaded.shells.bash_rc_path,
            Some(root.join("custom-bashrc"))
        );

        let cleared = set_enabled_shells(&paths, &[]).unwrap();
        assert!(cleared.shells.enabled.is_empty());
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn set_enabled_shells_rejects_unsupported_shells_without_writing() {
        let root = temp_root("unsupported");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        assert!(matches!(
            set_enabled_shells(&paths, &[ShellKind::Fish]),
            Err(AliasError::Config(message)) if message.contains("unsupported")
        ));
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn plan_reports_needs_path_for_undetected_shells_and_does_not_write() {
        let root = temp_root("plan-missing");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        // An explicitly configured but missing path is authoritative, so PATH
        // and known installation directories cannot make this test flaky on a
        // machine that happens to have Bash installed.
        config
            .shells
            .executables
            .insert("bash".into(), root.join("missing-bash"));
        let plan = plan_shell_setup(&config, &paths, &ShellKind::Bash, None, None).unwrap();
        assert!(!plan.detected);
        assert_eq!(plan.action, SetupAction::NeedsPath);
        assert!(!paths.config_file().exists());
        assert!(!root.join("bashrc").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn plan_previews_a_manual_install_without_writing_and_apply_is_idempotent() {
        let root = temp_root("plan-apply");
        let (paths, config) = configured_bash(&root);
        let profile = root.join("bashrc");
        let plan = plan_shell_setup(&config, &paths, &ShellKind::Bash, None, None).unwrap();
        assert!(plan.detected);
        assert_eq!(plan.source, ShellDetectionSource::Manual);
        assert_eq!(plan.action, SetupAction::InstallLoader);
        assert_eq!(plan.loader_target, Some(profile.clone()));
        assert_eq!(plan.loader_status, LoaderStatus::Missing);

        let preview = preview_loader(&config, &paths, &ShellKind::Bash, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(preview.target, profile);
        assert!(preview.block.contains(crate::shells::common::START_MARKER));
        assert!(preview.block.contains(crate::shells::common::END_MARKER));
        assert!(!profile.exists(), "preview must not write the profile");

        // No aliases exist yet, so sync is a successful no-op.
        let first =
            apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::syncing()).unwrap();
        assert!(first.enabled);
        assert!(first.loader_changed);
        assert!(first.loader_installed);
        assert!(first.loader_error.is_none());
        assert!(first.sync_error.is_none());
        assert!(profile.exists());
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));

        let second =
            apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::syncing()).unwrap();
        assert!(!second.loader_changed, "apply must be idempotent");
        assert!(second.loader_installed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_syncs_an_existing_alias_and_reports_loader_and_sync_steps() {
        let root = temp_root("apply-sync");
        let (paths, _) = configured_bash(&root);
        let database = Database::open(root.join("aliases.db")).unwrap();
        let alias = crate::model::AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        database.insert_alias(&alias).unwrap();

        let outcome =
            apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::syncing()).unwrap();
        assert!(outcome.loader_installed);
        let run = outcome.sync.expect("sync step runs");
        assert_eq!(run.results.len(), 1);
        assert_eq!(run.results[0].shell, ShellKind::Bash);
        assert!(!run.failed());
        assert!(root.join("generated/bash.sh").exists());
        let reload = sync::reload_command(&root, &ShellKind::Bash);
        assert!(reload.contains("bash.sh"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_rejects_missing_executables_without_enabling_the_shell() {
        let root = temp_root("apply-missing");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        let missing = root.join("does-not-exist");
        let options = ShellSetupOptions {
            executable: Some(missing),
            profile: Some(root.join("bashrc")),
            sync: true,
        };
        assert!(matches!(
            apply_shell_setup(&paths, &ShellKind::Bash, &options),
            Err(AliasError::ShellNotReady(message)) if message.contains("not found")
        ));
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        assert!(!root.join("bashrc").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_does_not_write_a_windows_profile_for_wsl_bash() {
        if !cfg!(windows) {
            return;
        }
        let _env_lock = crate::ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = temp_root("apply-wsl");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        // Build a fake SystemRoot so this test is exercised on every Windows
        // host, whether or not a real WSL launcher is installed.
        let system_root = root.join("SystemRoot");
        fs::create_dir_all(system_root.join("System32")).unwrap();
        let wsl = system_root.join("System32").join("bash.exe");
        fs::write(&wsl, b"fake wsl launcher\n").unwrap();
        let _env = EnvGuard::set("SystemRoot", &system_root);
        config.shells.executables.insert("bash".into(), wsl);
        config.save(&paths).unwrap();
        let plan = plan_shell_setup(&config, &paths, &ShellKind::Bash, None, None).unwrap();
        assert!(plan.wsl, "fake System32 launcher must be detected as WSL");
        assert_eq!(plan.action, SetupAction::WslManual);
        assert!(matches!(
            apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::syncing()),
            Err(AliasError::ShellNotReady(message)) if message.contains("WSL")
        ));
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        assert!(!root.join("bashrc").exists());
        drop(_env);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_rejects_relative_paths_without_enabling_the_shell() {
        let root = temp_root("apply-relative");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        let executable = fake_executable(&root);
        let options = ShellSetupOptions {
            executable: Some(executable),
            profile: Some(PathBuf::from("relative/.bashrc")),
            sync: false,
        };
        assert!(matches!(
            apply_shell_setup(&paths, &ShellKind::Bash, &options),
            Err(AliasError::Config(message))
                if message.contains("must be absolute") && message.contains("~/")
        ));
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        assert!(!root.join("relative").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_reports_loader_failure_after_persisting_enabled_intent() {
        let root = temp_root("apply-loader-failure");
        let paths = AppPaths { root: root.clone() };
        let profile = root.join("bashrc");
        fs::write(
            &profile,
            format!("{}\n", crate::shells::common::START_MARKER),
        )
        .unwrap();
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(profile.clone());
        config
            .shells
            .executables
            .insert("bash".into(), fake_executable(&root));
        config.save(&paths).unwrap();

        let outcome =
            apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::syncing()).unwrap();
        assert!(outcome.enabled);
        assert!(outcome.loader_error.is_some());
        assert_eq!(outcome.loader_error_code.as_deref(), Some("loader_unsafe"));
        assert!(!outcome.loader_installed);
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_persists_profile_and_executable_overrides_for_later_plans() {
        let root = temp_root("apply-overrides");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        let executable = fake_executable(&root);
        let profile = root.join("custom.rc");
        let options = ShellSetupOptions {
            executable: Some(executable.clone()),
            profile: Some(profile.clone()),
            sync: false,
        };
        // Bash has a default config-root RC, so this apply can proceed without
        // touching a real user profile.
        apply_shell_setup(&paths, &ShellKind::Bash, &options).unwrap();
        let config = paths.load_config().unwrap();
        assert_eq!(
            config.shells.executables.get("bash").cloned(),
            Some(executable)
        );
        assert_eq!(config.shells.bash_rc_path, Some(profile));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changing_or_clearing_a_profile_override_records_the_previous_path() {
        let root = temp_root("profile-history");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        let executable = fake_executable(&root);
        let first = root.join("first.rc");
        let second = root.join("second.rc");
        let apply = |profile: Option<&std::path::Path>| {
            apply_shell_setup(
                &paths,
                &ShellKind::Bash,
                &ShellSetupOptions {
                    executable: Some(executable.clone()),
                    profile: profile.map(|path| path.to_path_buf()),
                    sync: false,
                },
            )
            .unwrap();
            paths.load_config().unwrap()
        };
        // First install records the path the loader was written to.
        let config = apply(Some(&first));
        assert_eq!(
            config.shells.previous_profiles.get("bash").cloned(),
            Some(vec![first.clone()])
        );
        // Changing the override keeps the old path in history.
        let config = apply(Some(&second));
        let history = config
            .shells
            .previous_profiles
            .get("bash")
            .cloned()
            .unwrap();
        assert!(history.contains(&first), "{history:?}");
        assert!(history.contains(&second), "{history:?}");
        // Clearing the override still keeps both previous paths so uninstall
        // can remove the orphaned marker block in the old profile.
        let config = apply(Some(std::path::Path::new(CLEAR_OVERRIDE)));
        assert_eq!(config.shells.bash_rc_path, None);
        let history = config
            .shells
            .previous_profiles
            .get("bash")
            .cloned()
            .unwrap();
        assert!(history.contains(&first), "{history:?}");
        assert!(history.contains(&second), "{history:?}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn readiness_reports_disabled_missing_and_unsafe_loaders_without_writing() {
        let root = temp_root("readiness");
        let (paths, config) = configured_bash(&root);
        let profile = root.join("bashrc");

        // Disabled: the user intent is missing even though the profile resolves.
        let problems =
            shell_readiness_problems(&config, &paths, &[ShellKind::Bash, ShellKind::Bash]).unwrap();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, ShellKind::Bash);
        assert_eq!(problems[0].code, "shell_disabled");
        assert_eq!(problems[0].loader_target, Some(profile.clone()));
        assert!(!profile.exists());

        // Enabled but no loader block yet.
        let mut enabled = config.clone();
        enabled.shells.enabled = vec!["bash".into()];
        let problems = shell_readiness_problems(&enabled, &paths, &[ShellKind::Bash]).unwrap();
        assert_eq!(problems[0].code, "loader_missing");
        assert_eq!(problems[0].loader_target, Some(profile.clone()));

        // A confirmed setup makes the shell ready.
        apply_shell_setup(&paths, &ShellKind::Bash, &ShellSetupOptions::default()).unwrap();
        let saved = paths.load_config().unwrap();
        assert!(shell_readiness_problems(&saved, &paths, &[ShellKind::Bash])
            .unwrap()
            .is_empty());

        // A malformed marker still blocks a save; the stable loader code wins.
        fs::write(
            &profile,
            format!("{}\n", crate::shells::common::START_MARKER),
        )
        .unwrap();
        let problems = shell_readiness_problems(&saved, &paths, &[ShellKind::Bash]).unwrap();
        assert_eq!(problems[0].code, "loader_unsafe");

        // Unsupported and empty target lists are ignored, like the CLI.
        assert!(shell_readiness_problems(&saved, &paths, &[ShellKind::Fish])
            .unwrap()
            .is_empty());
        assert!(shell_readiness_problems(&saved, &paths, &[])
            .unwrap()
            .is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn readiness_without_loader_check_only_reports_disabled_intent() {
        let root = temp_root("readiness-no-loader");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.enabled = vec!["bash".into()];
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config
            .shells
            .executables
            .insert("bash".into(), fake_executable(&root));
        save_config(&paths, &config);
        // Enabled but no loader: deferred check passes, immediate check fails.
        assert!(
            shell_readiness_problems_with(&config, &paths, &[ShellKind::Bash], false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            shell_readiness_problems(&config, &paths, &[ShellKind::Bash]).unwrap()[0].code,
            "loader_missing"
        );
        // Disabled intent is still reported when the loader check is deferred.
        config.shells.enabled.clear();
        assert_eq!(
            shell_readiness_problems_with(&config, &paths, &[ShellKind::Bash], false).unwrap()[0]
                .code,
            "shell_disabled"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn clear_override_sentinel_removes_executable_and_profile_overrides() {
        let root = temp_root("clear-overrides");
        let paths = AppPaths { root: root.clone() };
        let executable = fake_executable(&root);
        let profile = root.join("custom-rc");
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(profile);
        config.shells.executables.insert("bash".into(), executable);
        save_config(&paths, &config);

        let options = ShellSetupOptions {
            executable: Some(PathBuf::from(CLEAR_OVERRIDE)),
            profile: Some(PathBuf::from(CLEAR_OVERRIDE)),
            sync: false,
        };
        // The sentinel is applied in memory by the same helper that plan and
        // apply use, and it removes the stored overrides without inventing a
        // relative path.
        let effective = effective_config(
            &config,
            &ShellKind::Bash,
            options.executable.as_deref(),
            options.profile.as_deref(),
        )
        .unwrap();
        assert!(!effective.shells.executables.contains_key("bash"));
        assert_eq!(effective.shells.bash_rc_path, None);
        // The on-disk configuration is untouched until an apply/save happens.
        let saved = paths.load_config().unwrap();
        assert!(saved.shells.executables.contains_key("bash"));
        assert!(saved.shells.bash_rc_path.is_some());

        // A plan using the sentinel previews the default home RC without
        // requiring the override removal to be persisted first.
        let preview = plan_shell_setup(
            &saved,
            &paths,
            &ShellKind::Bash,
            None,
            Some(Path::new(CLEAR_OVERRIDE)),
        )
        .unwrap();
        assert_eq!(
            preview.loader_target,
            crate::integration::default_bash_rc_path()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn set_shell_enabled_re_reads_config_and_records_seen_on_disable() {
        let root = temp_root("per-shell-enable");
        let paths = AppPaths { root: root.clone() };
        let executable = fake_executable(&root);
        let mut config = AppConfig::default();
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config
            .shells
            .executables
            .insert("bash".into(), executable.clone());
        config.shells.enabled = vec!["zsh".into()];
        save_config(&paths, &config);

        // Enabling bash preserves the externally enabled zsh.
        let saved = set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        assert_eq!(saved.shells.enabled, vec!["bash", "zsh"]);
        // Disabling bash re-reads the list (keeps zsh) and records the current
        // executable so the startup prompt does not immediately re-offer it.
        let saved = set_shell_enabled(&paths, &ShellKind::Bash, false).unwrap();
        assert_eq!(saved.shells.enabled, vec!["zsh"]);
        assert_eq!(
            saved.shells.seen.get("bash").map(String::as_str),
            Some(executable.to_string_lossy().as_ref())
        );
        let installation = detection::detect_shell(&saved, &ShellKind::Bash);
        assert!(shell_prompt_dismissed(&saved, &installation));

        // A different executable path is a genuinely new install and prompts.
        let replacement = root.join("bash-new");
        fs::write(&replacement, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&replacement);
        let mut changed = saved.clone();
        changed
            .shells
            .executables
            .insert("bash".into(), replacement);
        let installation = detection::detect_shell(&changed, &ShellKind::Bash);
        assert!(!shell_prompt_dismissed(&changed, &installation));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn mark_shells_seen_records_only_detected_shells() {
        let root = temp_root("mark-seen");
        let paths = AppPaths { root: root.clone() };
        let executable = fake_executable(&root);
        let mut config = AppConfig::default();
        config
            .shells
            .executables
            .insert("bash".into(), executable.clone());
        config
            .shells
            .executables
            .insert("zsh".into(), root.join("missing-zsh"));
        save_config(&paths, &config);

        let saved = mark_shells_seen(&paths, &[ShellKind::Bash, ShellKind::Zsh]).unwrap();
        assert_eq!(
            saved.shells.seen.get("bash").map(String::as_str),
            Some(executable.to_string_lossy().as_ref())
        );
        assert!(!saved.shells.seen.contains_key("zsh"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn readiness_uses_canonical_order_for_multiple_disabled_shells() {
        let root = temp_root("readiness-order");
        let paths = AppPaths { root: root.clone() };
        let config = AppConfig::default();
        let problems = shell_readiness_problems(
            &config,
            &paths,
            &[
                ShellKind::PowerShell7,
                ShellKind::Bash,
                ShellKind::PowerShell5,
                ShellKind::Bash,
            ],
        )
        .unwrap();
        assert_eq!(
            problems
                .iter()
                .map(|problem| problem.kind.clone())
                .collect::<Vec<_>>(),
            vec![
                ShellKind::Bash,
                ShellKind::PowerShell5,
                ShellKind::PowerShell7
            ]
        );
        assert!(problems
            .iter()
            .all(|problem| problem.code == "shell_disabled"));
        let _ = fs::remove_dir_all(root);
    }

    fn configure_shell(
        root: &Path,
        kind: &ShellKind,
        profile: &Path,
        executable: Option<PathBuf>,
    ) -> (AppPaths, AppConfig) {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let mut config = AppConfig::default();
        match kind {
            ShellKind::Bash => config.shells.bash_rc_path = Some(profile.to_path_buf()),
            ShellKind::Zsh => config.shells.zsh_rc_path = Some(profile.to_path_buf()),
            ShellKind::PowerShell5 => {
                config.shells.powershell5_profile_path = Some(profile.to_path_buf())
            }
            ShellKind::PowerShell7 => {
                config.shells.powershell7_profile_path = Some(profile.to_path_buf())
            }
            _ => unreachable!(),
        }
        if let Some(executable) = executable {
            config
                .shells
                .executables
                .insert(kind.as_str().to_string(), executable);
        }
        config.save(&paths).unwrap();
        (paths, config)
    }

    #[test]
    fn loader_action_and_block_change_spellings_are_stable_and_strict() {
        assert_eq!(LoaderAction::InstallRepair.as_str(), "install_repair");
        assert_eq!(LoaderAction::Uninstall.as_str(), "uninstall");
        assert_eq!(
            LoaderAction::parse("install_repair"),
            Some(LoaderAction::InstallRepair)
        );
        assert_eq!(
            LoaderAction::parse(" uninstall "),
            Some(LoaderAction::Uninstall)
        );
        for invalid in ["", "install", "remove", "INSTALL_REPAIR", "delete"] {
            assert_eq!(LoaderAction::parse(invalid), None, "{invalid:?}");
        }
        assert_eq!(LoaderBlockChange::None.as_str(), "none");
        assert_eq!(LoaderBlockChange::Write.as_str(), "write");
        assert_eq!(LoaderBlockChange::Replace.as_str(), "replace");
        assert_eq!(LoaderBlockChange::Remove.as_str(), "remove");
        assert_eq!(LoaderBlockState::Missing.as_str(), "missing");
        assert_eq!(LoaderBlockState::Valid.as_str(), "valid");
        assert_eq!(LoaderBlockState::Stale.as_str(), "stale");
        assert_eq!(
            LoaderBlockState::OtherConfigRoot.as_str(),
            "other_config_root"
        );
        assert_eq!(LoaderBlockState::Unavailable.as_str(), "unavailable");
        assert_eq!(
            LoaderBlockState::Unreadable {
                code: "loader_unreadable".into(),
                detail: String::new(),
            }
            .as_str(),
            "unreadable"
        );
        assert_eq!(
            LoaderBlockState::Unsafe {
                detail: String::new(),
            }
            .as_str(),
            "unsafe"
        );
        assert_eq!(
            LoaderBlockState::Error {
                code: "loader_config".into(),
                detail: String::new(),
            }
            .as_str(),
            "error"
        );
    }

    #[test]
    fn install_repair_plan_is_read_only_and_apply_is_idempotent_with_backup() {
        let root = temp_root("loader-install-repair");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, mut config) =
            configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        config.backups.rc_keep = 4;
        config.save(&paths).unwrap();
        let config_before = fs::read(paths.config_file()).unwrap();
        let backup_dir = root.join("backups").join("rc");

        // Missing profile: plan writes nothing and predicts a write with no backup.
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.kind, ShellKind::Bash);
        assert_eq!(plan.action, LoaderAction::InstallRepair);
        assert_eq!(plan.target.as_deref(), Some(profile.as_path()));
        assert_eq!(plan.current, LoaderBlockState::Missing);
        assert_eq!(plan.block_change, LoaderBlockChange::Write);
        assert_eq!(plan.enabled_change, Some(true));
        assert!(!plan.enabled);
        assert!(plan.detected);
        assert!(!plan.wsl);
        assert!(!plan.is_shared());
        assert!(plan.can_apply());
        assert!(plan.blocked.is_none());
        assert!(plan.current_block.is_none());
        let block = plan.block.as_deref().unwrap();
        assert!(block.contains(crate::shells::common::START_MARKER));
        assert!(block.contains(crate::shells::common::END_MARKER));
        assert!(block.contains(&paths.generated_path("bash").to_string_lossy().into_owned()));
        assert_eq!(plan.backup.directory.as_deref(), Some(backup_dir.as_path()));
        assert_eq!(plan.backup.keep, 4);
        assert!(!plan.backup.will_create);
        assert_eq!(fs::read(paths.config_file()).unwrap(), config_before);
        assert!(!profile.exists(), "plan must not create the profile");
        assert!(
            fs::read_dir(&backup_dir)
                .map(|entries| entries.count())
                .unwrap_or(0)
                == 0,
            "plan must not create backups"
        );

        // Existing profile with user content: plan predicts a backup and apply
        // preserves user content, writes the block, enables, and backs up.
        fs::write(&profile, "user content\n").unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Missing);
        assert_eq!(plan.block_change, LoaderBlockChange::Write);
        assert!(plan.backup.will_create);
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert_eq!(outcome.kind, ShellKind::Bash);
        assert_eq!(outcome.action, LoaderAction::InstallRepair);
        assert_eq!(outcome.target, profile);
        assert!(outcome.loader_changed);
        assert!(outcome.loader_installed);
        assert!(outcome.enabled);
        assert!(outcome.enabled_changed);
        assert!(outcome.backup_created);
        assert_eq!(outcome.backup_dir.as_deref(), Some(backup_dir.as_path()));
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.starts_with("user content\n"));
        assert_eq!(
            content.matches(crate::shells::common::START_MARKER).count(),
            1
        );
        let backups: Vec<_> = fs::read_dir(&backup_dir).unwrap().collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            fs::read_to_string(backups[0].as_ref().unwrap().path()).unwrap(),
            "user content\n"
        );
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));

        // Valid block: no profile change, no backup, and re-apply is idempotent.
        let config = paths.load_config().unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Valid);
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert_eq!(plan.enabled_change, None);
        assert!(plan.enabled);
        assert!(!plan.backup.will_create);
        assert!(plan
            .current_block
            .as_deref()
            .is_some_and(|block| block.contains(crate::shells::common::START_MARKER)));
        let before_second = fs::read(&profile).unwrap();
        let second =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(!second.loader_changed);
        assert!(second.loader_installed);
        assert!(second.enabled);
        assert!(!second.enabled_changed);
        assert!(!second.backup_created);
        assert!(second.backup_dir.is_none());
        assert_eq!(fs::read(&profile).unwrap(), before_second);
        assert_eq!(fs::read_dir(&backup_dir).unwrap().count(), 1);

        // Disabled shell with a valid block: repair only enables intent and
        // does not rewrite the profile or create a backup.
        set_shell_enabled(&paths, &ShellKind::Bash, false).unwrap();
        let config = paths.load_config().unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Valid);
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert_eq!(plan.enabled_change, Some(true));
        assert!(!plan.backup.will_create);
        let third =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(!third.loader_changed);
        assert!(third.loader_installed);
        assert!(third.enabled);
        assert!(third.enabled_changed);
        assert!(!third.backup_created);
        assert_eq!(fs::read(&profile).unwrap(), before_second);
        assert_eq!(fs::read_dir(&backup_dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn install_repair_creates_a_missing_profile_and_parent_directory_without_backup() {
        let root = temp_root("loader-install-new");
        let profile = root.join("nested").join("deeper").join("bashrc");
        let executable = fake_executable(&root);
        let (paths, config) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.block_change, LoaderBlockChange::Write);
        assert!(!plan.backup.will_create);
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.loader_changed);
        assert!(outcome.loader_installed);
        assert!(!outcome.backup_created);
        assert!(outcome.backup_dir.is_none());
        assert!(profile.is_file());
        assert!(fs::read_to_string(&profile)
            .unwrap()
            .contains(crate::shells::common::START_MARKER));
        assert!(!root.join("nested").join("deeper").join("backups").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_removes_only_the_block_disables_and_is_idempotent() {
        let root = temp_root("loader-uninstall");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, _) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        fs::write(&profile, "before\nuser content\n").unwrap();
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        let installed_content = fs::read_to_string(&profile).unwrap();
        let backup_dir = root.join("backups").join("rc");
        let backups_before = fs::read_dir(&backup_dir).unwrap().count();

        let config = paths.load_config().unwrap();
        let config_bytes = fs::read(paths.config_file()).unwrap();
        let plan =
            plan_loader_action(&config, &paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert_eq!(plan.current, LoaderBlockState::Valid);
        assert_eq!(plan.block_change, LoaderBlockChange::Remove);
        assert_eq!(plan.enabled_change, Some(false));
        assert!(plan.enabled);
        assert!(plan.block.is_none());
        assert!(plan
            .current_block
            .as_deref()
            .is_some_and(|block| block.contains(crate::shells::common::START_MARKER)));
        assert!(plan.backup.will_create);
        assert_eq!(plan.backup.directory.as_deref(), Some(backup_dir.as_path()));
        // Plan is strictly read-only.
        assert_eq!(fs::read_to_string(&profile).unwrap(), installed_content);
        assert_eq!(fs::read(paths.config_file()).unwrap(), config_bytes);

        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert_eq!(outcome.action, LoaderAction::Uninstall);
        assert!(outcome.loader_changed);
        assert!(!outcome.loader_installed);
        assert!(!outcome.enabled);
        assert!(outcome.enabled_changed);
        assert!(outcome.backup_created);
        assert_eq!(outcome.backup_dir.as_deref(), Some(backup_dir.as_path()));
        assert_eq!(
            fs::read_to_string(&profile).unwrap(),
            "before\nuser content\n"
        );
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert_eq!(
            fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );

        // Re-uninstall is a no-op: no profile write, no backup, no intent change.
        let profile_after = fs::read(&profile).unwrap();
        let second =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert!(!second.loader_changed);
        assert!(!second.loader_installed);
        assert!(!second.enabled);
        assert!(!second.enabled_changed);
        assert!(!second.backup_created);
        assert!(second.backup_dir.is_none());
        assert_eq!(fs::read(&profile).unwrap(), profile_after);
        assert_eq!(
            fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );

        // Missing block but enabled intent: remove is a no-op, disable still
        // happens and the profile is not rewritten or backed up.
        set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        fs::write(&profile, "only user content\n").unwrap();
        let config = paths.load_config().unwrap();
        let plan =
            plan_loader_action(&config, &paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert_eq!(plan.current, LoaderBlockState::Missing);
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert_eq!(plan.enabled_change, Some(false));
        assert!(!plan.backup.will_create);
        let third = apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert!(!third.loader_changed);
        assert!(!third.loader_installed);
        assert!(!third.enabled);
        assert!(third.enabled_changed);
        assert!(!third.backup_created);
        assert_eq!(fs::read_to_string(&profile).unwrap(), "only user content\n");
        assert_eq!(
            fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );

        // Missing profile: uninstall still disables without creating a profile.
        let missing_profile = root.join("missing-rc");
        set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        let mut config = paths.load_config().unwrap();
        config.shells.bash_rc_path = Some(missing_profile.clone());
        config.save(&paths).unwrap();
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        assert!(!outcome.loader_changed);
        assert!(!outcome.enabled);
        assert!(outcome.enabled_changed);
        assert!(!outcome.backup_created);
        assert!(!missing_profile.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn stale_relocated_and_other_root_loaders_are_replaced_with_backup() {
        let root = temp_root("loader-stale-other-root");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, config) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        let backup_dir = root.join("backups").join("rc");

        // Relocated expected block: valid markers but user content follows it.
        let expected = preview_loader(&config, &paths, &ShellKind::Bash, None, None)
            .unwrap()
            .unwrap();
        fs::write(&profile, format!("before\n{}after\n", expected.block)).unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Stale);
        assert_eq!(plan.block_change, LoaderBlockChange::Replace);
        assert!(plan.backup.will_create);
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.loader_changed);
        assert!(outcome.backup_created);
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.starts_with("before\nafter\n"));
        assert!(content
            .trim_end()
            .ends_with(crate::shells::common::END_MARKER));
        assert_eq!(
            content.matches(crate::shells::common::START_MARKER).count(),
            1
        );

        // Hand-edited block (still paired) is stale, not "other config root".
        let edited = expected
            .block
            .replace("__aliasmgr_generated_file", "hand_edited");
        fs::write(&profile, &edited).unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Stale);
        assert_eq!(plan.block_change, LoaderBlockChange::Replace);
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.loader_changed);
        assert!(fs::read_to_string(&profile)
            .unwrap()
            .contains(&paths.generated_path("bash").to_string_lossy().into_owned()));

        // A loader written by another config root is reported distinctly and
        // replaced by this root; one managed block remains and a backup kept.
        let other_root = temp_root("loader-other-root-source");
        let other_paths = AppPaths {
            root: other_root.clone(),
        };
        let mut other_config = AppConfig::default();
        other_config.shells.bash_rc_path = Some(profile.clone());
        other_config.shells.executables.insert(
            "bash".into(),
            root.join(if cfg!(windows) { "bash.exe" } else { "bash" }),
        );
        other_config.save(&other_paths).unwrap();
        integration::install_loader(&other_paths, "bash").unwrap();
        let other_content = fs::read_to_string(&profile).unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::OtherConfigRoot);
        assert_eq!(plan.block_change, LoaderBlockChange::Replace);
        assert!(plan
            .current_block
            .as_deref()
            .is_some_and(|block| block.contains(
                &other_paths
                    .generated_path("bash")
                    .to_string_lossy()
                    .into_owned()
            )));
        assert!(plan.backup.will_create);
        let backups_before = fs::read_dir(&backup_dir).unwrap().count();
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.loader_changed);
        assert!(outcome.backup_created);
        let repaired = fs::read_to_string(&profile).unwrap();
        assert!(repaired.contains(&paths.generated_path("bash").to_string_lossy().into_owned()));
        assert!(!repaired.contains(
            &other_paths
                .generated_path("bash")
                .to_string_lossy()
                .into_owned()
        ));
        assert_eq!(
            repaired
                .matches(crate::shells::common::START_MARKER)
                .count(),
            1
        );
        assert_eq!(
            fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );
        assert_ne!(other_content, repaired);
        let _ = fs::remove_dir_all(other_root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shared_profile_is_a_caveat_not_a_block_and_one_block_wins() {
        let root = temp_root("loader-shared");
        let shared_profile = root.join("shared.rc");
        let bash_exe = fake_executable(&root);
        let zsh_exe = root.join(if cfg!(windows) { "zsh.exe" } else { "zsh" });
        fs::write(&zsh_exe, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&zsh_exe);
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(shared_profile.clone());
        config.shells.zsh_rc_path = Some(shared_profile.clone());
        config.shells.executables.insert("bash".into(), bash_exe);
        config.shells.executables.insert("zsh".into(), zsh_exe);
        config.save(&paths).unwrap();
        let plans_dir = root.join("backups").join("rc");

        // Shared path with no block yet: both plans are allowed and report the caveat.
        let bash_plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(bash_plan.shared_with, vec![ShellKind::Zsh]);
        assert!(bash_plan.is_shared());
        assert!(bash_plan.can_apply());
        assert_eq!(bash_plan.block_change, LoaderBlockChange::Write);
        let zsh_plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Zsh,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(zsh_plan.shared_with, vec![ShellKind::Bash]);
        assert!(zsh_plan.can_apply());
        assert_eq!(zsh_plan.block_change, LoaderBlockChange::Write);
        assert!(!shared_profile.exists());

        // Installing Bash writes its block; Zsh now sees another root's file
        // (same root, different shell generated path) as stale/replace.
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        let config = paths.load_config().unwrap();
        let zsh_plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Zsh,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(zsh_plan.shared_with, vec![ShellKind::Bash]);
        assert!(matches!(
            zsh_plan.current,
            LoaderBlockState::Stale | LoaderBlockState::OtherConfigRoot
        ));
        assert_eq!(zsh_plan.block_change, LoaderBlockChange::Replace);
        assert!(zsh_plan.can_apply());
        apply_loader_action(&paths, &ShellKind::Zsh, LoaderAction::InstallRepair).unwrap();
        let content = fs::read_to_string(&shared_profile).unwrap();
        assert!(content.contains(&paths.generated_path("zsh").to_string_lossy().into_owned()));
        assert!(!content.contains(&paths.generated_path("bash").to_string_lossy().into_owned()));
        assert_eq!(
            content.matches(crate::shells::common::START_MARKER).count(),
            1
        );

        // Uninstall on the shared profile is allowed with the caveat, removes
        // the block and disables only the selected shell.
        let config = paths.load_config().unwrap();
        assert_eq!(
            enabled_shells(&config),
            vec![ShellKind::Bash, ShellKind::Zsh]
        );
        let plan =
            plan_loader_action(&config, &paths, &ShellKind::Zsh, LoaderAction::Uninstall).unwrap();
        assert_eq!(plan.shared_with, vec![ShellKind::Bash]);
        assert!(plan.can_apply());
        assert_eq!(plan.block_change, LoaderBlockChange::Remove);
        let backups_before = fs::read_dir(&plans_dir).unwrap().count();
        let outcome =
            apply_loader_action(&paths, &ShellKind::Zsh, LoaderAction::Uninstall).unwrap();
        assert!(outcome.loader_changed);
        assert!(outcome.backup_created);
        assert_eq!(fs::read_to_string(&shared_profile).unwrap(), "");
        let config = paths.load_config().unwrap();
        assert_eq!(enabled_shells(&config), vec![ShellKind::Bash]);
        assert_eq!(
            fs::read_dir(&plans_dir).unwrap().count(),
            backups_before + 1
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unsafe_markers_block_plans_and_leave_intent_and_profile_unchanged() {
        let root = temp_root("loader-unsafe");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, _) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        let malformed = format!("user\n{}\n", crate::shells::common::START_MARKER);
        fs::write(&profile, &malformed).unwrap();

        // Disabled shell: install plan is blocked; apply fails without enabling.
        let config = paths.load_config().unwrap();
        for action in [LoaderAction::InstallRepair, LoaderAction::Uninstall] {
            let plan = plan_loader_action(&config, &paths, &ShellKind::Bash, action).unwrap();
            assert!(matches!(plan.current, LoaderBlockState::Unsafe { .. }));
            assert_eq!(plan.blocked.as_ref().unwrap().code, "loader_unsafe");
            assert_eq!(plan.block_change, LoaderBlockChange::None);
            assert_eq!(plan.enabled_change, None);
            assert!(!plan.can_apply());
            assert!(!plan.backup.will_create);
        }
        assert!(matches!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair),
            Err(AliasError::UnsafePath)
        ));
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert_eq!(fs::read_to_string(&profile).unwrap(), malformed);

        // Enabled shell: uninstall failure must not disable the shell.
        set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        assert!(matches!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall),
            Err(AliasError::UnsafePath)
        ));
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert_eq!(fs::read_to_string(&profile).unwrap(), malformed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_and_directory_profiles_block_without_rewriting() {
        let root = temp_root("loader-unreadable");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, _) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        let invalid_utf8 = [0xFFu8, 0xFE, 0x00, 0x41];
        fs::write(&profile, invalid_utf8).unwrap();

        let config = paths.load_config().unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(matches!(
            plan.current,
            LoaderBlockState::Unreadable { ref code, .. } if code == "loader_unreadable"
        ));
        assert_eq!(plan.blocked.as_ref().unwrap().code, "loader_unreadable");
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert!(!plan.can_apply());
        assert!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).is_err()
        );
        assert!(apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).is_err());
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert_eq!(fs::read(&profile).unwrap(), invalid_utf8);

        // A directory at the profile path is an unreadable profile, never "not installed".
        let directory = root.join("profile-dir");
        fs::create_dir_all(&directory).unwrap();
        let mut config = paths.load_config().unwrap();
        config.shells.bash_rc_path = Some(directory.clone());
        config.save(&paths).unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(matches!(plan.current, LoaderBlockState::Unreadable { .. }));
        let code = plan.blocked.as_ref().unwrap().code.clone();
        assert!(
            code.starts_with("loader_") && code != "loader_unsafe",
            "{code}"
        );
        assert!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).is_err()
        );
        assert!(directory.is_dir());
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_profile_overrides_and_unsupported_shells_block_without_enabling() {
        let root = temp_root("loader-config-error");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(PathBuf::from("relative/.bashrc"));
        config.save(&paths).unwrap();
        let config_bytes = fs::read(paths.config_file()).unwrap();

        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(matches!(
            plan.current,
            LoaderBlockState::Error { ref code, .. } if code == "loader_config"
        ));
        assert_eq!(plan.blocked.as_ref().unwrap().code, "loader_config");
        assert!(plan.target.is_none());
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert_eq!(plan.enabled_change, None);
        assert!(!plan.can_apply());
        assert!(!plan.backup.will_create);
        assert!(matches!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair),
            Err(AliasError::Config(message)) if message.contains("must be absolute")
        ));
        assert!(!root.join("relative").exists());
        let saved = paths.load_config().unwrap();
        assert!(saved.shells.enabled.is_empty());
        assert_eq!(fs::read(paths.config_file()).unwrap(), config_bytes);

        // Unsupported shells are rejected for both planning and applying.
        for action in [LoaderAction::InstallRepair, LoaderAction::Uninstall] {
            assert!(matches!(
                plan_loader_action(&config, &paths, &ShellKind::Fish, action),
                Err(AliasError::Config(message)) if message.contains("unsupported")
            ));
            assert!(matches!(
                apply_loader_action(&paths, &ShellKind::Fish, action),
                Err(AliasError::Config(message)) if message.contains("unsupported")
            ));
        }
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(not(windows))]
    #[test]
    fn unavailable_platform_profile_blocks_plan_and_apply() {
        let root = temp_root("loader-unavailable");
        let paths = AppPaths { root: root.clone() };
        let config = AppConfig::default();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::PowerShell5,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.current, LoaderBlockState::Unavailable);
        assert_eq!(plan.blocked.as_ref().unwrap().code, "loader_unavailable");
        assert!(plan.target.is_none());
        assert_eq!(plan.block_change, LoaderBlockChange::None);
        assert!(!plan.can_apply());
        assert!(matches!(
            apply_loader_action(&paths, &ShellKind::PowerShell5, LoaderAction::InstallRepair),
            Err(AliasError::ShellNotInstalled)
        ));
        assert!(!paths.config_file().exists());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn wsl_bash_refuses_both_actions_and_native_override_is_allowed() {
        let _env_lock = crate::ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = temp_root("loader-wsl");
        let profile = root.join("bashrc");
        // Fake SystemRoot/System32/bash.exe so the test is always exercised.
        let system_root = root.join("SystemRoot");
        fs::create_dir_all(system_root.join("System32")).unwrap();
        let launcher = system_root.join("System32").join("bash.exe");
        fs::write(&launcher, b"fake wsl launcher\n").unwrap();
        let _env = EnvGuard::set("SystemRoot", &system_root);
        let (paths, config) = configure_shell(&root, &ShellKind::Bash, &profile, Some(launcher));
        for action in [LoaderAction::InstallRepair, LoaderAction::Uninstall] {
            let plan = plan_loader_action(&config, &paths, &ShellKind::Bash, action).unwrap();
            assert!(plan.wsl);
            assert_eq!(plan.blocked.as_ref().unwrap().code, "wsl_manual");
            assert_eq!(plan.block_change, LoaderBlockChange::None);
            assert_eq!(plan.enabled_change, None);
            assert!(!plan.can_apply());
            assert!(!plan.backup.will_create);
            assert!(matches!(
                apply_loader_action(&paths, &ShellKind::Bash, action),
                Err(AliasError::ShellNotReady(message)) if message.contains("WSL")
            ));
        }
        assert!(!profile.exists());
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());

        // Enabled WSL row: uninstall refusal must leave intent enabled.
        set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        assert!(matches!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall),
            Err(AliasError::ShellNotReady(message)) if message.contains("WSL")
        ));
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(!profile.exists());

        // Supplying a native executable makes the row integrable.
        let native = fake_executable(&root);
        let mut native_config = paths.load_config().unwrap();
        native_config
            .shells
            .executables
            .insert("bash".into(), native.clone());
        native_config.save(&paths).unwrap();
        let plan = plan_loader_action(
            &native_config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(!plan.wsl);
        assert!(plan.can_apply());
        assert_eq!(plan.block_change, LoaderBlockChange::Write);
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.loader_installed);
        assert!(profile.exists());
        drop(_env);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn plan_with_detected_row_uses_that_rows_wsl_and_detection_flags() {
        let root = temp_root("loader-row");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, config) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        let row = ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        };
        let plan = plan_loader_action_with_installation(
            &config,
            &paths,
            &row,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(plan.detected);
        assert!(plan.wsl);
        assert_eq!(plan.blocked.as_ref().unwrap().code, "wsl_manual");
        assert!(!profile.exists());
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loader_actions_keep_database_generated_targets_and_other_shells_untouched() {
        let root = temp_root("loader-data-boundary");
        let bash_profile = root.join("bashrc");
        let zsh_profile = root.join("zshrc");
        let bash_exe = fake_executable(&root);
        let zsh_exe = root.join(if cfg!(windows) { "zsh.exe" } else { "zsh" });
        fs::write(&zsh_exe, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&zsh_exe);
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.backups.rc_keep = 2;
        config.shells.bash_rc_path = Some(bash_profile.clone());
        config.shells.zsh_rc_path = Some(zsh_profile.clone());
        config
            .shells
            .executables
            .insert("bash".into(), bash_exe.clone());
        config.shells.executables.insert("zsh".into(), zsh_exe);
        config.shells.enabled = vec!["zsh".into()];
        config.save(&paths).unwrap();

        let database = Database::open(root.join("aliases.db")).unwrap();
        database
            .insert_alias(&crate::model::AliasRecord {
                name: "gs".into(),
                executable: bash_exe.to_string_lossy().into_owned(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        let aliases_before = database.list_aliases().unwrap();
        drop(database);
        let generated = paths.generated_path("bash");
        fs::create_dir_all(generated.parent().unwrap()).unwrap();
        fs::write(&generated, "sentinel generated content\n").unwrap();
        fs::write(&bash_profile, "bash user content\n").unwrap();
        fs::write(&zsh_profile, "zsh user content\n").unwrap();
        let target_before = fs::read(&bash_exe).unwrap();
        fs::write(&bash_profile, "bash user content\n").unwrap();

        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.enabled);
        assert!(outcome.enabled_changed);
        // Other shell's intent, profile and overrides are preserved.
        let saved = paths.load_config().unwrap();
        assert!(saved.shells.enabled.contains(&"bash".to_string()));
        assert!(saved.shells.enabled.contains(&"zsh".to_string()));
        assert_eq!(saved.shells.zsh_rc_path, Some(zsh_profile.clone()));
        assert_eq!(
            fs::read_to_string(&zsh_profile).unwrap(),
            "zsh user content\n"
        );
        // Database, generated file and target executable are untouched.
        let database = Database::open_read_only(root.join("aliases.db")).unwrap();
        assert_eq!(database.list_aliases().unwrap(), aliases_before);
        assert_eq!(
            fs::read_to_string(&generated).unwrap(),
            "sentinel generated content\n"
        );
        assert_eq!(fs::read(&bash_exe).unwrap(), target_before);

        // Repeated rewrites rotate profile backups to backups.rc_keep.
        let backup_dir = root.join("backups").join("rc");
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        let count = fs::read_dir(&backup_dir).unwrap().count();
        assert!((1..=2).contains(&count), "retained {count} backups");
        // zsh remains enabled after bash uninstall/install cycles.
        let saved = paths.load_config().unwrap();
        assert!(saved.shells.enabled.contains(&"zsh".to_string()));
        assert!(saved.shells.enabled.contains(&"bash".to_string()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loader_action_install_failure_keeps_enabled_intent_unchanged() {
        let root = temp_root("loader-install-order");
        let profile = root.join("profile-dir");
        fs::create_dir_all(&profile).unwrap();
        let executable = fake_executable(&root);
        let (paths, _) = configure_shell(&root, &ShellKind::Bash, &profile, Some(executable));
        // Disabled shell: a failed install must not enable it.
        assert!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).is_err()
        );
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        // Enabled shell: a failed install keeps the prior enabled intent.
        set_shell_enabled(&paths, &ShellKind::Bash, true).unwrap();
        assert!(
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).is_err()
        );
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(profile.is_dir());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shared_profile_detection_resolves_path_spellings_symlinks_and_case() {
        let root = temp_root("loader-shared-paths");
        let paths = AppPaths { root: root.clone() };
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        let shared_file = real_dir.join("shared.rc");
        fs::write(&shared_file, "user content\n").unwrap();
        let bash_exe = fake_executable(&root);
        let zsh_exe = root.join(if cfg!(windows) { "zsh.exe" } else { "zsh" });
        fs::write(&zsh_exe, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&zsh_exe);
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(shared_file.clone());
        config.shells.zsh_rc_path = Some(real_dir.join(".").join("shared.rc"));
        config
            .shells
            .executables
            .insert("bash".into(), bash_exe.clone());
        config
            .shells
            .executables
            .insert("zsh".into(), zsh_exe.clone());
        config.save(&paths).unwrap();

        // A `.` component resolves to the same existing file.
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);
        assert!(plan.can_apply());

        // Missing profile with a redundant `.` component falls back to a
        // component-normalized comparison.
        let mut missing_config = config.clone();
        missing_config.shells.bash_rc_path = Some(root.join("missing-dir").join("profile.rc"));
        missing_config.shells.zsh_rc_path =
            Some(root.join("missing-dir").join(".").join("profile.rc"));
        let plan = plan_loader_action(
            &missing_config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);

        #[cfg(unix)]
        {
            // A missing profile through a symlinked parent resolves to the
            // real directory (canonicalized parent + file name).
            let link = root.join("real-link");
            std::os::unix::fs::symlink(&real_dir, &link).unwrap();
            let mut symlink_config = config.clone();
            symlink_config.shells.bash_rc_path = Some(real_dir.join("missing.rc"));
            symlink_config.shells.zsh_rc_path = Some(link.join("missing.rc"));
            let plan = plan_loader_action(
                &symlink_config,
                &paths,
                &ShellKind::Bash,
                LoaderAction::InstallRepair,
            )
            .unwrap();
            assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);

            // An existing profile reached through a file symlink matches too.
            let file_link = root.join("shared-link.rc");
            std::os::unix::fs::symlink(&shared_file, &file_link).unwrap();
            let mut file_config = config.clone();
            file_config.shells.bash_rc_path = Some(shared_file.clone());
            file_config.shells.zsh_rc_path = Some(file_link);
            let plan = plan_loader_action(
                &file_config,
                &paths,
                &ShellKind::Bash,
                LoaderAction::InstallRepair,
            )
            .unwrap();
            assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);
        }

        #[cfg(windows)]
        {
            // Windows path comparison is ASCII case-insensitive for existing
            // and not-yet-created profiles.
            let mut case_config = config.clone();
            case_config.shells.bash_rc_path = Some(real_dir.join("shared.rc"));
            case_config.shells.zsh_rc_path = Some(root.join("REAL").join("SHARED.RC"));
            let plan = plan_loader_action(
                &case_config,
                &paths,
                &ShellKind::Bash,
                LoaderAction::InstallRepair,
            )
            .unwrap();
            assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);

            case_config.shells.bash_rc_path = Some(root.join("NoSuchDir").join("Profile.RC"));
            case_config.shells.zsh_rc_path = Some(root.join("nosuchdir").join("profile.rc"));
            let plan = plan_loader_action(
                &case_config,
                &paths,
                &ShellKind::Bash,
                LoaderAction::InstallRepair,
            )
            .unwrap();
            assert_eq!(plan.shared_with, vec![ShellKind::Zsh]);
        }

        #[cfg(target_os = "linux")]
        {
            // Linux paths are case-sensitive: distinct files differ only by
            // case and must not be reported as shared.
            let upper = root.join("CaseDir");
            let lower = root.join("casedir");
            fs::create_dir_all(&upper).unwrap();
            fs::create_dir_all(&lower).unwrap();
            let mut case_config = config.clone();
            case_config.shells.bash_rc_path = Some(upper.join("profile.rc"));
            case_config.shells.zsh_rc_path = Some(lower.join("profile.rc"));
            let plan = plan_loader_action(
                &case_config,
                &paths,
                &ShellKind::Bash,
                LoaderAction::InstallRepair,
            )
            .unwrap();
            assert!(plan.shared_with.is_empty());
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn backup_preview_uses_effective_keep_and_uninstall_records_seen() {
        let root = temp_root("loader-rc-keep-zero");
        let profile = root.join("bashrc");
        let executable = fake_executable(&root);
        let (paths, mut config) =
            configure_shell(&root, &ShellKind::Bash, &profile, Some(executable.clone()));
        config.backups.rc_keep = 0;
        config.shells.enabled = vec!["bash".into()];
        config.save(&paths).unwrap();
        fs::write(&profile, "user content\n").unwrap();

        let config = paths.load_config().unwrap();
        let plan = plan_loader_action(
            &config,
            &paths,
            &ShellKind::Bash,
            LoaderAction::InstallRepair,
        )
        .unwrap();
        assert!(plan.backup.will_create);
        assert_eq!(
            plan.backup.keep, 1,
            "a fresh backup is always protected even when rc_keep is 0"
        );
        let outcome =
            apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert!(outcome.backup_created);
        let backup_dir = root.join("backups").join("rc");
        assert_eq!(fs::read_dir(&backup_dir).unwrap().count(), 1);

        // Further rewrites still retain exactly one protected backup.
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::InstallRepair).unwrap();
        assert_eq!(fs::read_dir(&backup_dir).unwrap().count(), 1);

        // Uninstall disabling a detected shell records shells.seen, matching
        // CLI shell disable/uninstall.
        apply_loader_action(&paths, &ShellKind::Bash, LoaderAction::Uninstall).unwrap();
        let saved = paths.load_config().unwrap();
        assert!(!saved.shells.enabled.contains(&"bash".to_string()));
        assert_eq!(
            saved.shells.seen.get("bash").map(String::as_str),
            Some(executable.to_string_lossy().as_ref())
        );
        let _ = fs::remove_dir_all(root);
    }
}
