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

/// True when `value` is an absolute working directory for this host. A leading
/// `~` is accepted because generated shell wrappers expand it at run time.
pub fn is_absolute_working_directory(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        return true;
    }
    Path::new(trimmed).is_absolute()
}

/// Enforces the shared `runtime.allow_relative_paths` switch on the alias
/// working directory. GUI, CLI and TUI all call this before saving; a relative
/// working directory resolves against whatever directory the caller happens to
/// be in, so it is rejected unless the user explicitly opted in.
pub fn validate_working_directory(
    alias: &AliasRecord,
    allow_relative_paths: bool,
) -> Result<(), AliasError> {
    if allow_relative_paths {
        return Ok(());
    }
    let Some(working_directory) = alias.working_directory.as_deref() else {
        return Ok(());
    };
    let trimmed = working_directory.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if !is_absolute_working_directory(trimmed) {
        return Err(AliasError::InvalidAliasRecord(format!(
            "working directory must be an absolute path (enable runtime.allow_relative_paths to allow relative paths): {trimmed}"
        )));
    }
    Ok(())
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
    fn working_directory_must_be_absolute_unless_relative_paths_are_allowed() {
        let mut value = alias("cm");
        let absolute = if cfg!(windows) {
            "C:\\work"
        } else {
            "/tmp/work"
        };
        value.working_directory = Some(absolute.into());
        assert!(validate_working_directory(&value, false).is_ok());
        assert!(validate_working_directory(&value, true).is_ok());
        value.working_directory = Some("relative/dir".into());
        assert!(matches!(
            validate_working_directory(&value, false),
            Err(AliasError::InvalidAliasRecord(message))
                if message.contains("working directory must be an absolute path")
                    && message.contains("allow_relative_paths")
        ));
        assert!(
            validate_working_directory(&value, true).is_ok(),
            "allow_relative_paths=true must permit a relative working directory"
        );
        for allowed in ["~", "~/project", "~\\project"] {
            value.working_directory = Some(allowed.into());
            assert!(
                validate_working_directory(&value, false).is_ok(),
                "{allowed} expands to the home directory"
            );
        }
        for ignored in [None, Some("".into()), Some("   ".into())] {
            value.working_directory = ignored;
            assert!(validate_working_directory(&value, false).is_ok());
        }
        assert!(is_absolute_working_directory(absolute));
        assert!(!is_absolute_working_directory("tmp"));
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
