#![allow(clippy::items_after_test_module)]

use crate::error::AliasError;
use crate::model::{AliasRecord, ManagedNameSet};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn fingerprint_marker(name: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(name.as_bytes());
    format!("# aliasmgr fingerprint:{:x}", digest.finalize())
}
pub fn managed_definition(name: &str, definition: &str) -> String {
    format!("{definition} {}", fingerprint_marker(name))
}
pub const START_MARKER: &str = "# >>> Alias Manager >>>";
pub const END_MARKER: &str = "# <<< Alias Manager <<<";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderPosition {
    Missing,
    AtEnd,
    NotAtEnd,
}
pub fn loader_position(content: &str) -> Result<LoaderPosition, AliasError> {
    let start = content.matches(START_MARKER).count();
    let end = content.matches(END_MARKER).count();
    if start > 1 || end > 1 || start != end {
        return Err(AliasError::UnsafePath);
    } else if start == 0 {
        return Ok(LoaderPosition::Missing);
    }
    let start_index = content.find(START_MARKER).ok_or(AliasError::UnsafePath)?;
    let end_index = content.find(END_MARKER).ok_or(AliasError::UnsafePath)?;
    if end_index <= start_index {
        // An inverted pair (END before START) is malformed, not an empty block.
        return Err(AliasError::UnsafePath);
    }
    let end_index = end_index + END_MARKER.len();
    Ok(if content[end_index..].trim().is_empty() {
        LoaderPosition::AtEnd
    } else {
        LoaderPosition::NotAtEnd
    })
}

pub fn write_loader_file(path: &Path, content: &str, loader: &str) -> Result<(), AliasError> {
    write_loader_file_with_keep(
        path,
        content,
        loader,
        crate::config::BackupConfig::default().rc_keep,
    )
}
pub fn write_loader_file_with_keep(
    path: &Path,
    _content: &str,
    loader: &str,
    keep: usize,
) -> Result<(), AliasError> {
    let original = if path.exists() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    write_profile_content_with_keep(path, &install_loader(&original, loader)?, keep)
}
pub fn write_profile_content(path: &Path, content: &str) -> Result<(), AliasError> {
    write_profile_content_with_keep(
        path,
        content,
        crate::config::BackupConfig::default().rc_keep,
    )
}
pub fn write_profile_content_with_keep(
    path: &Path,
    content: &str,
    keep: usize,
) -> Result<(), AliasError> {
    write_profile_content_with_keep_backup(path, content, keep).map(|_| ())
}

