//! Shared retain/purge uninstall planning and application.
//!
//! The CLI, GUI and TUI all build a read-only [`UninstallPlan`] first and call
//! [`apply_uninstall`] (or [`apply_uninstall_for`]) only after explicit user
//! confirmation. Path resolution, marker validation, profile backups and the
//! purge whitelist live here so no front end can drift from the safety rules:
//!
//! - Retain (default) removes only marked loader blocks; the database,
//!   generated files, journal, config and backups are kept.
//! - Purge additionally deletes only the managed generated files,
//!   `aliases.db`, its open lock file `aliases.db.open.lock` and
//!   `operation.journal`.
//! - Referenced target executables/files, backups, `config.toml` and unrelated
//!   files are never deleted or modified.
//! - Malformed (unsafe), unreadable or otherwise failing loader profiles are
//!   reported as blockers and abort before any write, so a bad profile cannot
//!   cause a partial destructive action.

use crate::{
    config::{AppConfig, AppPaths},
    error::AliasError,
    integration,
    shells::common::{self, LoaderPosition},
    storage::DATABASE_OPEN_LOCK_FILE,
};
use std::{
    fs,
    io::{Error as IoError, ErrorKind},
    path::{Path, PathBuf},
};

/// Managed files that purge may delete, relative to the config root. This is
/// the complete whitelist: backups, config and target files are not included.
pub const PURGE_FILES: [&str; 7] = [
    "generated/bash.sh",
    "generated/zsh.sh",
    "generated/powershell5.ps1",
    "generated/powershell7.ps1",
    "aliases.db",
    DATABASE_OPEN_LOCK_FILE,
    "operation.journal",
];

const GENERATED_FILES: [&str; 4] = [
    "generated/bash.sh",
    "generated/zsh.sh",
    "generated/powershell5.ps1",
    "generated/powershell7.ps1",
];

const BACKUP_DIRS: [&str; 3] = ["backups/rc", "backups/generated", "backups/db"];

const SHELLS: [&str; 4] = ["bash", "zsh", "powershell5", "powershell7"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallMode {
    Retain,
    Purge,
}

impl UninstallMode {
    pub fn as_str(self) -> &'static str {
        match self {
            UninstallMode::Retain => "retain",
            UninstallMode::Purge => "purge",
        }
    }

    pub fn is_purge(self) -> bool {
        self == UninstallMode::Purge
    }
}

/// Current state of one resolved profile/RC target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UninstallBlockState {
    /// The profile is missing or contains no Alias Manager markers.
    Missing,
    /// A safely paired managed block will be removed from this profile.
    Present,
    /// Like [`Self::Present`], but the profile is shared by more than one shell.
    Shared,
    /// Markers are unpaired, duplicated or out of order; never rewrite.
    Unsafe { detail: String },
    /// The profile exists but cannot be read (encoding, permissions, directory,
    /// ...). `code` is the stable `loader_*` code for the underlying error.
    Unreadable { code: String, detail: String },
}

impl UninstallBlockState {
    pub fn as_str(&self) -> &'static str {
        match self {
            UninstallBlockState::Missing => "missing",
            UninstallBlockState::Present => "present",
            UninstallBlockState::Shared => "shared",
            UninstallBlockState::Unsafe { .. } => "unsafe",
            UninstallBlockState::Unreadable { .. } => "unreadable",
        }
    }

    /// True when a safely paired marker block exists and will be removed.
    pub fn has_block(&self) -> bool {
        matches!(
            self,
            UninstallBlockState::Present | UninstallBlockState::Shared
        )
    }

    pub fn is_blocked(&self) -> bool {
        matches!(
            self,
            UninstallBlockState::Unsafe { .. } | UninstallBlockState::Unreadable { .. }
        )
    }
}

/// One resolved loader target and what uninstall will do to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallLoaderTarget {
    /// Every shell that resolves to this target (more than one means shared).
    pub shells: Vec<String>,
    pub target: PathBuf,
    pub state: UninstallBlockState,
    /// True when a paired marker block exists and will be removed.
    pub will_remove_block: bool,
    /// True when removing the block rewrites an existing profile (a backup is
    /// written under `<profile parent>/backups/rc` with the configured keep).
    pub will_backup: bool,
    pub backup_dir: Option<PathBuf>,
    /// True for a path that is not a current configured/default target: a
    /// legacy config-root fallback profile or a previously used profile path
    /// kept in `shells.previous_profiles`. Missing legacy targets are omitted
    /// from the plan so previews never list profiles that do not exist.
    pub legacy_profile: bool,
}

impl UninstallLoaderTarget {
    pub fn is_shared(&self) -> bool {
        self.shells.len() > 1
    }
}

/// Warning, blocker or runtime failure with a stable code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallIssue {
    pub code: String,
    pub shell: Option<String>,
    pub path: Option<PathBuf>,
    pub detail: String,
}

fn issue(
    code: &str,
    shell: Option<String>,
    path: Option<PathBuf>,
    detail: impl Into<String>,
) -> UninstallIssue {
    UninstallIssue {
        code: code.to_string(),
        shell,
        path,
        detail: detail.into(),
    }
}

/// Read-only impact preview for a retain or purge uninstall. Building a plan
/// never creates, rewrites or deletes files, directories, backups or database
/// rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallPlan {
    pub mode: UninstallMode,
    pub root: PathBuf,
    pub loaders: Vec<UninstallLoaderTarget>,
    /// Managed `generated/*` files that currently exist.
    pub generated_files: Vec<PathBuf>,
    pub database: PathBuf,
    pub database_exists: bool,
    pub journal: PathBuf,
    pub journal_exists: bool,
    /// Existing managed files purge deletes. Empty in retain mode.
    pub purge_deletions: Vec<PathBuf>,
    /// Existing config-root backup directories retained in either mode.
    pub retained_backups: Vec<PathBuf>,
    pub config_file: PathBuf,
    pub config_exists: bool,
    /// Always true: `config.toml` is never deleted by uninstall.
    pub config_retained: bool,
    /// Effective RC backup retention (`backups.rc_keep`, at least 1).
    pub backup_keep: usize,
    /// Always true: referenced target executables/files are never touched.
    pub target_files_never_deleted: bool,
    pub warnings: Vec<UninstallIssue>,
    pub blockers: Vec<UninstallIssue>,
}

impl UninstallPlan {
    pub fn can_apply(&self) -> bool {
        self.blockers.is_empty()
    }

    pub fn has_loader_removals(&self) -> bool {
        self.loaders.iter().any(|loader| loader.will_remove_block)
    }

    /// Existing managed data files kept in retain mode (empty in purge mode).
    pub fn retained_data_files(&self) -> Vec<PathBuf> {
        if self.mode.is_purge() {
            return Vec::new();
        }
        let mut files = self.generated_files.clone();
        if self.database_exists {
            files.push(self.database.clone());
        }
        let lock = self.root.join(DATABASE_OPEN_LOCK_FILE);
        if lock.exists() {
            files.push(lock);
        }
        if self.journal_exists {
            files.push(self.journal.clone());
        }
        files
    }
}

