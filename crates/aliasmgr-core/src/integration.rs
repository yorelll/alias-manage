//! Shell-integration (loader) installation shared by the CLI and the GUI.
//!
//! Loader path resolution lives here so the two front ends cannot drift: the
//! CLI's `shell install`/`uninstall` and the GUI's `shell_install`/uninstall
//! both call these helpers. When no profile path is configured, PowerShell
//! targets resolve to the platform default (`%USERPROFILE%\Documents\...` on
//! Windows, `$HOME/.config/powershell/profile.ps1` elsewhere); tests must
//! override those paths or the environment and use an isolated config root.

use crate::{
    config::{AppConfig, AppPaths},
    error::AliasError,
    shells::common,
};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

/// Result of resolving where a shell's loader block lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderTarget {
    pub path: PathBuf,
    /// True for PowerShell profiles, which need the PowerShell loader syntax.
    pub powershell: bool,
}

/// Result of checking or changing the loader block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderOutcome {
    pub shell: String,
    pub target: PathBuf,
    /// True when the install/uninstall call actually changed the profile.
    pub changed: bool,
    /// True when the expected loader block is present at the end of the profile.
    pub installed: bool,
}

/// Default PowerShell profile path used when no override is configured.
pub fn default_powershell_profile_path(shell: &str) -> Option<PathBuf> {
    default_powershell_profile_path_with_home(shell, None)
}

/// Like [`default_powershell_profile_path`], but resolves the platform default
/// profile under `home` when provided instead of reading the process
/// environment. Installer helpers use this to target the original user's home
/// without changing process-wide environment variables.
pub fn default_powershell_profile_path_with_home(
    shell: &str,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if cfg!(windows) {
        let home = match home {
            Some(home) => home.to_path_buf(),
            None => std::env::var_os("USERPROFILE").map(PathBuf::from)?,
        };
        let folder = match shell {
            "powershell5" => "WindowsPowerShell",
            "powershell7" => "PowerShell",
            _ => return None,
        };
        Some(
            home.join("Documents")
                .join(folder)
                .join("Microsoft.PowerShell_profile.ps1"),
        )
    } else {
        let home = match home {
            Some(home) => home.to_path_buf(),
            None => std::env::var_os("HOME").map(PathBuf::from)?,
        };
        match shell {
            // Windows PowerShell 5.1 does not exist outside Windows.
            "powershell5" => None,
            "powershell7" => Some(home.join(".config").join("powershell").join("profile.ps1")),
            _ => None,
        }
    }
}

fn default_home(home: Option<&Path>) -> Option<PathBuf> {
    home.map(Path::to_path_buf).or_else(crate::config::home_dir)
}

/// Default Bash RC path with an optional explicit home override.
pub fn default_bash_rc_path_with_home(home: Option<&Path>) -> Option<PathBuf> {
    default_home(home).map(|home| home.join(".bashrc"))
}

/// Default Bash RC path. This is the user's real home (`$HOME/.bashrc`, or
/// `%USERPROFILE%\.bashrc` on Windows), not the config root, so a first-run
/// integration is actually loaded by a new shell.
pub fn default_bash_rc_path() -> Option<PathBuf> {
    default_bash_rc_path_with_home(None)
}

/// Default Zsh RC path with an optional explicit home override.
pub fn default_zsh_rc_path_with_home(home: Option<&Path>) -> Option<PathBuf> {
    default_home(home).map(|home| home.join(".zshrc"))
}

/// Default Zsh RC path (`$HOME/.zshrc`).
pub fn default_zsh_rc_path() -> Option<PathBuf> {
    default_zsh_rc_path_with_home(None)
}

fn configured_profile_path(
    configured: Option<PathBuf>,
    fallback: impl FnOnce() -> Option<PathBuf>,
    label: &str,
) -> Result<PathBuf, AliasError> {
    if let Some(path) = configured {
        if path.as_os_str().is_empty() {
            return Err(AliasError::Config(format!(
                "configured {label} must not be empty"
            )));
        }
        if !path.is_absolute() {
            return Err(AliasError::Config(format!(
                "configured {label} must be absolute (got {})",
                path.display()
            )));
        }
        return Ok(path);
    }
    fallback().ok_or(AliasError::ShellNotInstalled)
}

/// Resolves the profile/RC file for a Shell and whether the loader block must
/// use PowerShell syntax. A configured path always wins over the platform
/// default, which keeps tests and custom setups away from real profiles.
/// Configured paths must be absolute: resolving a relative profile against the
/// process working directory could create or edit an unintended file.
pub fn loader_target(
    config: &AppConfig,
    _paths: &AppPaths,
    shell: &str,
) -> Result<LoaderTarget, AliasError> {
    let name = shell.to_ascii_lowercase();
    let (path, powershell) = match name.as_str() {
        "bash" => (
            configured_profile_path(
                config.shells.bash_rc_path.clone(),
                default_bash_rc_path,
                "shells.bash_rc_path",
            )?,
            false,
        ),
        "zsh" => (
            configured_profile_path(
                config.shells.zsh_rc_path.clone(),
                default_zsh_rc_path,
                "shells.zsh_rc_path",
            )?,
            false,
        ),
        "powershell5" => (
            configured_profile_path(
                config.shells.powershell5_profile_path.clone(),
                || default_powershell_profile_path("powershell5"),
                "shells.powershell5_profile_path",
            )?,
            true,
        ),
        "powershell7" => (
            configured_profile_path(
                config.shells.powershell7_profile_path.clone(),
                || default_powershell_profile_path("powershell7"),
                "shells.powershell7_profile_path",
            )?,
            true,
        ),
        _ => return Err(AliasError::ShellNotInstalled),
    };
    Ok(LoaderTarget { path, powershell })
}

/// Every loader target that can be resolved on this platform, in stable shell
/// order. For each shell this includes the configured path *and* the built-in
/// fallback (config-root RC for Bash/Zsh, platform default for PowerShell), so
/// uninstall removes a loader written before an override was configured.
/// Duplicate profile paths are visited once.
pub fn all_loader_targets(config: &AppConfig, paths: &AppPaths) -> Vec<(String, LoaderTarget)> {
    let mut targets: Vec<(String, LoaderTarget)> = Vec::new();
    for shell in ["bash", "zsh", "powershell5", "powershell7"] {
        for target in loader_candidates(config, paths, shell) {
            if targets
                .iter()
                .any(|(_, existing)| existing.path == target.path)
            {
                continue;
            }
            targets.push((shell.to_string(), target));
        }
    }
    targets
}

/// All profile paths a shell may have written to: the configured override when
/// present plus the built-in fallback. Unsupported shells yield an empty list.
pub fn loader_candidates(config: &AppConfig, paths: &AppPaths, shell: &str) -> Vec<LoaderTarget> {
    loader_candidates_with_home(config, paths, shell, None)
}

/// Like [`loader_candidates`], but resolves platform-default profile and RC
/// paths under `home` when provided instead of reading the process
/// environment. Configured overrides and config-root fallbacks are unchanged.
pub fn loader_candidates_with_home(
    config: &AppConfig,
    paths: &AppPaths,
    shell: &str,
    home: Option<&Path>,
) -> Vec<LoaderTarget> {
    let name = shell.to_ascii_lowercase();
    let mut candidates: Vec<LoaderTarget> = Vec::new();
    let mut push = |path: Option<PathBuf>, powershell: bool| {
        if let Some(path) = path {
            if !candidates.iter().any(|target| target.path == path) {
                candidates.push(LoaderTarget { path, powershell });
            }
        }
    };
    match name.as_str() {
        "bash" => {
            push(config.shells.bash_rc_path.clone(), false);
            push(default_bash_rc_path_with_home(home), false);
            // Older releases wrote the fallback loader inside the config root.
            // It is no longer a default target, but uninstall must still find it.
            push(Some(paths.root.join(".bashrc")), false);
        }
        "zsh" => {
            push(config.shells.zsh_rc_path.clone(), false);
            push(default_zsh_rc_path_with_home(home), false);
            push(Some(paths.root.join(".zshrc")), false);
        }
        "powershell5" => {
            push(config.shells.powershell5_profile_path.clone(), true);
            push(
                default_powershell_profile_path_with_home("powershell5", home),
                true,
            );
        }
        "powershell7" => {
            push(config.shells.powershell7_profile_path.clone(), true);
            push(
                default_powershell_profile_path_with_home("powershell7", home),
                true,
            );
        }
        _ => {}
    }
    candidates
}

