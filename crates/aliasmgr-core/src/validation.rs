use crate::{
    error::AliasError,
    model::{AliasRecord, ShellKind, TargetType},
};
use std::path::Path;

pub fn validate_alias_name(name: &str) -> Result<(), AliasError> {
    if name.is_empty() || name.chars().count() > 64 {
        return Err(AliasError::InvalidAliasName);
    }
    // `__aliasmgr_*` is reserved for generated guard internals. A user alias
    // with this prefix could shadow the PowerShell canonicalization helper.
    if name.to_ascii_lowercase().starts_with("__aliasmgr_") {
        return Err(AliasError::InvalidAliasName);
    }
    for (index, character) in name.chars().enumerate() {
        let valid = if index == 0 {
            character.is_ascii_alphabetic() || character == '_'
        } else {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        };
        if !valid {
            return Err(AliasError::InvalidAliasName);
        }
    }
    Ok(())
}

pub fn validate_arg_template(alias: &AliasRecord) -> Result<(), AliasError> {
    let placeholder_count = alias
        .fixed_args
        .iter()
        .filter(|arg| arg.as_str() == "{{args}}")
        .count();
    if placeholder_count > 1 || (placeholder_count == 1 && !alias.pass_args) {
        return Err(AliasError::InvalidArgTemplate);
    }
    Ok(())
}

pub fn validate_powershell_name(name: &str) -> Result<(), AliasError> {
    const RESERVED: &[&str] = &["ls", "cp", "mv", "rm", "cat", "gc"];
    if RESERVED
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name))
    {
        return Err(AliasError::NameReserved);
    }
    Ok(())
}

pub fn validate_restriction(alias: &AliasRecord) -> Result<(), AliasError> {
    const MAX_PATHS: usize = 64;
    const MAX_PATH_CHARS: usize = 4096;
    let Some(restriction) = &alias.restriction else {
        return Ok(());
    };
    if restriction.paths.is_empty() {
        return Err(AliasError::InvalidAliasRecord(
            "restriction requires at least one path".into(),
        ));
    }
    if restriction.paths.len() > MAX_PATHS {
        return Err(AliasError::InvalidAliasRecord(format!(
            "restriction supports at most {MAX_PATHS} paths"
        )));
    }
    for path in &restriction.paths {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(AliasError::InvalidAliasRecord(
                "restriction paths must not be empty".into(),
            ));
        }
        if trimmed.chars().count() > MAX_PATH_CHARS {
            return Err(AliasError::InvalidAliasRecord(format!(
                "restriction path exceeds {MAX_PATH_CHARS} characters"
            )));
        }
        if trimmed.contains('\0') {
            return Err(AliasError::InvalidAliasRecord(
                "restriction paths must not contain NUL".into(),
            ));
        }
        if path.as_str() != trimmed {
            return Err(AliasError::InvalidAliasRecord(
                "restriction paths must not contain leading or trailing whitespace".into(),
            ));
        }
        if !Path::new(trimmed).is_absolute() {
            return Err(AliasError::InvalidAliasRecord(format!(
                "restriction path must be an absolute path for this platform (Windows drive/UNC paths on Windows, POSIX paths on Unix): {trimmed}"
            )));
        }
    }
    Ok(())
}

/// True when `value`, after trimming and expanding a leading `~`, is an
/// absolute working directory for this host.
pub fn is_absolute_working_directory(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    crate::config::expand_home_path(Path::new(trimmed)).is_absolute()
}

/// Normalizes and validates an alias working directory before it is stored.
///
/// The generated shell wrappers quote the directory as a single literal
/// (`cd -- '...'`), so a stored `~` would never be expanded by the shell and a
/// stored relative path would resolve against the caller's cwd. A leading `~`
/// is therefore expanded here with [`crate::config::expand_home_path`] and
/// surrounding whitespace is trimmed; the stored value is always an absolute
/// path unless `runtime.allow_relative_paths` is enabled, in which case a
/// trimmed relative path is kept as entered. `~user` is not expanded and is
/// always rejected.
pub fn normalize_working_directory(
    value: &str,
    allow_relative_paths: bool,
) -> Result<Option<String>, AliasError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains('\0') {
        return Err(AliasError::InvalidAliasRecord(
            "working directory must not contain NUL".into(),
        ));
    }
    let expanded = crate::config::expand_home_path(Path::new(trimmed));
    if expanded.is_absolute() {
        return Ok(Some(expanded.to_string_lossy().into_owned()));
    }
    if trimmed.starts_with('~') {
        return Err(AliasError::InvalidAliasRecord(format!(
            "working directory must be an absolute path; ~ could not be expanded and ~user is not supported: {trimmed}"
        )));
    }
    if allow_relative_paths {
        return Ok(Some(trimmed.to_owned()));
    }
    Err(AliasError::InvalidAliasRecord(format!(
        "working directory must be an absolute path (enable runtime.allow_relative_paths to allow relative paths): {trimmed}"
    )))
}