/// Result of a confirmed uninstall. Runtime failures are collected in
/// `errors` so the front ends can show a clear partial result; `is_success()`
/// is false whenever any error was recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallReport {
    pub mode: UninstallMode,
    /// True when at least one marked loader block was removed.
    pub loader_removed: bool,
    /// Profiles that were rewritten to remove the marked block.
    pub removed_loader_blocks: Vec<PathBuf>,
    /// Profile backups created before rewriting (`<parent>/backups/rc/*.bak`).
    pub profile_backups: Vec<PathBuf>,
    /// Managed files deleted by purge.
    pub removed_files: Vec<PathBuf>,
    /// Managed data files kept in retain mode.
    pub retained_files: Vec<PathBuf>,
    /// Config-root backup directories left in place.
    pub retained_backups: Vec<PathBuf>,
    pub config_retained: bool,
    pub target_files_never_deleted: bool,
    pub errors: Vec<UninstallIssue>,
}

impl Default for UninstallReport {
    fn default() -> Self {
        Self {
            mode: UninstallMode::Retain,
            loader_removed: false,
            removed_loader_blocks: Vec::new(),
            profile_backups: Vec::new(),
            removed_files: Vec::new(),
            retained_files: Vec::new(),
            retained_backups: Vec::new(),
            config_retained: true,
            target_files_never_deleted: true,
            errors: Vec::new(),
        }
    }
}

impl UninstallReport {
    pub fn is_success(&self) -> bool {
        self.errors.is_empty()
    }
}

fn existing_backup_dirs(root: &Path) -> Vec<PathBuf> {
    BACKUP_DIRS
        .iter()
        .map(|relative| root.join(relative))
        .filter(|path| path.is_dir())
        .collect()
}

fn existing_managed_data_files(root: &Path) -> Vec<PathBuf> {
    PURGE_FILES
        .iter()
        .map(|relative| root.join(relative))
        .filter(|path| path.exists())
        .collect()
}

fn existing_generated_files(root: &Path) -> Vec<PathBuf> {
    GENERATED_FILES
        .iter()
        .map(|relative| root.join(relative))
        .filter(|path| path.exists())
        .collect()
}

/// Plans an uninstall from an in-memory configuration without writing
/// anything. Uses the shared `integration::loader_candidates` resolution so
/// configured overrides, platform defaults and legacy config-root fallbacks are
/// all visited, matching loader installation.
pub fn plan_uninstall(paths: &AppPaths, config: &AppConfig, mode: UninstallMode) -> UninstallPlan {
    plan_uninstall_with_home(paths, config, mode, None)
}

/// Like [`plan_uninstall`], but resolves platform-default RC/profile candidates
/// under `home` when provided instead of the process environment. Installer
/// helpers pass the original user's profile here so an elevated or system
/// uninstaller never targets the wrong user's shell profiles.
pub fn plan_uninstall_with_home(
    paths: &AppPaths,
    config: &AppConfig,
    mode: UninstallMode,
    home: Option<&Path>,
) -> UninstallPlan {
    let mut loaders: Vec<UninstallLoaderTarget> = Vec::new();
    let mut push_candidate = |shell: &str, path: PathBuf, legacy_profile: bool| {
        if let Some(existing) = loaders
            .iter_mut()
            .find(|entry| integration::same_loader_target(&entry.target, &path))
        {
            if !existing.shells.iter().any(|name| name == shell) {
                existing.shells.push(shell.to_string());
            }
            // A path that is also a current configured/default target is not
            // treated as legacy, so a present block is never hidden.
            if !legacy_profile {
                existing.legacy_profile = false;
            }
            return;
        }
        loaders.push(UninstallLoaderTarget {
            shells: vec![shell.to_string()],
            target: path,
            state: UninstallBlockState::Missing,
            will_remove_block: false,
            will_backup: false,
            backup_dir: None,
            legacy_profile,
        });
    };
    for shell in SHELLS {
        let configured = match shell {
            "bash" => config.shells.bash_rc_path.as_deref(),
            "zsh" => config.shells.zsh_rc_path.as_deref(),
            "powershell5" => config.shells.powershell5_profile_path.as_deref(),
            "powershell7" => config.shells.powershell7_profile_path.as_deref(),
            _ => None,
        };
        for candidate in integration::loader_candidates_with_home(config, paths, shell, home) {
            // The config-root fallback is only a legacy target; a candidate
            // explicitly configured by the user is a current target.
            let is_fallback = match shell {
                "bash" => candidate.path == paths.root.join(".bashrc"),
                "zsh" => candidate.path == paths.root.join(".zshrc"),
                _ => false,
            } && configured != Some(candidate.path.as_path());
            push_candidate(shell, candidate.path, is_fallback);
        }
        // Paths where a loader was installed before an override was cleared or
        // changed stay in `shells.previous_profiles`; visit them so orphaned
        // marker blocks are reported and removed by uninstall.
        if let Some(previous) = config.shells.previous_profiles.get(shell) {
            for path in previous {
                push_candidate(shell, path.clone(), true);
            }
        }
    }

    let mut warnings: Vec<UninstallIssue> = Vec::new();
    let mut blockers: Vec<UninstallIssue> = Vec::new();

    for loader in &mut loaders {
        let shared = loader.is_shared();
        let shell_label = loader.shells.join(", ");
        if shared {
            warnings.push(issue(
                "loader_shared_path",
                Some(shell_label.clone()),
                Some(loader.target.clone()),
                format!(
                    "profile is shared by {}; one managed block is removed for every shell using it",
                    loader.shells.join(", ")
                ),
            ));
        }
        // Read directly instead of probing `Path::exists()` first: `exists()`
        // returns false on permission/other metadata errors, which would
        // misclassify an unreadable profile as missing and let purge run while
        // the loader block remains. Only `NotFound` means "no profile";
        // every other read error is an unreadable blocker (matching
        // `integration::profile_content`).
        let state = match fs::read_to_string(&loader.target) {
            Err(error) if error.kind() == ErrorKind::NotFound => UninstallBlockState::Missing,
            Err(error) => {
                let detail = error.to_string();
                let code = integration::loader_error_code(&AliasError::Io(error)).to_string();
                UninstallBlockState::Unreadable { code, detail }
            }
            Ok(content) => match common::loader_position(&content) {
                Err(_) => UninstallBlockState::Unsafe {
                    detail: "unpaired, duplicated or out-of-order Alias Manager markers"
                        .to_string(),
                },
                Ok(LoaderPosition::Missing) => UninstallBlockState::Missing,
                Ok(_) if shared => UninstallBlockState::Shared,
                Ok(_) => UninstallBlockState::Present,
            },
        };
        match &state {
            UninstallBlockState::Unsafe { detail } => blockers.push(issue(
                "loader_unsafe",
                Some(shell_label.clone()),
                Some(loader.target.clone()),
                detail.clone(),
            )),
            UninstallBlockState::Unreadable { code, detail } => blockers.push(issue(
                code,
                Some(shell_label.clone()),
                Some(loader.target.clone()),
                detail.clone(),
            )),
            _ => {}
        }
        let will_remove_block = state.has_block();
        let will_backup = will_remove_block;
        loader.backup_dir = Some(integration::profile_backup_dir(&loader.target));
        loader.state = state;
        loader.will_remove_block = will_remove_block;
        loader.will_backup = will_backup;
    }
    // Missing legacy fallback/history candidates have nothing to remove and
    // would only repeat identical "no managed block" rows in previews.
    loaders.retain(|loader| {
        !(loader.legacy_profile && matches!(loader.state, UninstallBlockState::Missing))
    });

    let root = paths.root.clone();
    let generated_files = existing_generated_files(&root);
    let database = root.join("aliases.db");
    let journal = root.join("operation.journal");
    let database_exists = database.exists();
    let journal_exists = journal.exists();
    let purge_deletions = if mode.is_purge() {
        existing_managed_data_files(&root)
    } else {
        Vec::new()
    };
    let config_file = paths.config_file();
    let config_exists = config_file.exists();
    // Retained backups include config-root backup directories and the real
    // per-profile RC backup directories (`<profile parent>/backups/rc`, e.g.
    // `$HOME/backups/rc`) that exist next to planned profiles.
    let mut retained_backups = existing_backup_dirs(&root);
    for loader in &loaders {
        if let Some(dir) = &loader.backup_dir {
            if dir.exists() && !retained_backups.iter().any(|existing| existing == dir) {
                retained_backups.push(dir.clone());
            }
        }
    }

    UninstallPlan {
        mode,
        root,
        loaders,
        generated_files,
        database,
        database_exists,
        journal,
        journal_exists,
        purge_deletions,
        retained_backups,
        config_file,
        config_exists,
        config_retained: true,
        backup_keep: integration::effective_rc_backup_keep(config.backups.rc_keep),
        target_files_never_deleted: true,
        warnings,
        blockers,
    }
}