/// Directory where a profile/RC backup is written when the profile is
/// rewritten: `<profile parent>/backups/rc`, matching
/// `common::write_profile_content_with_keep`.
pub fn profile_backup_dir(target: &Path) -> PathBuf {
    target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("backups")
        .join("rc")
}

/// Effective profile-backup retention: `write_profile_content_with_keep`
/// always protects the freshly created backup, so `backups.rc_keep = 0` still
/// leaves one `.bak` file behind.
pub fn effective_rc_backup_keep(rc_keep: usize) -> usize {
    rc_keep.max(1)
}

/// Normalizes one path for same-target comparison by resolving symlinks and
/// existing parents (so a not-yet-created profile under a symlinked directory
/// matches), stripping Windows verbatim prefixes, and falling back to a
/// component-normalized path when canonicalization fails.
pub(crate) fn resolved_path_for_compare(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path)
        .ok()
        .or_else(|| {
            let parent = path.parent()?;
            let name = path.file_name()?;
            Some(std::fs::canonicalize(parent).ok()?.join(name))
        })
        .unwrap_or_else(|| {
            let mut normalized = PathBuf::new();
            for component in path.components() {
                normalized.push(component.as_os_str());
            }
            normalized
        });
    if cfg!(windows) {
        let text = resolved.to_string_lossy();
        let stripped = if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
            format!("\\\\{rest}")
        } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
            rest.to_string()
        } else {
            text.into_owned()
        };
        PathBuf::from(stripped)
    } else {
        resolved
    }
}

/// True when two configured profile/RC paths refer to the same file. Windows
/// comparison is ASCII case-insensitive; Unix comparison stays case-sensitive
/// and resolves symlinks. Shared by loader action planning and uninstall
/// planning so shared-profile detection cannot drift between the two.
pub fn same_loader_target(left: &Path, right: &Path) -> bool {
    let left = resolved_path_for_compare(left);
    let right = resolved_path_for_compare(right);
    if cfg!(windows) {
        left.to_string_lossy()
            .replace('\\', "/")
            .eq_ignore_ascii_case(&right.to_string_lossy().replace('\\', "/"))
    } else {
        left == right
    }
}

fn render_loader(generated: &Path, powershell: bool) -> String {
    if powershell {
        common::render_powershell_loader(generated)
    } else {
        common::render_loader(generated)
    }
}

/// Expected managed block for `shell` at its primary target. Used by Doctor to
/// validate the block without guessing at path syntax.
pub fn expected_loader(
    paths: &AppPaths,
    shell: &str,
) -> Result<(LoaderTarget, String), AliasError> {
    let config = paths.load_config()?;
    expected_loader_for(&config, paths, shell)
}

/// Same as [`expected_loader`] but uses an in-memory configuration, so setup
/// previews can show the block for unsaved path overrides.
pub fn expected_loader_for(
    config: &AppConfig,
    paths: &AppPaths,
    shell: &str,
) -> Result<(LoaderTarget, String), AliasError> {
    let name = shell.to_ascii_lowercase();
    let target = loader_target(config, paths, &name)?;
    let loader = render_loader(&paths.generated_path(&name), target.powershell);
    Ok((target, loader))
}

/// Reads a profile, treating a missing file as an empty profile. Other read
/// errors (permissions, a directory at the path, invalid UTF-8) propagate so
/// callers can report a distinct `loader_unreadable` condition instead of
/// silently claiming "not installed".
pub(crate) fn profile_content(path: &Path) -> Result<String, AliasError> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

/// Extracts the managed block, including both markers. `loader_position`
/// validates that the markers are paired and ordered before this is called.
fn managed_block(content: &str) -> Option<&str> {
    let start = content.find(common::START_MARKER)?;
    let end = content.find(common::END_MARKER)?;
    if end <= start || content.matches(common::START_MARKER).count() != 1 {
        return None;
    }
    Some(&content[start..end + common::END_MARKER.len()])
}

fn normalized_block(value: &str) -> String {
    value.replace("\r\n", "\n").trim_end().to_string()
}

/// True when the profile contains exactly the expected managed block. This is
/// stricter than "a marker exists": a loader pointing at a different config
/// root must be reported as missing and repaired by `install_loader`.
pub(crate) fn block_matches(content: &str, loader: &str) -> bool {
    managed_block(content)
        .map(|block| normalized_block(block) == normalized_block(loader))
        .unwrap_or(false)
}

/// Stable error code for a loader/profile failure, shared by sync results and
/// the GUI action/uninstall handlers.
pub fn loader_error_code(error: &AliasError) -> &'static str {
    match error {
        AliasError::Io(io) => match io.kind() {
            std::io::ErrorKind::NotFound => "loader_missing",
            std::io::ErrorKind::PermissionDenied => "loader_permission",
            std::io::ErrorKind::InvalidData => "loader_unreadable",
            _ => "loader_io",
        },
        AliasError::ShellNotInstalled => "loader_unsupported",
        AliasError::UnsafePath => "loader_unsafe",
        AliasError::Config(_) => "loader_config",
        _ => "loader_failed",
    }
}

/// Rich read-only classification of the managed loader block for one shell.
///
/// `loader_status` answers the boolean "is the expected block installed?";
/// the loader action preview needs to explain *why* a block is not valid
/// (relocated/hand-edited, written for another config root, unreadable, or
/// malformed markers) so the UI can show an accurate impact before writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderBlockState {
    /// The profile is missing or contains no Alias Manager markers.
    Missing,
    /// The expected managed block is at the end of the profile.
    Valid,
    /// A managed block exists but differs from the expected block or is not
    /// at the end of the profile (hand-edited or relocated).
    Stale,
    /// The managed block sources a generated file from another config root
    /// (or another location) rather than this root's generated file.
    OtherConfigRoot,
    /// No profile/RC target resolves for this shell on this platform/config.
    Unavailable,
    /// The profile exists but could not be read (permissions, encoding, ...).
    Unreadable { code: String, detail: String },
    /// Markers are unpaired, duplicated or out of order; never rewrite.
    Unsafe { detail: String },
    /// The loader target itself could not be resolved (for example an invalid
    /// profile override in `config.toml`).
    Error { code: String, detail: String },
}

impl LoaderBlockState {
    pub fn as_str(&self) -> &'static str {
        match self {
            LoaderBlockState::Missing => "missing",
            LoaderBlockState::Valid => "valid",
            LoaderBlockState::Stale => "stale",
            LoaderBlockState::OtherConfigRoot => "other_config_root",
            LoaderBlockState::Unavailable => "unavailable",
            LoaderBlockState::Unreadable { .. } => "unreadable",
            LoaderBlockState::Unsafe { .. } => "unsafe",
            LoaderBlockState::Error { .. } => "error",
        }
    }
}

/// Read-only inspection of one shell's profile/RC target and managed block.
/// Never writes. `expected_block` is the block this config root would install;
/// `current_block` is the safely-paired managed block currently in the profile
/// (if any) so an impact preview can show exactly what would be replaced or
/// removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderInspection {
    pub target: Option<PathBuf>,
    pub state: LoaderBlockState,
    pub expected_block: Option<String>,
    pub current_block: Option<String>,
}