/// Same as [`write_profile_content_with_keep`], returning the backup path when
/// an existing profile was backed up before the rewrite. Callers that report
/// their impact (for example uninstall) can show the exact kept backup; new
/// profiles produce no backup.
pub fn write_profile_content_with_keep_backup(
    path: &Path,
    content: &str,
    keep: usize,
) -> Result<Option<PathBuf>, AliasError> {
    // A fresh account may not have the profile's parent directory yet (for
    // example Documents\WindowsPowerShell); create it before backing up.
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let mut backup_path = None;
    if path.exists() {
        let backup_dir = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("backups/rc");
        fs::create_dir_all(&backup_dir)?;
        let backup = backup_dir.join(format!(
            "rc-{}.bak",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::copy(path, &backup)?;
        // The freshly created backup is protected and counts toward the retention budget,
        // so at most `keep` files remain (a keep of 0 still protects this write's backup).
        let _ = crate::rotation::prune_oldest(
            &backup_dir,
            keep.saturating_sub(1),
            std::slice::from_ref(&backup),
        );
        backup_path = Some(backup);
    }
    fs::write(path, content)?;
    Ok(backup_path)
}
pub fn _filesystem_exists(path: &Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fingerprint_marker_is_stable_and_embedded_in_managed_definition() {
        assert_eq!(fingerprint_marker("cm"), fingerprint_marker("cm"));
        assert_ne!(fingerprint_marker("cm"), fingerprint_marker("other"));
        assert!(managed_definition("cm", "cm() { true; }").contains("aliasmgr fingerprint:"));
    }
    #[test]
    fn rc_backups_are_rotated_to_the_configured_limit() {
        let root =
            std::env::temp_dir().join(format!("aliasmgr-rc-rotation-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let profile = root.join("profile.rc");
        for index in 0..12 {
            fs::write(&profile, format!("content {index}")).unwrap();
            write_profile_content(&profile, "updated").unwrap();
        }
        let backups = fs::read_dir(root.join("backups/rc")).unwrap().count();
        assert!(
            backups <= crate::config::BackupConfig::default().rc_keep,
            "retained {backups} backups"
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn configured_rc_keep_is_honored() {
        let root =
            std::env::temp_dir().join(format!("aliasmgr-rc-configured-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let paths = crate::config::AppPaths { root: root.clone() };
        let mut config = crate::config::AppConfig::default();
        config.backups.rc_keep = 3;
        config.save(&paths).unwrap();
        let config = paths.load_config().unwrap();
        assert_eq!(config.backups.rc_keep, 3);
        let profile = root.join("profile.rc");
        for index in 0..13 {
            fs::write(&profile, format!("content {index}")).unwrap();
            write_profile_content_with_keep(&profile, "updated", config.backups.rc_keep).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let backups = fs::read_dir(root.join("backups/rc")).unwrap().count();
        assert_eq!(backups, 3, "retained {backups} backups");
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn loader_install_is_idempotent_and_appends() {
        let loader = render_loader(Path::new("/tmp/generated.sh"));
        let once = install_loader("user\n", &loader).unwrap();
        assert_eq!(install_loader(&once, &loader).unwrap(), once);
        assert_eq!(loader_position(&once).unwrap(), LoaderPosition::AtEnd);
    }
    #[test]
    fn powershell_loader_contains_markers_and_safe_invocation() {
        let loader = render_powershell_loader(Path::new(
            r"C:\Users\me\alias-manager\generated\powershell5.ps1",
        ));
        assert!(loader.starts_with(START_MARKER));
        assert!(loader.contains(END_MARKER));
        assert!(loader.contains("Test-Path -LiteralPath $__aliasmgr_generated_file"));
        assert!(loader.contains(". $__aliasmgr_generated_file"));
        assert!(loader
            .contains("Remove-Variable __aliasmgr_generated_file -ErrorAction SilentlyContinue"));
        assert!(loader.contains(r"'C:\Users\me\alias-manager\generated\powershell5.ps1'"));
        assert!(!loader.contains("[ -r"));
        assert!(!loader.contains("unset -v"));
    }
    #[test]
    fn powershell_loader_escapes_single_quotes_in_paths() {
        let loader = render_powershell_loader(Path::new("/tmp/it's/generated.ps1"));
        assert!(loader.contains("'/tmp/it''s/generated.ps1'"));
    }
    #[test]
    fn loader_removal_preserves_user_content_and_rejects_unpaired_markers() {
        let loader = render_loader(Path::new("/tmp/generated.sh"));
        let content = install_loader("before\n", &loader).unwrap() + "after\n";
        assert!(remove_loader(&content).unwrap().contains("before"));
        assert!(remove_loader("# >>> Alias Manager >>>\n").is_err());
    }

    #[test]
    fn inverted_marker_pairs_are_rejected_without_duplicating_content() {
        let content = format!("before\n{END_MARKER}\nuser middle\n{START_MARKER}\nafter\n");
        assert!(matches!(
            loader_position(&content),
            Err(AliasError::UnsafePath)
        ));
        assert!(matches!(
            remove_loader(&content),
            Err(AliasError::UnsafePath)
        ));
        // The caller must not receive a "successful" rewrite at all.
        assert!(content.contains("user middle"));
    }

    #[test]
    fn multiple_marker_pairs_are_rejected_instead_of_removing_only_one() {
        let loader = render_loader(Path::new("/tmp/generated.sh"));
        let content = format!("{loader}{loader}");
        assert!(matches!(
            loader_position(&content),
            Err(AliasError::UnsafePath)
        ));
        assert!(matches!(
            remove_loader(&content),
            Err(AliasError::UnsafePath)
        ));
    }
    #[test]
    fn loader_install_preserves_crlf_line_endings() {
        let loader = render_loader(Path::new("C:\\generated.sh"));
        let installed = install_loader("before\r\n", &loader).unwrap();
        assert!(installed.contains("before\r\n"));
        assert!(installed.contains("# >>> Alias Manager >>>\r\n"));
        assert!(installed.contains("# <<< Alias Manager <<<\r\n"));
    }
    #[cfg(unix)]
    #[test]
    fn writing_loader_through_symlink_preserves_link_and_updates_target() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("aliasmgr-loader-link-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let target = root.join("real.rc");
        let link = root.join("profile.rc");
        fs::write(&target, "before\n").unwrap();
        symlink(&target, &link).unwrap();
        let loader = render_loader(Path::new("/tmp/generated.sh"));
        write_loader_file(&link, "before\n", &loader).unwrap();
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert!(fs::read_to_string(&target).unwrap().contains(START_MARKER));
        let _ = fs::remove_dir_all(root);
    }
}

pub fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
pub fn render_loader(generated_path: &Path) -> String {
    format!("{START_MARKER}\n# managed block, do not edit by hand\n__aliasmgr_generated_file={}\n[ -r \"$__aliasmgr_generated_file\" ] && . \"$__aliasmgr_generated_file\"\nunset -v __aliasmgr_generated_file\n{END_MARKER}\n", quote_posix(&generated_path.to_string_lossy()))
}
/// PowerShell equivalent of [`render_loader`]. The body only dot-sources a file
/// that exists, so a missing generated file cannot break profile startup, and it
/// removes its temporary variable afterwards. The path is single-quoted with
/// PowerShell's doubled-quote escaping.
pub fn render_powershell_loader(generated_path: &Path) -> String {
    let generated = generated_path.to_string_lossy().replace('\'', "''");
    format!("{START_MARKER}\n# managed block, do not edit by hand\n$__aliasmgr_generated_file = '{generated}'; if (Test-Path -LiteralPath $__aliasmgr_generated_file) {{ . $__aliasmgr_generated_file }}; Remove-Variable __aliasmgr_generated_file -ErrorAction SilentlyContinue\n{END_MARKER}\n")
}
pub fn install_loader(content: &str, loader: &str) -> Result<String, AliasError> {
    if content.matches(START_MARKER).count() > 1 || content.matches(END_MARKER).count() > 1 {
        return Err(AliasError::UnsafePath);
    }
    if content.contains(START_MARKER) != content.contains(END_MARKER) {
        return Err(AliasError::UnsafePath);
    }
    if content.contains(START_MARKER) {
        return Ok(content.to_string());
    }
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let loader = loader.replace("\r\n", "\n").replace('\n', newline);
    let separator = if content.is_empty() || content.ends_with('\n') {
        ""
    } else {
        newline
    };
    Ok(format!("{content}{separator}{loader}"))
}
pub fn remove_loader(content: &str) -> Result<String, AliasError> {
    // Validate marker count and order first; slicing with an inverted pair
    // would duplicate the content between END and START.
    if loader_position(content)? == LoaderPosition::Missing {
        return Ok(content.to_string());
    }
    let start = content.find(START_MARKER).ok_or(AliasError::UnsafePath)?;
    let end = content.find(END_MARKER).ok_or(AliasError::UnsafePath)?;
    if end <= start {
        return Err(AliasError::UnsafePath);
    }
    let end = end + END_MARKER.len();
    let end = if content[end..].starts_with("\r\n") {
        end + 2
    } else if content[end..].starts_with('\n') {
        end + 1
    } else {
        end
    };
    let mut result = String::with_capacity(content.len());
    result.push_str(&content[..start]);
    result.push_str(&content[end..]);
    Ok(result)
}
pub fn managed_names(names: &ManagedNameSet) -> Vec<String> {
    names
        .current
        .iter()
        .chain(names.retired.iter())
        .cloned()
        .collect()
}
pub fn render_cleanup(names: &ManagedNameSet) -> String {
    managed_names(names)
        .iter()
        .map(|name| {
            format!(
                "# aliasmgr cleanup:{}\nunalias {} 2>/dev/null\nunset -f {} 2>/dev/null\n",
                fingerprint_marker(name),
                quote_posix(name),
                quote_posix(name)
            )
        })
        .collect()
}
pub fn is_simple_alias(alias: &AliasRecord) -> bool {
    alias.restriction.is_none()
        && alias.fixed_args.is_empty()
        && !alias.pass_args
        && alias.working_directory.is_none()
        && alias.environment.is_empty()
        && alias.target_type != crate::model::TargetType::ChangeDirectory
        && !alias
            .executable
            .chars()
            .any(|c| c.is_whitespace() || "'\"$;&|<>".contains(c))
}