/// Same as [`plan_uninstall`] but loads the persisted configuration
/// permissively: an unreadable or invalid `config.toml` must not prevent
/// cleanup, and is surfaced as a warning while defaults plus configured-root
/// fallbacks are planned.
pub fn plan_uninstall_for(paths: &AppPaths, mode: UninstallMode) -> UninstallPlan {
    plan_uninstall_for_with_home(paths, mode, None)
}

/// Same as [`plan_uninstall_for`] with an explicit home override for
/// platform-default profile resolution (see [`plan_uninstall_with_home`]).
pub fn plan_uninstall_for_with_home(
    paths: &AppPaths,
    mode: UninstallMode,
    home: Option<&Path>,
) -> UninstallPlan {
    match paths.load_config() {
        Ok(config) => plan_uninstall_with_home(paths, &config, mode, home),
        Err(error) => {
            let mut plan = plan_uninstall_with_home(paths, &AppConfig::default(), mode, home);
            plan.warnings.push(issue(
                "config_invalid",
                None,
                Some(paths.config_file()),
                error.to_string(),
            ));
            plan
        }
    }
}

fn blocker_error(blocker: &UninstallIssue) -> AliasError {
    let detail = if blocker.detail.is_empty() {
        blocker.code.clone()
    } else {
        blocker.detail.clone()
    };
    match blocker.code.as_str() {
        "loader_unsafe" => AliasError::UnsafePath,
        "loader_unreadable" => AliasError::Io(IoError::new(ErrorKind::InvalidData, detail)),
        "loader_permission" => AliasError::Io(IoError::new(ErrorKind::PermissionDenied, detail)),
        "loader_missing" => AliasError::Io(IoError::new(ErrorKind::NotFound, detail)),
        _ => AliasError::Io(IoError::other(detail)),
    }
}

/// Confirmed uninstall using an in-memory configuration.
///
/// Loader profiles are validated and cleaned in memory before any profile is
/// written. A blocker (unsafe/unreadable profile) or a preflight read/marker
/// failure returns `Err` before any file is written. After profiles are
/// rewritten, purge deletes only [`PURGE_FILES`]. Runtime failures (profile
/// write or file deletion) are recorded in [`UninstallReport::errors`]; a
/// loader write failure skips the purge so a broken loader is never paired
/// with deleted definitions, and file deletion failures continue with the
/// remaining whitelist entries. Repeating either mode is idempotent.
pub fn apply_uninstall(
    paths: &AppPaths,
    config: &AppConfig,
    mode: UninstallMode,
) -> Result<UninstallReport, AliasError> {
    apply_uninstall_with_home(paths, config, mode, None)
}