/// Same as [`inspect_loader`] but uses an in-memory configuration.
pub fn inspect_loader_with_config(
    config: &AppConfig,
    paths: &AppPaths,
    shell: &str,
) -> LoaderInspection {
    let name = shell.to_ascii_lowercase();
    let target = match loader_target(config, paths, &name) {
        Ok(target) => target,
        Err(AliasError::ShellNotInstalled) => {
            return LoaderInspection {
                target: None,
                state: LoaderBlockState::Unavailable,
                expected_block: None,
                current_block: None,
            }
        }
        Err(error) => {
            return LoaderInspection {
                target: None,
                state: LoaderBlockState::Error {
                    code: loader_error_code(&error).to_string(),
                    detail: error.to_string(),
                },
                expected_block: None,
                current_block: None,
            }
        }
    };
    let generated = paths.generated_path(&name);
    let loader = render_loader(&generated, target.powershell);
    let content = match profile_content(&target.path) {
        Ok(content) => content,
        Err(error) => {
            return LoaderInspection {
                target: Some(target.path),
                state: LoaderBlockState::Unreadable {
                    code: loader_error_code(&error).to_string(),
                    detail: error.to_string(),
                },
                expected_block: Some(loader),
                current_block: None,
            }
        }
    };
    let position = match common::loader_position(&content) {
        Ok(position) => position,
        Err(_) => {
            return LoaderInspection {
                target: Some(target.path),
                state: LoaderBlockState::Unsafe {
                    detail: "unpaired, duplicated or out-of-order Alias Manager markers".into(),
                },
                expected_block: Some(loader),
                current_block: None,
            }
        }
    };
    let current_block = managed_block(&content).map(str::to_string);
    let state = match position {
        common::LoaderPosition::Missing => LoaderBlockState::Missing,
        common::LoaderPosition::AtEnd => {
            if target.path.exists() && block_matches(&content, &loader) {
                LoaderBlockState::Valid
            } else if current_block
                .as_deref()
                .is_some_and(|block| references_other_root(block, &generated))
            {
                LoaderBlockState::OtherConfigRoot
            } else {
                LoaderBlockState::Stale
            }
        }
        common::LoaderPosition::NotAtEnd => {
            if current_block
                .as_deref()
                .is_some_and(|block| references_other_root(block, &generated))
            {
                LoaderBlockState::OtherConfigRoot
            } else {
                LoaderBlockState::Stale
            }
        }
    };
    LoaderInspection {
        target: Some(target.path),
        state,
        expected_block: Some(loader),
        current_block,
    }
}

/// Read-only inspection using the persisted configuration.
pub fn inspect_loader(paths: &AppPaths, shell: &str) -> Result<LoaderInspection, AliasError> {
    let config = paths.load_config()?;
    Ok(inspect_loader_with_config(&config, paths, shell))
}

/// True when a paired managed block's explicit generated-file variable points
/// at `<some-root>/generated/<file>` for this shell and differs from
/// `expected_generated`. The quoted path is unescaped with the rendering
/// shell's own quoting rules (POSIX `'\''` or PowerShell `''`); comparison is
/// ASCII case-insensitive only on Windows and stays case-sensitive on Unix.
/// Arbitrary hand-edited blocks without that exact variable shape are never
/// classified as "another config root".
fn references_other_root(block: &str, expected_generated: &Path) -> bool {
    let Some(referenced) = referenced_generated_path(block) else {
        return false;
    };
    if !referenced.is_absolute() || paths_equivalent(&referenced, expected_generated) {
        return false;
    }
    let same_file_name = match (referenced.file_name(), expected_generated.file_name()) {
        (Some(left), Some(right)) if cfg!(windows) => left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy()),
        (Some(left), Some(right)) => left == right,
        _ => false,
    };
    if !same_file_name {
        return false;
    }
    referenced
        .parent()
        .and_then(|parent| parent.file_name())
        .is_some_and(|name| {
            if cfg!(windows) {
                name.to_string_lossy().eq_ignore_ascii_case("generated")
            } else {
                name == "generated"
            }
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoaderQuoteStyle {
    Posix,
    PowerShell,
}

/// Extracts the path literal from the managed block's
/// `__aliasmgr_generated_file` / `$__aliasmgr_generated_file` assignment.
fn referenced_generated_path(block: &str) -> Option<PathBuf> {
    for line in block.lines() {
        let trimmed = line.trim();
        let (raw, style) = if let Some(rest) = trimmed.strip_prefix("__aliasmgr_generated_file=") {
            (rest, LoaderQuoteStyle::Posix)
        } else if let Some(rest) = trimmed.strip_prefix("$__aliasmgr_generated_file") {
            let rest = rest.trim_start();
            let Some(rest) = rest.strip_prefix('=') else {
                continue;
            };
            (rest, LoaderQuoteStyle::PowerShell)
        } else {
            continue;
        };
        let value = parse_single_quoted(raw.trim_start(), style)?;
        return (!value.is_empty()).then(|| PathBuf::from(value));
    }
    None
}

/// Decodes one single-quoted literal using the renderer's escaping rules.
fn parse_single_quoted(value: &str, style: LoaderQuoteStyle) -> Option<String> {
    let mut chars = value.strip_prefix('\'')?.chars().peekable();
    let mut out = String::new();
    while let Some(character) = chars.next() {
        if character != '\'' {
            out.push(character);
            continue;
        }
        match style {
            LoaderQuoteStyle::PowerShell => {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                } else {
                    return Some(out);
                }
            }
            LoaderQuoteStyle::Posix => {
                // quote_posix encodes a literal quote as closing `'`, `\''`, reopen.
                let mut lookahead = chars.clone();
                if lookahead.next() == Some('\\')
                    && lookahead.next() == Some('\'')
                    && lookahead.next() == Some('\'')
                {
                    chars.next();
                    chars.next();
                    chars.next();
                    out.push('\'');
                } else {
                    return Some(out);
                }
            }
        }
    }
    None
}

/// Compares two paths as generated-file references. Only Windows file names
/// are case-insensitive; Unix roots differing in case stay distinct.
fn paths_equivalent(left: &Path, right: &Path) -> bool {
    if cfg!(windows) {
        left.to_string_lossy()
            .replace('\\', "/")
            .eq_ignore_ascii_case(&right.to_string_lossy().replace('\\', "/"))
    } else {
        left.components().eq(right.components())
    }
}

/// Reports whether the expected loader block is installed for `shell` without
/// writing.
///
/// A missing profile is reported as "not installed". An unpaired marker is an
/// `UnsafePath` error, and an unreadable profile is an I/O error; callers
/// surface those instead of guessing at a repair.
pub fn loader_status(paths: &AppPaths, shell: &str) -> Result<LoaderOutcome, AliasError> {
    let config = paths.load_config()?;
    loader_status_with_config(&config, paths, shell)
}

/// Same as [`loader_status`] but uses an in-memory configuration. Setup
/// planning uses this to evaluate unsaved executable/profile overrides.
pub fn loader_status_with_config(
    config: &AppConfig,
    paths: &AppPaths,
    shell: &str,
) -> Result<LoaderOutcome, AliasError> {
    let name = shell.to_ascii_lowercase();
    let target = loader_target(config, paths, &name)?;
    let content = profile_content(&target.path)?;
    let loader = render_loader(&paths.generated_path(&name), target.powershell);
    let installed = target.path.exists()
        && common::loader_position(&content)? == common::LoaderPosition::AtEnd
        && block_matches(&content, &loader);
    Ok(LoaderOutcome {
        shell: name,
        target: target.path,
        changed: false,
        installed,
    })
}

/// Installs the expected loader block for `shell`, creating the profile and its
/// parent directory when needed. A block that is missing, points at another
/// config root, or is not at the end of the profile is replaced/relocated.
pub fn install_loader(paths: &AppPaths, shell: &str) -> Result<LoaderOutcome, AliasError> {
    let config = paths.load_config()?;
    install_loader_with_config(&config, paths, shell)
}

/// Same as [`install_loader`] but uses an in-memory configuration, so a setup
/// action can persist and install in one operation without a second read.
pub fn install_loader_with_config(
    config: &AppConfig,
    paths: &AppPaths,
    shell: &str,
) -> Result<LoaderOutcome, AliasError> {
    let name = shell.to_ascii_lowercase();
    let target = loader_target(config, paths, &name)?;
    let generated = paths.generated_path(&name);
    let loader = render_loader(&generated, target.powershell);
    let before = profile_content(&target.path)?;
    let already_installed = target.path.exists()
        && common::loader_position(&before)? == common::LoaderPosition::AtEnd
        && block_matches(&before, &loader);
    if already_installed {
        return Ok(LoaderOutcome {
            shell: name,
            target: target.path,
            changed: false,
            installed: true,
        });
    }

    // Re-read immediately before writing so an edit made after the first read
    // is not overwritten with a stale snapshot. A small window remains between
    // this read and the write; see docs/user-guide.md.
    let before = profile_content(&target.path)?;
    let cleaned = common::remove_loader(&before)?;
    let after = common::install_loader(&cleaned, &loader)?;
    let changed = after != before;
    if changed {
        common::write_profile_content_with_keep(&target.path, &after, config.backups.rc_keep)?;
    }
    let installed = common::loader_position(&after)? == common::LoaderPosition::AtEnd
        && block_matches(&after, &loader);
    if !installed {
        // Never report success for a profile we could not bring to the
        // expected state (for example after a marker-order ambiguity).
        return Err(AliasError::UnsafePath);
    }
    Ok(LoaderOutcome {
        shell: name,
        target: target.path,
        changed,
        installed,
    })
}

/// Bytes of every file in a profile backup directory before an install, so a
/// rollback can put back backups that rotation pruned during the failed write.
struct ProfileBackupState {
    directory: PathBuf,
    existed: bool,
    parent_existed: bool,
    files: Vec<(OsString, Vec<u8>)>,
}

impl ProfileBackupState {
    fn capture(target: &Path) -> Result<Self, AliasError> {
        let directory = profile_backup_dir(target);
        let existed = directory.is_dir();
        let parent_existed = directory.parent().is_some_and(|parent| parent.exists());
        let mut files = Vec::new();
        if existed {
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                if entry.file_type()?.is_file() {
                    files.push((entry.file_name(), fs::read(entry.path())?));
                }
            }
        }
        Ok(Self {
            directory,
            existed,
            parent_existed,
            files,
        })
    }

    /// Restores the backup directory to its captured contents: removes files
    /// created by the failed install, recreates any backup rotation pruned and
    /// removes directories this install created.
    fn restore(&self) {
        let before: BTreeSet<OsString> = self.files.iter().map(|(name, _)| name.clone()).collect();
        if let Ok(entries) = fs::read_dir(&self.directory) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_file())
                    && !before.contains(&entry.file_name())
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        if !self.existed {
            let _ = fs::remove_dir(&self.directory);
            if !self.parent_existed {
                if let Some(parent) = self.directory.parent() {
                    let _ = fs::remove_dir(parent);
                }
            }
            return;
        }
        for (name, bytes) in &self.files {
            let path = self.directory.join(name);
            if fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
                let _ = fs::write(&path, bytes);
            }
        }
    }
}