/// Normalizes `alias.working_directory` in place (trim + leading-`~` expansion)
/// and enforces `runtime.allow_relative_paths`. GUI, CLI, TUI and import all
/// call this before persisting; services, enable/disable and sync do not
/// rewrite stored records.
pub fn normalize_alias_working_directory(
    alias: &mut AliasRecord,
    allow_relative_paths: bool,
) -> Result<(), AliasError> {
    let normalized = normalize_working_directory(
        alias.working_directory.as_deref().unwrap_or(""),
        allow_relative_paths,
    )?;
    alias.working_directory = normalized;
    Ok(())
}

/// Non-mutating validation mirror for callers that only need a yes/no answer.
pub fn validate_working_directory(
    alias: &AliasRecord,
    allow_relative_paths: bool,
) -> Result<(), AliasError> {
    normalize_working_directory(
        alias.working_directory.as_deref().unwrap_or(""),
        allow_relative_paths,
    )
    .map(|_| ())
}

/// Best-effort working directory used at render time. Saved records are already
/// normalized, but expanding here also keeps older records containing `~` or
/// surrounding whitespace runnable after an upgrade without rewriting them.
pub fn rendered_working_directory(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = crate::config::expand_home_path(Path::new(trimmed));
    if expanded.is_absolute() {
        Some(expanded.to_string_lossy().into_owned())
    } else {
        Some(trimmed.to_owned())
    }
}