/// Confirmed uninstall using an in-memory configuration and an explicit home
/// override for platform-default profile resolution. Semantics are identical
/// to [`apply_uninstall`].
pub fn apply_uninstall_with_home(
    paths: &AppPaths,
    config: &AppConfig,
    mode: UninstallMode,
    home: Option<&Path>,
) -> Result<UninstallReport, AliasError> {
    let plan = plan_uninstall_with_home(paths, config, mode, home);
    if let Some(blocker) = plan.blockers.first() {
        return Err(blocker_error(blocker));
    }
    let mut report = UninstallReport {
        mode,
        retained_backups: plan.retained_backups.clone(),
        config_retained: true,
        target_files_never_deleted: true,
        ..UninstallReport::default()
    };

    // Preflight every existing profile before writing any of them: a profile
    // that became unreadable or malformed after planning aborts cleanly.
    let mut prepared: Vec<(PathBuf, String)> = Vec::new();
    for loader in &plan.loaders {
        let content = match fs::read_to_string(&loader.target) {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        let cleaned = common::remove_loader(&content)?;
        if cleaned != content {
            prepared.push((loader.target.clone(), cleaned));
        }
    }

    let mut loader_error = false;
    for (target, cleaned) in prepared {
        match common::write_profile_content_with_keep_backup(
            &target,
            &cleaned,
            config.backups.rc_keep,
        ) {
            Ok(backup) => {
                report.loader_removed = true;
                report.removed_loader_blocks.push(target);
                if let Some(backup) = backup {
                    report.profile_backups.push(backup);
                }
            }
            Err(error) => {
                report.errors.push(issue(
                    "loader_write_failed",
                    None,
                    Some(target),
                    error.to_string(),
                ));
                loader_error = true;
                break;
            }
        }
    }

    if loader_error {
        // Never purge definitions while a loader could not be removed.
        report.retained_files = existing_managed_data_files(&paths.root);
        report.retained_backups = existing_backup_dirs(&paths.root);
        return Ok(report);
    }

    if mode.is_purge() {
        for relative in PURGE_FILES {
            let path = paths.root.join(relative);
            if !path.exists() {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => report.removed_files.push(path),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => report.errors.push(issue(
                    "purge_remove_failed",
                    None,
                    Some(path),
                    error.to_string(),
                )),
            }
        }
    } else {
        report.retained_files = existing_managed_data_files(&paths.root);
    }
    report.retained_backups = existing_backup_dirs(&paths.root);
    // Shell integration was removed: clear the persisted enabled intent so a
    // subsequent GUI/CLI/TUI launch shows the "not configured" state instead
    // of reporting enabled shells with missing loaders. config.toml itself is
    // kept. A malformed config is left untouched (documented best-effort), but
    // an existing config that cannot be read/written (for example denied by
    // ACLs) is a partial failure: the profile blocks were already cleaned, so
    // report it instead of returning success with stale `shells.enabled`.
    match paths.load_config() {
        Ok(mut updated) => {
            if !updated.shells.enabled.is_empty() {
                updated.shells.enabled.clear();
                if let Err(error) = updated.save(paths) {
                    report.errors.push(issue(
                        "config_update_failed",
                        None,
                        Some(paths.config_file()),
                        error.to_string(),
                    ));
                }
            }
        }
        Err(AliasError::Config(_)) => {}
        Err(error) if paths.config_file().exists() => {
            report.errors.push(issue(
                "config_update_failed",
                None,
                Some(paths.config_file()),
                error.to_string(),
            ));
        }
        Err(_) => {}
    }
    Ok(report)
}

/// Same as [`apply_uninstall`] but loads the persisted configuration
/// permissively so a broken `config.toml` never blocks cleanup.
pub fn apply_uninstall_for(
    paths: &AppPaths,
    mode: UninstallMode,
) -> Result<UninstallReport, AliasError> {
    apply_uninstall_for_with_home(paths, mode, None)
}

/// Same as [`apply_uninstall_for`] with an explicit home override for
/// platform-default profile resolution.
pub fn apply_uninstall_for_with_home(
    paths: &AppPaths,
    mode: UninstallMode,
    home: Option<&Path>,
) -> Result<UninstallReport, AliasError> {
    let config = paths.load_config().unwrap_or_default();
    apply_uninstall_with_home(paths, &config, mode, home)
}

pub fn guard_missing_generated(path: &Path) -> bool {
    !path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shells::common::{install_loader, render_loader, END_MARKER, START_MARKER};

    /// Isolates home resolution so default shell profile candidates can never
    /// touch the developer's real profiles.
    struct HomeGuard {
        root: PathBuf,
        userprofile: Option<std::ffi::OsString>,
        home: Option<std::ffi::OsString>,
    }

    impl HomeGuard {
        fn new(label: &str) -> Self {
            let home = std::env::temp_dir().join(format!(
                "aliasmgr-uninstall-home-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_nanos())
                    .unwrap_or_default()
            ));
            fs::create_dir_all(&home).unwrap();
            let userprofile = std::env::var_os("USERPROFILE");
            let previous_home = std::env::var_os("HOME");
            std::env::set_var("USERPROFILE", &home);
            std::env::set_var("HOME", &home);
            Self {
                root: home,
                userprofile,
                home: previous_home,
            }
        }
    }

    impl Drop for HomeGuard {
        fn drop(&mut self) {
            match self.userprofile.take() {
                Some(value) => std::env::set_var("USERPROFILE", value),
                None => std::env::remove_var("USERPROFILE"),
            }
            match self.home.take() {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-uninstall-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        fs::create_dir_all(root.join("generated")).unwrap();
        root
    }

    fn paths(root: &Path) -> AppPaths {
        AppPaths {
            root: root.to_path_buf(),
        }
    }

    /// Config that redirects every profile override to a file under `root`,
    /// keeping planning away from the isolated home defaults.
    fn isolated_config(root: &Path) -> AppConfig {
        let mut config = AppConfig::default();
        config.backups.rc_keep = 3;
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.shells.powershell5_profile_path = Some(root.join("ps5.ps1"));
        config.shells.powershell7_profile_path = Some(root.join("ps7.ps1"));
        config
    }

    fn write_managed_profile(path: &Path, extra_before: &str, extra_after: &str) {
        let loader = render_loader(Path::new("/tmp/generated-for-test.sh"));
        let content = format!(
            "{extra_before}{}{extra_after}",
            install_loader("", &loader).unwrap()
        );
        fs::write(path, content).unwrap();
    }

    fn seed_managed_files(root: &Path) -> PathBuf {
        for relative in GENERATED_FILES {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "generated\n").unwrap();
        }
        let target = root.join("targets").join("tool.py");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, "print('keep')\n").unwrap();
        fs::write(root.join("aliases.db"), "db\n").unwrap();
        fs::write(root.join(DATABASE_OPEN_LOCK_FILE), "pid=1\n").unwrap();
        fs::write(root.join("operation.journal"), "state=completed\n").unwrap();
        fs::write(root.join("config.toml"), "[runtime]\n").unwrap();
        fs::create_dir_all(root.join("backups/rc")).unwrap();
        fs::write(root.join("backups/rc/rc-old.bak"), "old backup\n").unwrap();
        fs::create_dir_all(root.join("backups/db")).unwrap();
        fs::write(root.join("backups/db/aliases-old.db"), "old db\n").unwrap();
        fs::write(root.join("unrelated.txt"), "user file\n").unwrap();
        target
    }

    #[test]
    fn plan_is_pure_and_reports_exact_retain_and_purge_impact() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("plan");
        let root = temp_root("plan");
        let target = seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user before\n", "user after\n");
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();
        let before_rc = fs::read_to_string(&rc).unwrap();
        let before_entries: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let before_backups = fs::read_dir(root.join("backups/rc")).unwrap().count();

        let retain = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert_eq!(retain.mode, UninstallMode::Retain);
        assert!(retain.can_apply());
        assert!(retain.target_files_never_deleted);
        assert!(retain.config_retained);
        assert!(retain.config_exists);
        assert_eq!(retain.backup_keep, 3);
        assert_eq!(retain.generated_files.len(), 4);
        assert!(retain.database_exists);
        assert!(retain.journal_exists);
        assert!(retain.purge_deletions.is_empty());
        assert_eq!(retain.retained_backups.len(), 3);
        assert!(retain.retained_backups.contains(&root.join("backups/rc")));
        assert!(retain.retained_backups.contains(&root.join("backups/db")));
        let bash = retain
            .loaders
            .iter()
            .find(|loader| loader.shells == vec!["bash".to_string()])
            .unwrap();
        assert_eq!(bash.target, rc);
        assert_eq!(bash.state, UninstallBlockState::Present);
        assert!(bash.will_remove_block);
        assert!(bash.will_backup);
        assert_eq!(
            bash.backup_dir.as_deref(),
            Some(root.join("backups/rc").as_path())
        );
        assert_eq!(retain.retained_data_files().len(), 7);
        assert!(retain
            .retained_data_files()
            .contains(&root.join(DATABASE_OPEN_LOCK_FILE)));
        assert!(retain
            .warnings
            .iter()
            .all(|warning| warning.code != "config_invalid"));

        // Other configured candidates do not exist yet -> missing, no rewrite.
        let zsh = retain
            .loaders
            .iter()
            .find(|loader| loader.shells == vec!["zsh".to_string()])
            .unwrap();
        assert_eq!(zsh.state, UninstallBlockState::Missing);
        assert!(!zsh.will_remove_block);
        assert!(!zsh.will_backup);

        let purge = plan_uninstall(&paths(&root), &config, UninstallMode::Purge);
        assert_eq!(purge.mode, UninstallMode::Purge);
        assert_eq!(purge.purge_deletions.len(), 7);
        assert!(purge.purge_deletions.contains(&root.join("aliases.db")));
        assert!(purge
            .purge_deletions
            .contains(&root.join(DATABASE_OPEN_LOCK_FILE)));
        assert!(purge
            .purge_deletions
            .contains(&root.join("generated/bash.sh")));
        assert!(purge
            .purge_deletions
            .contains(&root.join("operation.journal")));
        assert!(purge.retained_data_files().is_empty());
        assert_eq!(purge.retained_backups, retain.retained_backups);

        // Planning never writes: profile, backup count, entries and targets are
        // byte-for-byte / name-for-name unchanged.
        assert_eq!(fs::read_to_string(&rc).unwrap(), before_rc);
        assert_eq!(
            fs::read_dir(root.join("backups/rc")).unwrap().count(),
            before_backups
        );
        let after_entries: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(before_entries.len(), after_entries.len());
        assert!(target.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn retain_removes_marked_blocks_with_backup_and_keeps_all_data() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("retain");
        let root = temp_root("retain");
        let target = seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user before\n", "user after\n");
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();
        let backup_before = fs::read_dir(root.join("backups/rc")).unwrap().count();

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        assert!(report.loader_removed);
        assert_eq!(report.removed_loader_blocks, vec![rc.clone()]);
        assert_eq!(report.profile_backups.len(), 1);
        assert!(report.profile_backups[0].starts_with(root.join("backups/rc")));
        assert!(report.removed_files.is_empty());
        assert_eq!(report.retained_files.len(), 7);
        assert!(report.retained_files.contains(&root.join("aliases.db")));
        assert!(report
            .retained_files
            .contains(&root.join(DATABASE_OPEN_LOCK_FILE)));
        assert!(report.config_retained);
        assert!(report.target_files_never_deleted);
        assert_eq!(
            fs::read_dir(root.join("backups/rc")).unwrap().count(),
            backup_before + 1
        );

        let content = fs::read_to_string(&rc).unwrap();
        assert!(!content.contains(START_MARKER));
        assert!(!content.contains(END_MARKER));
        assert!(content.contains("user before"));
        assert!(content.contains("user after"));
        assert!(root.join("aliases.db").exists());
        assert!(root.join("operation.journal").exists());
        for relative in GENERATED_FILES {
            assert!(root.join(relative).exists(), "{relative} must be retained");
        }
        assert!(target.exists());
        assert!(root.join("config.toml").exists());
        assert!(root.join("backups/rc/rc-old.bak").exists());
        assert!(root.join("backups/db/aliases-old.db").exists());
        assert!(root.join("unrelated.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn purge_removes_only_whitelisted_files_and_keeps_backups_config_and_targets() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("purge");
        let root = temp_root("purge");
        let target = seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user\n", "");
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap();
        assert!(report.is_success());
        assert!(report.loader_removed);
        assert_eq!(report.removed_files.len(), 7);
        assert_eq!(report.retained_files.len(), 0);
        assert!(report
            .removed_files
            .contains(&root.join(DATABASE_OPEN_LOCK_FILE)));
        for relative in PURGE_FILES {
            assert!(!root.join(relative).exists(), "{relative} must be purged");
        }
        assert!(target.exists(), "referenced target must never be deleted");
        assert_eq!(fs::read_to_string(&target).unwrap(), "print('keep')\n");
        assert!(root.join("config.toml").exists());
        assert!(root.join("backups/rc/rc-old.bak").exists());
        assert!(root.join("backups/db/aliases-old.db").exists());
        assert!(root.join("unrelated.txt").exists());
        assert!(report.profile_backups.len() == 1);
        assert!(report.profile_backups[0].exists());
        let content = fs::read_to_string(&rc).unwrap();
        assert_eq!(content, "user\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loader_candidates_cover_configured_default_and_config_root_fallback() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = HomeGuard::new("candidates");
        let root = temp_root("candidates");
        let configured = root.join("custom.bashrc");
        let fallback = root.join(".bashrc");
        let home_rc = home.root.join(".bashrc");
        for path in [&configured, &fallback, &home_rc] {
            write_managed_profile(path, "user\n", "");
        }
        let mut config = isolated_config(&root);
        config.shells.bash_rc_path = Some(configured.clone());
        config.save(&paths(&root)).unwrap();

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert!(plan.can_apply());
        let bash_targets: Vec<_> = plan
            .loaders
            .iter()
            .filter(|loader| loader.shells.iter().any(|shell| shell == "bash"))
            .map(|loader| (loader.target.clone(), loader.state.clone()))
            .collect();
        for path in [&configured, &fallback, &home_rc] {
            assert!(
                bash_targets
                    .iter()
                    .any(|(target, state)| target == path && *state == UninstallBlockState::Present),
                "missing candidate {}: {bash_targets:?}",
                path.display()
            );
        }

        let report = apply_uninstall_for(&paths(&root), UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        assert_eq!(report.removed_loader_blocks.len(), 3);
        for path in [&configured, &fallback, &home_rc] {
            let content = fs::read_to_string(path).unwrap();
            assert!(!content.contains(START_MARKER), "{}", path.display());
            assert!(content.contains("user"));
            assert!(path.exists());
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unsafe_markers_are_blockers_and_abort_without_partial_destructive_action() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("unsafe");
        let root = temp_root("unsafe");
        seed_managed_files(&root);
        let rc = root.join("bashrc");
        let malformed = format!("before\n{END_MARKER}\nuser middle\n{START_MARKER}\nafter\n");
        fs::write(&rc, &malformed).unwrap();
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Purge);
        assert!(!plan.can_apply());
        assert_eq!(plan.blockers.len(), 1);
        assert_eq!(plan.blockers[0].code, "loader_unsafe");
        let loader = plan
            .loaders
            .iter()
            .find(|loader| loader.target == rc)
            .unwrap();
        assert_eq!(loader.state.as_str(), "unsafe");
        assert!(!loader.will_remove_block);

        let error = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap_err();
        assert!(matches!(error, AliasError::UnsafePath));
        assert_eq!(fs::read_to_string(&rc).unwrap(), malformed);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(root.join("operation.journal").exists());
        assert!(!fs::read_dir(root.join("backups/rc"))
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("rc-1")));

        // Duplicated and unpaired markers are rejected the same way.
        for malformed in [
            format!("{START_MARKER}\nonly start\n"),
            format!("{START_MARKER}\na\n{END_MARKER}\n{START_MARKER}\nb\n{END_MARKER}\n"),
        ] {
            fs::write(&rc, &malformed).unwrap();
            assert!(matches!(
                apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap_err(),
                AliasError::UnsafePath
            ));
            assert_eq!(fs::read_to_string(&rc).unwrap(), malformed);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_profiles_are_blockers_with_stable_codes_and_no_writes() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("unreadable");
        let root = temp_root("unreadable");
        seed_managed_files(&root);
        let rc = root.join("bashrc");
        let bytes = [0xFFu8, 0xFE, 0x00, 0x80];
        fs::write(&rc, bytes).unwrap();
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Purge);
        assert!(!plan.can_apply());
        assert_eq!(plan.blockers[0].code, "loader_unreadable");
        let error = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap_err();
        assert_eq!(integration::loader_error_code(&error), "loader_unreadable");
        assert_eq!(fs::read(&rc).unwrap(), bytes);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());

        // A directory at the profile path is also unreadable, not missing.
        fs::remove_file(&rc).unwrap();
        fs::create_dir_all(&rc).unwrap();
        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert!(!plan.can_apply());
        assert!(
            plan.blockers[0].code.starts_with("loader_")
                && plan.blockers[0].code != "loader_missing"
                && plan.blockers[0].code != "loader_unsafe",
            "unexpected code: {}",
            plan.blockers[0].code
        );
        let loader = plan
            .loaders
            .iter()
            .find(|loader| loader.target == rc)
            .unwrap();
        assert_eq!(loader.state.as_str(), "unreadable");
        assert!(apply_uninstall(&paths(&root), &config, UninstallMode::Retain).is_err());
        assert!(rc.is_dir());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn non_not_found_profile_read_errors_are_blockers_not_missing() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("read-error");
        let root = temp_root("read-error");
        seed_managed_files(&root);
        let mut config = isolated_config(&root);
        // A path with an interior NUL fails metadata/read with InvalidInput:
        // `Path::exists()` returns false, which must NOT be classified as a
        // missing profile. Build it via OsString to stay cross-platform.
        #[cfg(unix)]
        let bad_path = {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            PathBuf::from(OsString::from_vec(b"bad\0profile".to_vec()))
        };
        #[cfg(not(unix))]
        let bad_path = PathBuf::from("bad\0profile");
        config.shells.bash_rc_path = Some(bad_path.clone());

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Purge);
        assert!(!plan.can_apply());
        let entry = plan
            .loaders
            .iter()
            .find(|loader| loader.target == bad_path)
            .expect("configured candidate must be planned");
        assert_eq!(entry.state.as_str(), "unreadable");
        assert!(!entry.will_remove_block);
        assert!(
            plan.blockers.iter().any(
                |blocker| blocker.path.as_deref() == Some(bad_path.as_path())
                    && blocker.code.starts_with("loader_")
                    && blocker.code != "loader_missing"
            ),
            "unexpected blockers: {:?}",
            plan.blockers
        );

        assert!(apply_uninstall(&paths(&root), &config, UninstallMode::Purge).is_err());
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(root.join("operation.journal").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn permission_denied_profile_is_a_blocker_on_unix() {
        use std::os::unix::fs::PermissionsExt;

        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("permission");
        let root = temp_root("permission");
        seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(
            &rc, "before
", "",
        );
        let mut config = isolated_config(&root);
        config.shells.bash_rc_path = Some(rc.clone());
        fs::set_permissions(&rc, fs::Permissions::from_mode(0o000)).unwrap();

        // Running as root can still read the file; skip the assertion then.
        if fs::read_to_string(&rc).is_ok() {
            fs::set_permissions(&rc, fs::Permissions::from_mode(0o600)).unwrap();
            let _ = fs::remove_dir_all(root);
            return;
        }

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Purge);
        assert!(!plan.can_apply());
        let entry = plan
            .loaders
            .iter()
            .find(|loader| loader.target == rc)
            .expect("configured bash candidate");
        assert_eq!(entry.state.as_str(), "unreadable");
        assert_eq!(plan.blockers[0].code, "loader_permission");
        let error = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap_err();
        assert_eq!(integration::loader_error_code(&error), "loader_permission");
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(rc.exists());

        fs::set_permissions(&rc, fs::Permissions::from_mode(0o600)).unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shared_profiles_are_flagged_and_removed_once() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("shared");
        let root = temp_root("shared");
        let shared = root.join("shared.rc");
        write_managed_profile(&shared, "user\n", "");
        let mut config = isolated_config(&root);
        config.shells.bash_rc_path = Some(shared.clone());
        config.shells.zsh_rc_path = Some(shared.clone());
        config.save(&paths(&root)).unwrap();

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert!(plan.can_apply());
        let entry = plan
            .loaders
            .iter()
            .find(|loader| loader.target == shared)
            .unwrap();
        assert_eq!(entry.shells, vec!["bash".to_string(), "zsh".to_string()]);
        assert!(entry.is_shared());
        assert_eq!(entry.state, UninstallBlockState::Shared);
        assert!(entry.will_remove_block);
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "loader_shared_path"
                && warning.path.as_deref() == Some(shared.as_path())));

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        assert_eq!(report.removed_loader_blocks, vec![shared.clone()]);
        assert_eq!(
            fs::read_dir(root.join("backups/rc")).unwrap().count(),
            1,
            "shared profile must be backed up once"
        );
        let content = fs::read_to_string(&shared).unwrap();
        assert!(!content.contains(START_MARKER));
        assert_eq!(content, "user\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_profiles_and_repeated_apply_are_idempotent() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("idempotent");
        let root = temp_root("idempotent");
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        for mode in [UninstallMode::Retain, UninstallMode::Purge] {
            let empty = apply_uninstall(&paths(&root), &config, mode).unwrap();
            assert!(empty.is_success());
            assert!(!empty.loader_removed);
            assert!(empty.removed_files.is_empty());
            assert_eq!(
                fs::read_dir(root.join("backups/rc")).unwrap().count(),
                0,
                "no-op apply must not create a profile backup"
            );
        }

        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user\n", "");
        let first = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert_eq!(first.removed_loader_blocks.len(), 1);
        let backups_after_first = fs::read_dir(root.join("backups/rc")).unwrap().count();
        let second = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert!(second.is_success());
        assert!(!second.loader_removed);
        assert!(second.removed_loader_blocks.is_empty());
        assert!(second.profile_backups.is_empty());
        assert_eq!(
            fs::read_dir(root.join("backups/rc")).unwrap().count(),
            backups_after_first,
            "no-op must not create another backup"
        );
        assert_eq!(fs::read_to_string(&rc).unwrap(), "user\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runtime_failures_are_reported_and_purge_does_not_run_after_loader_write_failure() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("failure");
        let root = temp_root("failure");
        seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user\n", "");
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        // A regular file where the backup directory belongs makes the profile
        // rewrite fail after preflight succeeds.
        let backup_blocker = root.join("backups/rc");
        fs::remove_dir_all(&backup_blocker).unwrap();
        fs::write(&backup_blocker, "not a directory\n").unwrap();

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap();
        assert!(!report.is_success());
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].code, "loader_write_failed");
        assert_eq!(report.errors[0].path.as_deref(), Some(rc.as_path()));
        assert!(fs::read_to_string(&rc).unwrap().contains(START_MARKER));
        assert!(
            root.join("aliases.db").exists() && root.join("generated/bash.sh").exists(),
            "purge must not delete data after a loader write failure"
        );
        assert!(report.retained_files.contains(&root.join("aliases.db")));

        // Restore backup path and make one purge entry a directory so its
        // removal fails; other whitelist entries are still removed and the
        // failure is reported instead of being swallowed.
        fs::remove_file(&backup_blocker).unwrap();
        fs::create_dir_all(&backup_blocker).unwrap();
        let generated = root.join("generated/bash.sh");
        fs::remove_file(&generated).unwrap();
        fs::create_dir_all(&generated).unwrap();
        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Purge).unwrap();
        assert!(report.loader_removed);
        assert!(!report.is_success());
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].code, "purge_remove_failed");
        assert_eq!(report.errors[0].path.as_deref(), Some(generated.as_path()));
        assert!(!root.join("aliases.db").exists());
        assert!(!root.join("operation.journal").exists());
        assert!(!root.join("generated/zsh.sh").exists());
        assert!(generated.is_dir());
        assert!(root.join("targets/tool.py").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_config_is_a_warning_and_apply_still_cleans_up() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("badcfg");
        let root = temp_root("badcfg");
        seed_managed_files(&root);
        let fallback = root.join(".bashrc");
        write_managed_profile(&fallback, "before\n", "after\n");
        fs::write(root.join("config.toml"), "not = [valid toml\n").unwrap();

        let plan = plan_uninstall_for(&paths(&root), UninstallMode::Purge);
        assert!(plan.can_apply());
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "config_invalid"));
        let report = apply_uninstall_for(&paths(&root), UninstallMode::Purge).unwrap();
        assert!(report.is_success());
        assert!(report.loader_removed);
        assert!(!root.join("aliases.db").exists());
        assert!(!root.join("generated/bash.sh").exists());
        let content = fs::read_to_string(&fallback).unwrap();
        assert!(!content.contains(START_MARKER));
        assert!(content.contains("before"));
        assert!(content.contains("after"));
        // The invalid config file is retained (never deleted by uninstall).
        assert!(root.join("config.toml").exists());
        let _ = fs::remove_dir_all(root);
    }

    fn write_profile_creating_parents(path: &Path, extra_before: &str, extra_after: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        write_managed_profile(path, extra_before, extra_after);
    }

    #[test]
    fn explicit_home_override_targets_only_that_home_and_ignores_environment() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let env_home = HomeGuard::new("override-env");
        let root = temp_root("override");
        let target = seed_managed_files(&root);
        let other_home = root.join("other-home");
        fs::create_dir_all(&other_home).unwrap();
        let config = isolated_config(&root);
        config.save(&paths(&root)).unwrap();

        // Plant managed blocks in both the explicit user home and the process
        // environment home. Only the explicit home may be touched.
        let explicit_bash = other_home.join(".bashrc");
        let explicit_zsh = other_home.join(".zshrc");
        write_profile_creating_parents(&explicit_bash, "explicit before\n", "explicit after\n");
        write_profile_creating_parents(&explicit_zsh, "explicit zsh\n", "");
        let env_bash = env_home.root.join(".bashrc");
        let env_zsh = env_home.root.join(".zshrc");
        write_profile_creating_parents(&env_bash, "env before\n", "");
        write_profile_creating_parents(&env_zsh, "env zsh\n", "");

        let mut expected_explicit = vec![explicit_bash.clone(), explicit_zsh.clone()];
        for shell in ["powershell5", "powershell7"] {
            if let Some(path) =
                integration::default_powershell_profile_path_with_home(shell, Some(&other_home))
            {
                write_profile_creating_parents(&path, "explicit ps\n", "");
                expected_explicit.push(path);
            }
            if let Some(path) =
                integration::default_powershell_profile_path_with_home(shell, Some(&env_home.root))
            {
                write_profile_creating_parents(&path, "env ps\n", "");
            }
        }
        let env_before = fs::read_to_string(&env_bash).unwrap();
        let env_zsh_before = fs::read_to_string(&env_zsh).unwrap();
        let env_ps_paths: Vec<PathBuf> = ["powershell5", "powershell7"]
            .into_iter()
            .filter_map(|shell| {
                integration::default_powershell_profile_path_with_home(shell, Some(&env_home.root))
            })
            .collect();
        let env_ps_before: Vec<String> = env_ps_paths
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect();

        let plan = plan_uninstall_with_home(
            &paths(&root),
            &config,
            UninstallMode::Retain,
            Some(&other_home),
        );
        assert!(plan.can_apply());
        for path in &expected_explicit {
            let entry = plan
                .loaders
                .iter()
                .find(|loader| loader.target == *path)
                .unwrap_or_else(|| panic!("explicit profile not planned: {}", path.display()));
            assert_eq!(entry.state, UninstallBlockState::Present);
            assert!(entry.will_remove_block);
        }
        for path in [&env_bash, &env_zsh].into_iter().chain(env_ps_paths.iter()) {
            assert!(
                plan.loaders.iter().all(|loader| loader.target != *path),
                "environment-home profile leaked into plan: {}",
                path.display()
            );
        }

        let report = apply_uninstall_with_home(
            &paths(&root),
            &config,
            UninstallMode::Retain,
            Some(&other_home),
        )
        .unwrap();
        assert!(report.is_success());
        for path in &expected_explicit {
            let content = fs::read_to_string(path).unwrap();
            assert!(
                !content.contains(START_MARKER) && !content.contains(END_MARKER),
                "explicit profile not cleaned: {}",
                path.display()
            );
        }
        // Environment-home profiles are byte-for-byte untouched and no
        // backups were written beside them.
        assert_eq!(fs::read_to_string(&env_bash).unwrap(), env_before);
        assert_eq!(fs::read_to_string(&env_zsh).unwrap(), env_zsh_before);
        for (path, before) in env_ps_paths.iter().zip(env_ps_before.iter()) {
            assert_eq!(&fs::read_to_string(path).unwrap(), before);
            assert!(!integration::profile_backup_dir(path).exists());
        }
        assert!(!env_home.root.join("backups/rc").exists());
        assert!(other_home.join("backups/rc").exists());
        // Data was retained in both modes, targets untouched.
        for relative in PURGE_FILES {
            assert!(root.join(relative).exists(), "{relative} must be retained");
        }
        assert!(target.exists());
        assert!(root.join("config.toml").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn explicit_home_override_plan_for_and_purge_handle_invalid_config() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let env_home = HomeGuard::new("override-invalid-env");
        let root = temp_root("override-invalid");
        let target = seed_managed_files(&root);
        let other_home = root.join("other-home");
        fs::create_dir_all(&other_home).unwrap();
        let explicit_bash = other_home.join(".bashrc");
        write_profile_creating_parents(&explicit_bash, "before\n", "after\n");
        let env_bash = env_home.root.join(".bashrc");
        write_profile_creating_parents(&env_bash, "env before\n", "");
        let env_before = fs::read_to_string(&env_bash).unwrap();
        // Also plant the legacy config-root fallback loader.
        let fallback = root.join(".bashrc");
        write_managed_profile(&fallback, "fallback\n", "");
        fs::write(root.join("config.toml"), "not = [valid toml\n").unwrap();

        let plan =
            plan_uninstall_for_with_home(&paths(&root), UninstallMode::Purge, Some(&other_home));
        assert!(plan.can_apply());
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "config_invalid"));
        assert!(plan
            .loaders
            .iter()
            .any(|loader| loader.target == explicit_bash && loader.will_remove_block));
        assert!(plan
            .loaders
            .iter()
            .any(|loader| loader.target == fallback && loader.will_remove_block));
        assert!(plan.loaders.iter().all(|loader| loader.target != env_bash));

        let report =
            apply_uninstall_for_with_home(&paths(&root), UninstallMode::Purge, Some(&other_home))
                .unwrap();
        assert!(report.is_success());
        assert!(!root.join("aliases.db").exists());
        assert!(!root.join("generated/bash.sh").exists());
        assert!(!root.join("operation.journal").exists());
        assert!(root.join("config.toml").exists());
        assert!(target.exists());
        assert!(root.join("backups/rc/rc-old.bak").exists());
        assert_eq!(
            fs::read_to_string(&explicit_bash).unwrap(),
            "before\nafter\n"
        );
        assert_eq!(fs::read_to_string(&fallback).unwrap(), "fallback\n");
        assert_eq!(fs::read_to_string(&env_bash).unwrap(), env_before);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn mode_strings_and_guard_helper_match_contract() {
        assert_eq!(UninstallMode::Retain.as_str(), "retain");
        assert_eq!(UninstallMode::Purge.as_str(), "purge");
        assert!(UninstallMode::Purge.is_purge());
        assert!(!UninstallMode::Retain.is_purge());
        let root = temp_root("guard");
        assert!(guard_missing_generated(&root.join("missing.sh")));
        fs::write(root.join("present.sh"), "x").unwrap();
        assert!(!guard_missing_generated(&root.join("present.sh")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_legacy_fallback_profiles_are_omitted_from_the_plan() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = HomeGuard::new("legacy-fallback");
        let root = temp_root("legacy-fallback");
        let _ = home;
        let config = isolated_config(&root);
        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert!(
            plan.loaders
                .iter()
                .all(|loader| loader.target != root.join(".bashrc")),
            "absent config-root fallback must not be listed: {:?}",
            plan.loaders
        );
        assert!(
            plan.loaders
                .iter()
                .all(|loader| loader.target != root.join(".zshrc")),
            "absent config-root fallback must not be listed: {:?}",
            plan.loaders
        );
        // The real (home) default candidate is still reported as missing.
        assert!(plan.loaders.iter().any(|loader| loader
            .shells
            .iter()
            .any(|shell| shell == "bash")
            && loader.state == UninstallBlockState::Missing));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn previous_profile_paths_are_previewed_and_cleaned_by_uninstall() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("previous-profile");
        let root = temp_root("previous-profile");
        seed_managed_files(&root);
        let current = root.join("ps7-current.ps1");
        let old = root.join("ps7-old.ps1");
        write_managed_profile(
            &old,
            "user before
",
            "user after
",
        );
        fs::write(
            &current, "current
",
        )
        .unwrap();
        let mut config = isolated_config(&root);
        config.shells.powershell7_profile_path = Some(current.clone());
        config
            .shells
            .previous_profiles
            .insert("powershell7".into(), vec![old.clone()]);
        config.shells.enabled = vec!["powershell7".into()];
        config.save(&paths(&root)).unwrap();

        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        let orphan = plan
            .loaders
            .iter()
            .find(|loader| loader.target == old)
            .expect("previous profile with a marker block must be listed");
        assert_eq!(orphan.shells, vec!["powershell7".to_string()]);
        assert_eq!(orphan.state, UninstallBlockState::Present);
        assert!(orphan.will_remove_block);
        assert!(orphan.legacy_profile);

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        assert!(report.removed_loader_blocks.contains(&old));
        let cleaned = fs::read_to_string(&old).unwrap();
        assert!(!cleaned.contains(START_MARKER));
        assert!(cleaned.contains("user before"));
        assert!(cleaned.contains("user after"));
        // A missing previous profile is harmless and never listed.
        let gone = root.join("ps7-gone.ps1");
        let mut config = paths(&root).load_config().unwrap();
        config
            .shells
            .previous_profiles
            .insert("powershell7".into(), vec![old.clone(), gone.clone()]);
        let plan = plan_uninstall(&paths(&root), &config, UninstallMode::Retain);
        assert!(plan.loaders.iter().all(|loader| loader.target != gone));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn existing_profile_rc_backup_directory_is_reported_as_retained() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = HomeGuard::new("profile-backups");
        let root = temp_root("profile-backups");
        let config = AppConfig::default();
        let rc = home.root.join(".bashrc");
        write_managed_profile(
            &rc, "user
", "",
        );
        let backup_dir = home.root.join("backups").join("rc");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::write(
            backup_dir.join("rc-1.bak"),
            "old
",
        )
        .unwrap();
        let plan = plan_uninstall_with_home(
            &paths(&root),
            &config,
            UninstallMode::Retain,
            Some(&home.root),
        );
        assert!(
            plan.retained_backups.contains(&backup_dir),
            "real RC backup directory must be listed: {:?}",
            plan.retained_backups
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_uninstall_clears_enabled_shells_and_keeps_other_config() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("clear-enabled");
        let root = temp_root("clear-enabled");
        seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(
            &rc, "user
", "",
        );
        let mut config = isolated_config(&root);
        config.runtime.language = "zh".into();
        config.shells.enabled = vec!["bash".into(), "powershell7".into()];
        config.save(&paths(&root)).unwrap();

        let report = apply_uninstall(&paths(&root), &config, UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        let reloaded = paths(&root).load_config().unwrap();
        assert!(
            reloaded.shells.enabled.is_empty(),
            "uninstall must clear enabled intent so the app returns to 'not configured'"
        );
        assert_eq!(reloaded.runtime.language, "zh");
        assert_eq!(reloaded.backups.rc_keep, 3);
        assert!(root.join("config.toml").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_config_toml_reports_partial_failure_instead_of_silent_success() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("unreadable-config-partial");
        let root = temp_root("unreadable-config-partial");
        seed_managed_files(&root);
        // Replace the config file with a directory: reading it fails with an
        // I/O error while the path still exists (models an ACL-denied file).
        fs::remove_file(root.join("config.toml")).unwrap();
        fs::create_dir(root.join("config.toml")).unwrap();
        let report = apply_uninstall_for(&paths(&root), UninstallMode::Retain).unwrap();
        assert!(
            !report.is_success(),
            "an unreadable config must not be reported as a clean uninstall"
        );
        assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
        assert_eq!(report.errors[0].code, "config_update_failed");
        assert_eq!(
            report.errors[0].path.as_deref(),
            Some(root.join("config.toml").as_path())
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_leaves_an_unparseable_config_toml_untouched() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("invalid-config-untouched");
        let root = temp_root("invalid-config-untouched");
        seed_managed_files(&root);
        let malformed = "not = [valid toml
";
        fs::write(root.join("config.toml"), malformed).unwrap();
        let report = apply_uninstall_for(&paths(&root), UninstallMode::Retain).unwrap();
        assert!(report.is_success());
        assert_eq!(
            fs::read_to_string(root.join("config.toml")).unwrap(),
            malformed
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_leaves_a_non_utf8_config_toml_untouched_best_effort() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("non-utf8-config-untouched");
        let root = temp_root("non-utf8-config-untouched");
        seed_managed_files(&root);
        let bytes = [0xFFu8, 0xFE];
        fs::write(root.join("config.toml"), bytes).unwrap();
        let rc = root.join(".bashrc");
        write_managed_profile(&rc, "before\n", "after\n");
        let report = apply_uninstall_for(&paths(&root), UninstallMode::Retain).unwrap();
        assert!(
            report.is_success(),
            "non-UTF-8 config is malformed and best-effort, not a partial failure: {:?}",
            report.errors
        );
        assert_eq!(
            fs::read(root.join("config.toml")).unwrap(),
            bytes,
            "malformed config bytes must stay untouched"
        );
        assert_eq!(fs::read_to_string(&rc).unwrap(), "before\nafter\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_reports_config_update_failed_when_saving_the_config_is_denied() {
        let _env = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _home = HomeGuard::new("readonly-config-save-denied");
        let root = temp_root("readonly-config-save-denied");
        let target = seed_managed_files(&root);
        let rc = root.join("bashrc");
        write_managed_profile(&rc, "user before\n", "user after\n");
        let mut config = isolated_config(&root);
        config.shells.enabled = vec!["bash".into()];
        config.runtime.language = "zh".into();
        config.save(&paths(&root)).unwrap();
        let config_file = root.join("config.toml");
        let saved = fs::read_to_string(&config_file).unwrap();
        let original_permissions = fs::metadata(&config_file).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&config_file, permissions).unwrap();

        let report = apply_uninstall_for(&paths(&root), UninstallMode::Retain).unwrap();
        assert!(!report.is_success());
        assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
        assert_eq!(report.errors[0].code, "config_update_failed");
        assert_eq!(
            report.errors[0].path.as_deref(),
            Some(config_file.as_path())
        );
        // The profile block was already cleaned; the read-only config keeps
        // the stale enabled intent and is not rewritten (F2-04).
        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            "user before\nuser after\n"
        );
        assert_eq!(fs::read_to_string(&config_file).unwrap(), saved);
        assert!(target.exists());

        fs::set_permissions(&config_file, original_permissions).unwrap();
        let _ = fs::remove_dir_all(root);
    }
}