/// Snapshot of a shell profile before a loader install. `restore` returns the
/// file to its exact prior bytes (or removes it when it did not exist), so a
/// failed command never leaves a loader block or a fresh backup behind.
struct ProfileRollback {
    target: PathBuf,
    existed: bool,
    original: Option<Vec<u8>>,
    backups: ProfileBackupState,
    /// Ancestor directories that did not exist before the install, nearest
    /// first. Only these (and only while empty) may be removed on rollback.
    missing_ancestors: Vec<PathBuf>,
}

impl ProfileRollback {
    fn capture(target: &Path) -> Result<Self, AliasError> {
        let existed = fs::symlink_metadata(target).is_ok();
        let original = if existed {
            Some(fs::read(target)?)
        } else {
            None
        };
        let backups = ProfileBackupState::capture(target)?;
        let mut missing_ancestors = Vec::new();
        let mut current = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf);
        while let Some(directory) = current {
            if directory.exists() {
                break;
            }
            missing_ancestors.push(directory.clone());
            current = directory
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(Path::to_path_buf);
        }
        Ok(Self {
            target: target.to_path_buf(),
            existed,
            original,
            backups,
            missing_ancestors,
        })
    }

    fn restore(&self) {
        self.backups.restore();
        match &self.original {
            Some(bytes) => {
                let _ = fs::write(&self.target, bytes);
            }
            None => {
                if !self.existed {
                    let _ = fs::remove_file(&self.target);
                    // Remove profile parent directories this failed install
                    // created, nearest first and only while empty; the first
                    // failure (existing directory, sibling content, permission
                    // error) stops the walk.
                    for directory in &self.missing_ancestors {
                        if fs::remove_dir(directory).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// Installs the loader block for `shell` and then runs `follow_up` (normally
/// persisting `shells.enabled`). This keeps the documented install ordering
/// (loader first, then enable intent) while making the pair atomic from the
/// caller's point of view: if either the profile write or `follow_up` fails,
/// the profile bytes and profile backups are restored to their prior state.
/// That prevents a failed `shell install` (for example when the config root
/// rejects writes) from leaving a loader block or a fresh backup behind.
///
/// The loader install is idempotent; when the block is already present the
/// profile is not rewritten, but a failing `follow_up` still leaves the
/// profile byte-for-byte identical to the snapshot.
pub fn install_loader_with_rollback<T>(
    paths: &AppPaths,
    shell: &str,
    follow_up: impl FnOnce(&AppConfig, &LoaderOutcome) -> Result<T, AliasError>,
) -> Result<(LoaderOutcome, T), AliasError> {
    let config = paths.load_config()?;
    let target = loader_target(&config, paths, shell)?;
    let snapshot = ProfileRollback::capture(&target.path)?;
    let outcome = match install_loader_with_config(&config, paths, shell) {
        Ok(outcome) => outcome,
        Err(error) => {
            snapshot.restore();
            return Err(error);
        }
    };
    match follow_up(&config, &outcome) {
        Ok(value) => Ok((outcome, value)),
        Err(error) => {
            snapshot.restore();
            Err(error)
        }
    }
}

/// Removes the marked loader block for `shell`. A missing profile or a profile
/// without a block is a successful no-op.
pub fn uninstall_loader(paths: &AppPaths, shell: &str) -> Result<LoaderOutcome, AliasError> {
    let config = paths.load_config()?;
    let name = shell.to_ascii_lowercase();
    let target = loader_target(&config, paths, &name)?;
    if !target.path.exists() {
        return Ok(LoaderOutcome {
            shell: name,
            target: target.path,
            changed: false,
            installed: false,
        });
    }
    let before = profile_content(&target.path)?;
    let cleaned = common::remove_loader(&before)?;
    let changed = cleaned != before;
    if changed {
        common::write_profile_content_with_keep(&target.path, &cleaned, config.backups.rc_keep)?;
    }
    Ok(LoaderOutcome {
        shell: name,
        target: target.path,
        changed,
        installed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ENV_LOCK;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-integration-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn configured_paths(label: &str, shell: &str) -> (PathBuf, PathBuf) {
        let root = temp_root(label);
        let paths = AppPaths { root: root.clone() };
        let profile = root.join("profile.rc");
        let mut config = AppConfig::default();
        match shell {
            "bash" => config.shells.bash_rc_path = Some(profile.clone()),
            "zsh" => config.shells.zsh_rc_path = Some(profile.clone()),
            "powershell5" => config.shells.powershell5_profile_path = Some(profile.clone()),
            "powershell7" => config.shells.powershell7_profile_path = Some(profile.clone()),
            _ => unreachable!(),
        }
        config.save(&paths).unwrap();
        (root, profile)
    }

    #[test]
    fn installs_a_loader_block_once_and_reports_it() {
        let (root, profile) = configured_paths("install", "bash");
        let paths = AppPaths { root: root.clone() };

        let first = install_loader(&paths, "bash").unwrap();
        assert!(first.changed);
        assert!(first.installed);
        assert_eq!(first.target, profile);
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.contains(common::START_MARKER));
        assert!(content.contains(&paths.generated_path("bash").to_string_lossy().into_owned()));

        let second = install_loader(&paths, "bash").unwrap();
        assert!(!second.changed, "re-install must be idempotent");
        assert!(loader_status(&paths, "bash").unwrap().installed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn creates_a_missing_profile_and_parent_directory() {
        let root = temp_root("nested");
        let profile = root.join("nested/deeper/profile.rc");
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.zsh_rc_path = Some(profile.clone());
        config.save(&paths).unwrap();

        let outcome = install_loader(&paths, "zsh").unwrap();
        assert!(outcome.changed);
        assert!(profile.exists());
        assert!(fs::read_to_string(&profile)
            .unwrap()
            .contains(&paths.generated_path("zsh").to_string_lossy().into_owned()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_removes_only_the_managed_block() {
        let (root, profile) = configured_paths("uninstall", "bash");
        let paths = AppPaths { root: root.clone() };
        fs::write(&profile, "user content\n").unwrap();
        install_loader(&paths, "bash").unwrap();

        let outcome = uninstall_loader(&paths, "bash").unwrap();
        assert!(outcome.changed);
        assert!(!outcome.installed);
        assert_eq!(fs::read_to_string(&profile).unwrap(), "user content\n");

        let again = uninstall_loader(&paths, "bash").unwrap();
        assert!(!again.changed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn status_distinguishes_missing_profile_and_unpaired_markers() {
        let (root, profile) = configured_paths("status", "powershell7");
        let paths = AppPaths { root: root.clone() };
        assert!(!loader_status(&paths, "powershell7").unwrap().installed);

        fs::write(&profile, format!("{}\n", common::START_MARKER)).unwrap();
        assert!(matches!(
            loader_status(&paths, "powershell7"),
            Err(AliasError::UnsafePath)
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn powershell_loader_uses_powershell_syntax() {
        let (root, profile) = configured_paths("powershell", "powershell5");
        let paths = AppPaths { root: root.clone() };
        install_loader(&paths, "powershell5").unwrap();
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.contains("Test-Path -LiteralPath"));
        assert!(content.contains(
            &paths
                .generated_path("powershell5")
                .to_string_lossy()
                .into_owned()
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loader_target_rejects_relative_configured_profile_paths() {
        let paths = AppPaths {
            root: std::env::temp_dir().join("aliasmgr-relative-target"),
        };
        for shell in ["bash", "zsh", "powershell5", "powershell7"] {
            let mut config = AppConfig::default();
            let relative = Some(PathBuf::from("relative/profile"));
            match shell {
                "bash" => config.shells.bash_rc_path = relative,
                "zsh" => config.shells.zsh_rc_path = relative,
                "powershell5" => config.shells.powershell5_profile_path = relative,
                "powershell7" => config.shells.powershell7_profile_path = relative,
                _ => unreachable!(),
            }
            let error = loader_target(&config, &paths, shell).unwrap_err();
            assert!(
                matches!(&error, AliasError::Config(message)
                    if message.contains("must be absolute") && message.contains("relative/profile")),
                "{shell}: {error}"
            );
        }

        let mut empty = AppConfig::default();
        empty.shells.bash_rc_path = Some(PathBuf::new());
        assert!(matches!(
            loader_target(&empty, &paths, "bash"),
            Err(AliasError::Config(message)) if message.contains("must not be empty")
        ));
    }

    #[test]
    fn bash_and_zsh_default_to_the_home_rc_not_the_config_root() {
        let _guard = ENV_LOCK.lock().unwrap();
        let keys = ["HOME", "USERPROFILE"];
        let saved = keys.map(|key| (key, std::env::var_os(key)));
        let home = temp_root("home-default");
        let config_root = temp_root("config-root-default");
        std::env::set_var("HOME", &home);
        #[cfg(windows)]
        std::env::set_var("USERPROFILE", &home);

        let paths = AppPaths {
            root: config_root.clone(),
        };
        let config = AppConfig::default();
        let bash = loader_target(&config, &paths, "bash").unwrap();
        assert_eq!(bash.path, home.join(".bashrc"));
        assert_ne!(bash.path, config_root.join(".bashrc"));
        let zsh = loader_target(&config, &paths, "zsh").unwrap();
        assert_eq!(zsh.path, home.join(".zshrc"));

        // The old config-root fallback remains an uninstall candidate only.
        let bash_candidates = loader_candidates(&config, &paths, "bash");
        assert!(bash_candidates
            .iter()
            .any(|target| target.path == home.join(".bashrc")));
        assert!(bash_candidates
            .iter()
            .any(|target| target.path == config_root.join(".bashrc")));
        let zsh_candidates = loader_candidates(&config, &paths, "zsh");
        assert!(zsh_candidates
            .iter()
            .any(|target| target.path == config_root.join(".zshrc")));

        for (key, value) in saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(config_root);
    }

    #[test]
    fn unsupported_shell_names_are_rejected() {
        let root = temp_root("unsupported");
        let paths = AppPaths { root: root.clone() };
        assert!(matches!(
            install_loader(&paths, "fish"),
            Err(AliasError::ShellNotInstalled)
        ));
        assert!(matches!(
            uninstall_loader(&paths, "sh"),
            Err(AliasError::ShellNotInstalled)
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn install_failure_surfaces_the_io_error() {
        let root = temp_root("install-failure");
        let directory = root.join("profile-is-a-directory");
        fs::create_dir_all(&directory).unwrap();
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(directory);
        config.save(&paths).unwrap();

        let result = install_loader(&paths, "bash");
        assert!(result.is_err(), "writing over a directory must fail");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn loader_status_propagates_unreadable_profiles() {
        let root = temp_root("unreadable-profile");
        let directory = root.join("profile-is-a-directory");
        fs::create_dir_all(&directory).unwrap();
        let paths = AppPaths { root: root.clone() };
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(directory);
        config.save(&paths).unwrap();

        // A directory at the profile path is not "no loader"; it is unreadable.
        assert!(matches!(
            loader_status(&paths, "bash"),
            Err(AliasError::Io(_))
        ));
        assert!(matches!(
            uninstall_loader(&paths, "bash"),
            Err(AliasError::Io(_))
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_loader_for_another_config_root_is_reported_missing_and_repaired() {
        let shared = temp_root("shared-profile");
        let profile = shared.join("profile.rc");
        let root_a = temp_root("root-a");
        let root_b = temp_root("root-b");
        for root in [&root_a, &root_b] {
            let paths = AppPaths { root: root.clone() };
            let mut config = AppConfig::default();
            config.shells.bash_rc_path = Some(profile.clone());
            config.save(&paths).unwrap();
        }
        let paths_a = AppPaths {
            root: root_a.clone(),
        };
        let paths_b = AppPaths {
            root: root_b.clone(),
        };

        install_loader(&paths_a, "bash").unwrap();
        let content_a = fs::read_to_string(&profile).unwrap();
        assert!(content_a.contains(
            &paths_a
                .generated_path("bash")
                .to_string_lossy()
                .into_owned()
        ));

        let status = loader_status(&paths_b, "bash").unwrap();
        assert!(
            !status.installed,
            "a loader pointing at another config root must not count as installed"
        );

        let repaired = install_loader(&paths_b, "bash").unwrap();
        assert!(repaired.changed);
        assert!(repaired.installed);
        let content_b = fs::read_to_string(&profile).unwrap();
        assert!(content_b.contains(
            &paths_b
                .generated_path("bash")
                .to_string_lossy()
                .into_owned()
        ));
        assert!(!content_b.contains(
            &paths_a
                .generated_path("bash")
                .to_string_lossy()
                .into_owned()
        ));
        assert_eq!(
            content_b.matches(common::START_MARKER).count(),
            1,
            "repair must leave exactly one managed block"
        );
        let _ = fs::remove_dir_all(shared);
        let _ = fs::remove_dir_all(root_a);
        let _ = fs::remove_dir_all(root_b);
    }

    #[test]
    fn a_relocated_loader_is_reported_missing_and_moved_to_the_end() {
        let (root, profile) = configured_paths("relocated", "bash");
        let paths = AppPaths { root: root.clone() };
        let loader = common::render_loader(&paths.generated_path("bash"));
        fs::write(&profile, format!("user before\n{loader}user after\n")).unwrap();

        let status = loader_status(&paths, "bash").unwrap();
        assert!(
            !status.installed,
            "a block before user content is not at the end"
        );

        let repaired = install_loader(&paths, "bash").unwrap();
        assert!(repaired.changed);
        assert!(repaired.installed);
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.starts_with("user before\nuser after\n"));
        assert!(content.trim_end().ends_with(common::END_MARKER));
        assert_eq!(content.matches(common::START_MARKER).count(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn inverted_marker_pairs_abort_without_rewriting_user_content() {
        let (root, profile) = configured_paths("inverted", "bash");
        let paths = AppPaths { root: root.clone() };
        let malformed = format!(
            "before\n{}\nuser middle\n{}\nafter\n",
            common::END_MARKER,
            common::START_MARKER
        );
        fs::write(&profile, &malformed).unwrap();

        assert!(matches!(
            install_loader(&paths, "bash"),
            Err(AliasError::UnsafePath)
        ));
        assert!(matches!(
            uninstall_loader(&paths, "bash"),
            Err(AliasError::UnsafePath)
        ));
        assert_eq!(
            fs::read_to_string(&profile).unwrap(),
            malformed,
            "a malformed profile must never be rewritten"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn two_loader_blocks_abort_instead_of_removing_only_one() {
        let (root, profile) = configured_paths("two-blocks", "bash");
        let paths = AppPaths { root: root.clone() };
        let loader = common::render_loader(&paths.generated_path("bash"));
        let malformed = format!("user\n{loader}{loader}");
        fs::write(&profile, &malformed).unwrap();

        assert!(matches!(
            install_loader(&paths, "bash"),
            Err(AliasError::UnsafePath)
        ));
        assert!(matches!(
            uninstall_loader(&paths, "bash"),
            Err(AliasError::UnsafePath)
        ));
        assert_eq!(fs::read_to_string(&profile).unwrap(), malformed);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn all_loader_targets_includes_configured_and_fallback_paths() {
        let root = temp_root("override-fallback");
        let paths = AppPaths { root: root.clone() };
        let configured = root.join("custom.bashrc");
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(configured.clone());
        config.save(&paths).unwrap();

        let targets = all_loader_targets(&config, &paths);
        let paths_only: Vec<_> = targets
            .iter()
            .map(|(_, target)| target.path.clone())
            .collect();
        assert!(paths_only.contains(&configured));
        assert!(
            paths_only.contains(&root.join(".bashrc")),
            "the config-root fallback must still be cleaned: {paths_only:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn all_loader_targets_deduplicates_and_skips_unsupported_shells() {
        let root = temp_root("all-targets");
        let paths = AppPaths { root: root.clone() };
        let shared = root.join("shared.rc");
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(shared.clone());
        config.shells.zsh_rc_path = Some(shared.clone());
        config.shells.powershell7_profile_path = Some(root.join("ps7.ps1"));
        config.save(&paths).unwrap();

        let targets = all_loader_targets(&config, &paths);
        let paths_only: Vec<_> = targets
            .iter()
            .map(|(_, target)| target.path.clone())
            .collect();
        assert_eq!(
            paths_only.iter().filter(|path| **path == shared).count(),
            1,
            "the same profile must be visited once"
        );
        assert!(
            targets.iter().any(|(shell, _)| shell == "bash")
                || targets.iter().any(|(shell, _)| shell == "zsh"),
            "the shared profile must be visited once under the first shell"
        );
        assert!(targets.iter().any(|(shell, _)| shell == "powershell7"));
        #[cfg(not(windows))]
        assert!(
            !targets.iter().any(|(shell, _)| shell == "powershell5"),
            "PowerShell 5.1 has no default profile outside Windows"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn env_overridden_default_profile_is_installed_and_uninstalled() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = temp_root("default-profile-env");
        let previous = std::env::var_os("USERPROFILE");
        std::env::set_var("USERPROFILE", &home);

        let root = temp_root("default-profile-config");
        let paths = AppPaths { root: root.clone() };
        // No configured profile: resolution must use the platform default.
        AppConfig::default().save(&paths).unwrap();
        let installed = install_loader(&paths, "powershell7").unwrap();
        let expected = home
            .join("Documents")
            .join("PowerShell")
            .join("Microsoft.PowerShell_profile.ps1");
        assert_eq!(installed.target, expected);
        assert!(expected.exists());
        assert!(loader_status(&paths, "powershell7").unwrap().installed);

        let removed = uninstall_loader(&paths, "powershell7").unwrap();
        assert!(removed.changed);
        assert!(
            !expected.exists()
                || !fs::read_to_string(&expected)
                    .unwrap()
                    .contains(common::START_MARKER)
        );

        match previous {
            Some(value) => std::env::set_var("USERPROFILE", value),
            None => std::env::remove_var("USERPROFILE"),
        }
        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(not(windows))]
    #[test]
    fn env_overridden_default_profile_is_installed_and_uninstalled() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = temp_root("default-profile-env");
        let previous = std::env::var_os("HOME");
        std::env::set_var("HOME", &home);

        let root = temp_root("default-profile-config");
        let paths = AppPaths { root: root.clone() };
        AppConfig::default().save(&paths).unwrap();
        let installed = install_loader(&paths, "powershell7").unwrap();
        let expected = home.join(".config").join("powershell").join("profile.ps1");
        assert_eq!(installed.target, expected);
        assert!(expected.exists());
        assert!(loader_status(&paths, "powershell7").unwrap().installed);

        let removed = uninstall_loader(&paths, "powershell7").unwrap();
        assert!(removed.changed);
        assert!(!fs::read_to_string(&expected)
            .unwrap()
            .contains(common::START_MARKER));

        match previous {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn resolves_windows_powershell_profile_defaults_from_userprofile() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = temp_root("profile-defaults");
        let home_string = home.to_string_lossy().into_owned();
        // Scope the process-wide override so it is always restored.
        let previous = std::env::var_os("USERPROFILE");
        std::env::set_var("USERPROFILE", &home);
        let five = default_powershell_profile_path("powershell5");
        let seven = default_powershell_profile_path("powershell7");
        let bash = default_powershell_profile_path("bash");
        match previous {
            Some(value) => std::env::set_var("USERPROFILE", value),
            None => std::env::remove_var("USERPROFILE"),
        }

        assert_eq!(
            five,
            Some(
                PathBuf::from(&home_string)
                    .join("Documents")
                    .join("WindowsPowerShell")
                    .join("Microsoft.PowerShell_profile.ps1")
            )
        );
        assert_eq!(
            seven,
            Some(
                PathBuf::from(&home_string)
                    .join("Documents")
                    .join("PowerShell")
                    .join("Microsoft.PowerShell_profile.ps1")
            )
        );
        assert_eq!(bash, None);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn inspect_loader_classifies_states_and_never_writes() {
        let (root, profile) = configured_paths("inspect-states", "bash");
        let paths = AppPaths { root: root.clone() };
        let config = paths.load_config().unwrap();

        // Missing profile and missing block both report Missing.
        let missing = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(missing.target.as_deref(), Some(profile.as_path()));
        assert_eq!(missing.state, LoaderBlockState::Missing);
        assert!(missing
            .expected_block
            .as_deref()
            .is_some_and(|block| block.contains(common::START_MARKER)));
        assert!(missing.current_block.is_none());
        assert_eq!(inspect_loader(&paths, "bash").unwrap(), missing);

        fs::write(&profile, "user content\n").unwrap();
        let missing_block = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(missing_block.state, LoaderBlockState::Missing);
        assert!(missing_block.current_block.is_none());
        assert_eq!(fs::read_to_string(&profile).unwrap(), "user content\n");

        // Unsupported shell -> Unavailable.
        let unsupported = inspect_loader_with_config(&config, &paths, "fish");
        assert_eq!(unsupported.state, LoaderBlockState::Unavailable);
        assert!(unsupported.target.is_none());
        assert!(unsupported.expected_block.is_none());

        // Valid expected block at the end.
        install_loader(&paths, "bash").unwrap();
        let valid = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(valid.state, LoaderBlockState::Valid);
        let expected = valid.expected_block.clone().unwrap();
        let expected_trimmed = expected.trim_end().to_string();
        let current = valid.current_block.clone().unwrap();
        assert_eq!(current, expected_trimmed);

        // Relocated block is Stale with the current block still reported.
        let relocated = format!("user before\n{expected}user after\n");
        fs::write(&profile, &relocated).unwrap();
        let stale = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(stale.state, LoaderBlockState::Stale);
        assert_eq!(
            stale.current_block.as_deref(),
            Some(expected_trimmed.as_str())
        );
        assert_eq!(fs::read_to_string(&profile).unwrap(), relocated);

        // A block pointing at another config root is distinguished.
        let other_root = temp_root("inspect-other-root");
        let other_paths = AppPaths {
            root: other_root.clone(),
        };
        let mut other_config = AppConfig::default();
        other_config.shells.bash_rc_path = Some(profile.clone());
        other_config.save(&other_paths).unwrap();
        install_loader(&other_paths, "bash").unwrap();
        let other = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(other.state, LoaderBlockState::OtherConfigRoot);
        assert!(other
            .current_block
            .as_deref()
            .is_some_and(|block| block.contains(
                &other_paths
                    .generated_path("bash")
                    .to_string_lossy()
                    .into_owned()
            )));
        assert!(other
            .expected_block
            .as_deref()
            .is_some_and(|block| block
                .contains(&paths.generated_path("bash").to_string_lossy().into_owned())));

        // A hand-edited block that no longer references any generated file
        // is Stale rather than "another config root".
        let hand_edited = expected.replace("__aliasmgr_generated_file", "hand_edited");
        fs::write(&profile, &hand_edited).unwrap();
        let edited = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(edited.state, LoaderBlockState::Stale);

        // Unpaired markers are Unsafe; a directory path is Unreadable.
        fs::write(&profile, format!("user\n{}\n", common::START_MARKER)).unwrap();
        let unsafe_state = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(
            unsafe_state.state,
            LoaderBlockState::Unsafe {
                detail: "unpaired, duplicated or out-of-order Alias Manager markers".into()
            }
        );
        assert!(unsafe_state.current_block.is_none());

        let directory = root.join("profile-dir");
        fs::create_dir_all(&directory).unwrap();
        let mut dir_config = config.clone();
        dir_config.shells.bash_rc_path = Some(directory.clone());
        let unreadable = inspect_loader_with_config(&dir_config, &paths, "bash");
        assert!(matches!(
            unreadable.state,
            LoaderBlockState::Unreadable { .. }
        ));
        assert!(directory.is_dir());

        // Invalid configured override -> Error, never a cwd-relative target.
        let mut bad_config = config.clone();
        bad_config.shells.bash_rc_path = Some(PathBuf::from("relative/.bashrc"));
        let error = inspect_loader_with_config(&bad_config, &paths, "bash");
        assert!(matches!(
            error.state,
            LoaderBlockState::Error { ref code, .. } if code == "loader_config"
        ));
        assert!(error.target.is_none());

        let _ = fs::remove_dir_all(other_root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn inspect_loader_other_root_handles_quotes_case_and_hand_edited_blocks() {
        // Root containing a single quote: POSIX renders `'\''`, PowerShell `''`.
        let root = temp_root("other's-root");
        let other_root = temp_root("other's-other-root");
        let paths = AppPaths { root: root.clone() };
        let other_paths = AppPaths {
            root: other_root.clone(),
        };
        let profile = root.join("bashrc");
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(profile.clone());
        config.save(&paths).unwrap();
        let expected_generated = paths.generated_path("bash");
        let expected_block = common::render_loader(&expected_generated);
        assert!(
            expected_block.contains("'\\''"),
            "test path must exercise POSIX quote escaping: {expected_block}"
        );

        // Relocated expected block with a quote in the path is Stale, not
        // mislabeled as another config root.
        fs::write(&profile, format!("before\n{expected_block}after\n")).unwrap();
        let relocated = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(
            relocated.state,
            LoaderBlockState::Stale,
            "relocated quote-path block must stay stale"
        );

        // The same block rendered for another root is OtherConfigRoot.
        let other_block = common::render_loader(&other_paths.generated_path("bash"));
        fs::write(&profile, &other_block).unwrap();
        let other = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(other.state, LoaderBlockState::OtherConfigRoot);

        // PowerShell quote doubling is decoded as well.
        let ps_profile = root.join("ps-profile.ps1");
        let mut ps_config = config.clone();
        ps_config.shells.powershell7_profile_path = Some(ps_profile.clone());
        ps_config.save(&paths).unwrap();
        let ps_other_block =
            common::render_powershell_loader(&other_paths.generated_path("powershell7"));
        assert!(
            ps_other_block.contains("''"),
            "test path must exercise PowerShell quote doubling: {ps_other_block}"
        );
        fs::write(&ps_profile, &ps_other_block).unwrap();
        let ps_other = inspect_loader_with_config(&ps_config, &paths, "powershell7");
        assert_eq!(ps_other.state, LoaderBlockState::OtherConfigRoot);

        // Relocated expected PowerShell block with a quote stays Stale.
        let ps_expected = common::render_powershell_loader(&paths.generated_path("powershell7"));
        fs::write(&ps_profile, format!("before\n{ps_expected}after\n")).unwrap();
        let ps_relocated = inspect_loader_with_config(&ps_config, &paths, "powershell7");
        assert_eq!(ps_relocated.state, LoaderBlockState::Stale);

        // Arbitrary hand-edited blocks that merely mention the generated file
        // name (or use a relative path) are Stale, never OtherConfigRoot.
        let mentioned = format!(
            "{}\n# see generated/bash.sh\n{}\n",
            common::START_MARKER,
            common::END_MARKER
        );
        fs::write(&profile, mentioned).unwrap();
        let mentioned_state = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(mentioned_state.state, LoaderBlockState::Stale);

        let relative = format!(
            "{}\n__aliasmgr_generated_file='relative/generated/bash.sh'\n{}\n",
            common::START_MARKER,
            common::END_MARKER
        );
        fs::write(&profile, relative).unwrap();
        let relative_state = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(relative_state.state, LoaderBlockState::Stale);

        // Case sensitivity follows the platform: flip case only in a directory
        // component above `generated/` while keeping `generated` and `bash.sh`
        // exact. That is OtherConfigRoot on Unix, while Windows folds ASCII
        // case and reports the differing block as Stale instead.
        let generated_dir = expected_generated
            .parent()
            .expect("generated path has a parent");
        assert_eq!(
            generated_dir.file_name().and_then(|name| name.to_str()),
            Some("generated")
        );
        let file_name = expected_generated
            .file_name()
            .and_then(|name| name.to_str())
            .expect("generated path has a file name");
        assert_eq!(file_name, "bash.sh");
        let root_dir = generated_dir.parent().expect("generated dir has a parent");
        let root_str = root_dir.to_string_lossy().into_owned();
        let (target_index, target_char) = root_str
            .char_indices()
            .rev()
            .find(|(_, character)| character.is_ascii_alphabetic())
            .expect("temp root contains an ASCII letter");
        let flip = |character: char| {
            if character.is_ascii_lowercase() {
                character.to_ascii_uppercase()
            } else {
                character.to_ascii_lowercase()
            }
        };
        let replaced = flip(target_char);
        let altered_root: String = root_str
            .char_indices()
            .map(|(index, character)| {
                if index == target_index {
                    replaced
                } else {
                    character
                }
            })
            .collect();
        assert_ne!(altered_root, root_str);
        let case_altered = PathBuf::from(&altered_root)
            .join("generated")
            .join(file_name);
        assert_eq!(
            case_altered
                .parent()
                .and_then(|parent| parent.file_name())
                .and_then(|name| name.to_str()),
            Some("generated")
        );
        assert_eq!(
            case_altered.file_name().and_then(|name| name.to_str()),
            Some(file_name)
        );
        let case_block = common::render_loader(&case_altered);
        fs::write(&profile, case_block).unwrap();
        let case_state = inspect_loader_with_config(&config, &paths, "bash");
        #[cfg(windows)]
        assert_eq!(case_state.state, LoaderBlockState::Stale);
        #[cfg(not(windows))]
        assert_eq!(case_state.state, LoaderBlockState::OtherConfigRoot);

        // A case-only change in the generated filename is not a valid
        // other-root shape on Unix and is folded on Windows; both are Stale.
        let altered_file_name = if file_name == file_name.to_ascii_uppercase() {
            file_name.to_ascii_lowercase()
        } else {
            file_name.to_ascii_uppercase()
        };
        assert_ne!(altered_file_name, file_name);
        let filename_case_block = common::render_loader(&generated_dir.join(&altered_file_name));
        fs::write(&profile, filename_case_block).unwrap();
        let filename_case_state = inspect_loader_with_config(&config, &paths, "bash");
        assert_eq!(filename_case_state.state, LoaderBlockState::Stale);

        let _ = fs::remove_dir_all(other_root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_restores_existing_profile_and_backups_when_enable_fails() {
        let (root, profile) = configured_paths("rollback-existing", "bash");
        let paths = AppPaths { root: root.clone() };
        // Keep only one backup so the install's rotation prunes the old file,
        // proving the rollback restores pruned backups as well as dropping the
        // fresh one.
        let mut config = paths.load_config().unwrap();
        config.backups.rc_keep = 1;
        config.save(&paths).unwrap();
        let original = "user-custom-before\nline-with-\u{4f60}\u{597d}\n";
        fs::write(&profile, original).unwrap();
        let backup_dir = profile_backup_dir(&profile);
        fs::create_dir_all(&backup_dir).unwrap();
        let old_backup = backup_dir.join("rc-1.bak");
        fs::write(&old_backup, b"older backup bytes\n").unwrap();

        let error = install_loader_with_rollback(&paths, "bash", |_config, outcome| {
            assert!(outcome.changed, "the loader write itself succeeds");
            Err::<(), _>(AliasError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "config root is not writable",
            )))
        })
        .unwrap_err();
        assert!(matches!(error, AliasError::Io(_)), "{error}");

        assert_eq!(fs::read_to_string(&profile).unwrap(), original);
        assert!(!fs::read_to_string(&profile)
            .unwrap()
            .contains(common::START_MARKER));
        let names: Vec<_> = fs::read_dir(&backup_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("rc-1.bak")]);
        assert_eq!(fs::read(&old_backup).unwrap(), b"older backup bytes\n");
        let config = paths.load_config().unwrap();
        assert!(config.shells.enabled.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_removes_profile_and_fresh_backup_dirs_for_a_new_profile() {
        let root = temp_root("rollback-fresh");
        let paths = AppPaths { root: root.clone() };
        let profile = root.join("Documents").join("profile.rc");
        let mut config = AppConfig::default();
        config.shells.bash_rc_path = Some(profile.clone());
        config.save(&paths).unwrap();

        let result = install_loader_with_rollback(&paths, "bash", |_config, _outcome| {
            Err::<(), _>(AliasError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot save config",
            )))
        });
        assert!(result.is_err());
        assert!(
            !profile.exists(),
            "a failed install must not create the profile"
        );
        let backup_dir = profile_backup_dir(&profile);
        assert!(!backup_dir.exists(), "no fresh backup directory remains");
        assert!(
            !backup_dir.parent().unwrap().exists(),
            "a newly created backups directory is removed"
        );
        assert!(
            !root.join("Documents").exists(),
            "newly created empty profile parent directories are removed"
        );
        assert!(root.exists(), "pre-existing ancestors are never removed");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_removes_nested_new_ancestors_but_keeps_existing_parents() {
        // Several missing levels: none existed before, so all are cleaned up.
        let root = temp_root("rollback-nested");
        let paths = AppPaths { root: root.clone() };
        let nested = root
            .join("Documents")
            .join("WindowsPowerShell")
            .join("profile.ps1");
        let mut config = AppConfig::default();
        config.shells.powershell5_profile_path = Some(nested.clone());
        config.save(&paths).unwrap();
        let result = install_loader_with_rollback(&paths, "powershell5", |_config, _outcome| {
            Err::<(), _>(AliasError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot save config",
            )))
        });
        assert!(result.is_err());
        assert!(!nested.exists());
        assert!(!root.join("Documents").join("WindowsPowerShell").exists());
        assert!(!root.join("Documents").exists());
        let _ = fs::remove_dir_all(&root);

        // A pre-existing ancestor with sibling content stays; only the new
        // empty directory below it is removed.
        let root = temp_root("rollback-partial-parent");
        let paths = AppPaths { root: root.clone() };
        let documents = root.join("Documents");
        fs::create_dir_all(&documents).unwrap();
        fs::write(documents.join("keep.txt"), b"user data").unwrap();
        let nested = documents.join("WindowsPowerShell").join("profile.ps1");
        let mut config = AppConfig::default();
        config.shells.powershell5_profile_path = Some(nested.clone());
        config.save(&paths).unwrap();
        let result = install_loader_with_rollback(&paths, "powershell5", |_config, _outcome| {
            Err::<(), _>(AliasError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot save config",
            )))
        });
        assert!(result.is_err());
        assert!(!nested.exists());
        assert!(!documents.join("WindowsPowerShell").exists());
        assert_eq!(fs::read(documents.join("keep.txt")).unwrap(), b"user data");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rollback_success_path_keeps_profile_and_reports_changes() {
        let (root, profile) = configured_paths("rollback-success", "bash");
        let paths = AppPaths { root: root.clone() };
        let (outcome, value) = install_loader_with_rollback(&paths, "bash", |_config, outcome| {
            assert!(outcome.installed);
            Ok::<_, AliasError>("enabled")
        })
        .unwrap();
        assert!(outcome.changed);
        assert_eq!(value, "enabled");
        assert!(fs::read_to_string(&profile)
            .unwrap()
            .contains(common::START_MARKER));
        let backups = profile_backup_dir(&profile);
        assert!(
            !backups.exists() || fs::read_dir(&backups).unwrap().next().is_none(),
            "a newly created profile has nothing to back up"
        );
        let _ = fs::remove_dir_all(root);
    }
}