pub fn validate_alias(alias: &AliasRecord) -> Result<(), AliasError> {
    validate_alias_name(&alias.name)?;
    if alias.executable.trim().is_empty() {
        return Err(AliasError::InvalidAliasRecord(
            "executable must not be empty".into(),
        ));
    }
    if alias.shells.is_empty() {
        return Err(AliasError::InvalidAliasRecord(
            "at least one shell is required".into(),
        ));
    }
    if alias.advanced_shell_mode || alias.target_type == TargetType::RawShellCommand {
        return Err(AliasError::AdvancedModeUnsupported);
    }
    validate_arg_template(alias)?;
    validate_restriction(alias)?;
    if alias
        .shells
        .iter()
        .any(|shell| matches!(shell, ShellKind::PowerShell5 | ShellKind::PowerShell7))
    {
        validate_powershell_name(&alias.name)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PathRestriction, RestrictionMode};

    fn alias(name: &str) -> AliasRecord {
        AliasRecord {
            name: name.into(),
            executable: "tool".into(),
            ..Default::default()
        }
    }

    #[test]
    fn accepts_valid_names_and_rejects_invalid_names() {
        for name in ["cm", "copy-mv", "build_cam", "g1"] {
            assert!(validate_alias_name(name).is_ok());
        }
        for name in ["my alias", "a=b", "hello;world", "$cmd", ""] {
            assert!(validate_alias_name(name).is_err());
        }
        assert!(validate_alias_name(&"a".repeat(65)).is_err());
        for name in [
            "__aliasmgr_canonical_path",
            "__ALIASMGR_CANONICAL_PATH",
            "__aliasmgr_",
        ] {
            assert!(validate_alias_name(name).is_err());
        }
        assert!(validate_alias_name("__user_alias").is_ok());
    }

    #[test]
    fn validates_argument_placeholders() {
        let mut value = alias("cm");
        value.fixed_args = vec!["build".into(), "{{args}}".into()];
        assert!(validate_alias(&value).is_ok());
        value.pass_args = false;
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidArgTemplate)
        ));
        value.pass_args = true;
        value.fixed_args.push("{{args}}".into());
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidArgTemplate)
        ));
        value.fixed_args = vec!["{{{{args}}}}".into()];
        assert!(validate_alias(&value).is_ok());
    }

    #[test]
    fn working_directory_is_normalized_and_relative_paths_follow_the_policy() {
        // HOME/USERPROFILE are process-global and other core tests swap them
        // while holding ENV_LOCK; hold it here so the expected home directory
        // cannot change mid-test (or race with those tests).
        let _env_lock = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home =
            crate::config::home_dir().expect("test environment must expose a home directory");
        let absolute = if cfg!(windows) {
            "C:\\work"
        } else {
            "/tmp/work"
        };
        let mut value = alias("cm");
        value.working_directory = Some(format!("  {absolute}  "));
        normalize_alias_working_directory(&mut value, false).unwrap();
        assert_eq!(value.working_directory.as_deref(), Some(absolute));

        value.working_directory = Some("relative/dir".into());
        assert!(matches!(
            normalize_alias_working_directory(&mut value, false),
            Err(AliasError::InvalidAliasRecord(message))
                if message.contains("working directory must be an absolute path")
                    && message.contains("allow_relative_paths")
        ));
        normalize_alias_working_directory(&mut value, true).unwrap();
        assert_eq!(value.working_directory.as_deref(), Some("relative/dir"));
        value.working_directory = Some("  relative/dir  ".into());
        normalize_alias_working_directory(&mut value, true).unwrap();
        assert_eq!(value.working_directory.as_deref(), Some("relative/dir"));

        // A leading ~ expands to an absolute path at save time so the quoted
        // wrapper never depends on shell tilde expansion.
        let mut expanded_cases: Vec<(&str, Option<&str>)> =
            vec![("~", None), ("~/project", Some("project"))];
        if cfg!(windows) {
            // Backslash tilde paths are Windows-only; on POSIX `~\\project`
            // parses as a single `~user` component and is rejected below.
            expanded_cases.push(("~\\project", Some("project")));
        }
        for (raw, suffix) in expanded_cases {
            value.working_directory = Some(raw.into());
            normalize_alias_working_directory(&mut value, false).unwrap();
            let stored = value.working_directory.clone().unwrap();
            let expected = match suffix {
                Some(suffix) => home.join(suffix),
                None => home.clone(),
            };
            assert!(Path::new(&stored).is_absolute(), "{raw} -> {stored}");
            // Path equality is component-wise, so this tolerates trailing
            // separators and legitimate `~` characters in home paths (8.3
            // short names like `RUNNER~1`).
            assert_eq!(Path::new(&stored), expected.as_path(), "{raw} -> {stored}");
        }
        #[cfg(not(windows))]
        {
            // On POSIX a backslash after `~` is not a home-path separator, so
            // `~\\project` must be rejected as an unsupported `~user` form.
            assert!(!is_absolute_working_directory("~\\project"));
            for allow in [false, true] {
                value.working_directory = Some("~\\project".into());
                assert!(matches!(
                    normalize_alias_working_directory(&mut value, allow),
                    Err(AliasError::InvalidAliasRecord(message))
                        if message.contains("~user is not supported")
                ));
            }
        }
        // ~user is not expanded and must not be stored even with relative paths on.
        value.working_directory = Some("~other/project".into());
        for allow in [false, true] {
            assert!(matches!(
                normalize_alias_working_directory(&mut value, allow),
                Err(AliasError::InvalidAliasRecord(_))
            ));
        }
        value.working_directory = Some("bad\0dir".into());
        assert!(normalize_alias_working_directory(&mut value, true).is_err());
        for ignored in [None, Some("".into()), Some("   ".into())] {
            value.working_directory = ignored;
            normalize_alias_working_directory(&mut value, false).unwrap();
            assert_eq!(value.working_directory, None);
        }
        assert!(is_absolute_working_directory(absolute));
        assert!(is_absolute_working_directory("~"));
        assert!(!is_absolute_working_directory("tmp"));
        assert!(!is_absolute_working_directory("~other/x"));

        // Render-time fallback keeps older ~/whitespace records runnable.
        assert_eq!(
            rendered_working_directory("  /tmp/x  ").as_deref(),
            Some("/tmp/x")
        );
        assert_eq!(rendered_working_directory("   "), None);
        let expanded = rendered_working_directory("~/legacy").unwrap();
        assert!(Path::new(&expanded).is_absolute());
        assert_eq!(Path::new(&expanded), home.join("legacy").as_path());
    }

    #[test]
    fn rejects_advanced_mode_and_reserved_powershell_names() {
        let mut value = alias("cm");
        value.advanced_shell_mode = true;
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::AdvancedModeUnsupported)
        ));
        value.advanced_shell_mode = false;
        value.name = "ls".into();
        value.shells = vec![ShellKind::PowerShell7];
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::NameReserved)
        ));
    }

    #[test]
    fn reports_empty_executable_and_shells_distinctly() {
        let mut value = alias("cm");
        value.executable = "   ".into();
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("executable")
        ));
        let mut value = alias("cm");
        value.shells.clear();
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("shell")
        ));
    }

    #[test]
    fn validates_restriction_paths() {
        let absolute = std::env::temp_dir().to_string_lossy().into_owned();
        let mut value = alias("cm");
        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Whitelist,
            paths: vec![absolute.clone()],
        });
        assert!(validate_alias(&value).is_ok());

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Whitelist,
            paths: vec![format!(" {absolute} ")],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("leading or trailing whitespace")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Whitelist,
            paths: vec![],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("at least one path")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Blacklist,
            paths: vec!["relative/path".into()],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("absolute")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Blacklist,
            paths: vec!["   ".into()],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("must not be empty")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Blacklist,
            paths: vec![format!("{absolute}\0tail")],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("NUL")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Whitelist,
            paths: vec![absolute.clone(); 65],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("at most 64")
        ));

        value.restriction = Some(PathRestriction {
            mode: RestrictionMode::Whitelist,
            paths: vec![format!("{absolute}{}", "a".repeat(4096))],
        });
        assert!(matches!(
            validate_alias(&value),
            Err(AliasError::InvalidAliasRecord(message)) if message.contains("4096")
        ));
    }
}
