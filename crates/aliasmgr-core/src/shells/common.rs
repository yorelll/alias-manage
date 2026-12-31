#![allow(clippy::items_after_test_module)]

use crate::error::AliasError;
use crate::model::{AliasRecord, ManagedNameSet, ShellKind};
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

/// Marks a redacted environment value inside generated-file previews.
const PREVIEW_MASK: &str = crate::transfer::SENSITIVE_ENVIRONMENT_MASK;

/// Masks sensitive environment assignment values in generated shell output so
/// preview surfaces never reveal PASSWORD/TOKEN/SECRET/API_KEY/APIKEY values.
/// Only the value inside matching assignments is replaced with `***` in the
/// same quoting style; headers, fingerprints, checksums, quoting of everything
/// else and non-sensitive values are preserved byte-for-byte.
///
/// This fallback form has no database context, so it conservatively scans every
/// quoted assignment-looking token after `command env` until the first token
/// without `=`, and treats a token as sensitive when either the prefix before
/// the first `=` or the whole decoded token matches the sensitive substring
/// rule (so an environment key containing `=` can never leak its value). The
/// trade-off is that an executable path containing `=` cannot be recognized as
/// the command boundary and a later fixed argument that looks like a sensitive
/// assignment may be over-masked. Callers that can read the shared database
/// should use [`mask_generated_environment_with_context`] with both the known
/// environment keys and executable tokens; the key-only
/// [`mask_generated_environment_with_keys`] wrapper has no command tokens and
/// keeps the same conservative fixed-argument trade-off after an `=` executable.
pub fn mask_generated_environment(content: &str, shell: &ShellKind) -> String {
    match shell {
        ShellKind::PowerShell5 | ShellKind::PowerShell7 => mask_powershell_environment(content),
        _ => mask_posix_environment(content, None),
    }
}

/// Key-aware convenience wrapper equivalent to
/// [`mask_generated_environment_with_context`] with an empty `command_tokens`
/// list. It uses the environment keys known for the rendered shell records
/// (normally read from the shared database) to identify `command env`
/// assignments and preserve full keys even when they contain `=`. Without
/// executable tokens it cannot tell an executable path containing `=` from an
/// assignment, so it switches to conservative scanning after such a token and
/// may mask later fixed arguments that look like sensitive assignments. Callers
/// that know the executable tokens should use
/// [`mask_generated_environment_with_context`] instead. PowerShell masking does
/// not need either list (its assignments are explicit calls) but shares the
/// same sensitive-key rule.
pub fn mask_generated_environment_with_keys(
    content: &str,
    shell: &ShellKind,
    environment_keys: &[String],
) -> String {
    mask_generated_environment_with_context(content, shell, environment_keys, &[])
}

/// Key-aware form that also accepts the executable tokens known for the
/// rendered shell records (pass executable tokens only, never fixed arguments:
/// a stale environment entry could equal a fixed argument and end screening
/// early). A known executable token ends the environment list even if its path
/// contains `=`, and after any unknown token (a stale generated file whose
/// database keys changed) scanning switches to the conservative rule for the
/// rest of that `command env` block so later sensitive assignments are still
/// masked.
pub fn mask_generated_environment_with_context(
    content: &str,
    shell: &ShellKind,
    environment_keys: &[String],
    command_tokens: &[String],
) -> String {
    match shell {
        ShellKind::PowerShell5 | ShellKind::PowerShell7 => mask_powershell_environment(content),
        _ => mask_posix_environment(content, Some((environment_keys, command_tokens))),
    }
}

/// Decodes a POSIX single-quoted token produced by [`quote_posix`] (which
/// escapes an embedded apostrophe as `'\''`) starting at the opening quote.
fn parse_posix_single_quoted(chars: &[char], start: usize) -> (String, usize) {
    let mut index = start + 1;
    let mut decoded = String::new();
    while index < chars.len() {
        if chars[index] == '\'' {
            if index + 3 < chars.len()
                && chars[index + 1] == '\\'
                && chars[index + 2] == '\''
                && chars[index + 3] == '\''
            {
                decoded.push('\'');
                index += 4;
                continue;
            }
            return (decoded, index + 1);
        }
        decoded.push(chars[index]);
        index += 1;
    }
    // Unterminated token: treat the remainder as the token so masking never
    // leaves a partial value behind.
    (decoded, index)
}

/// Finds the longest known environment key that prefixes `decoded` followed by
/// the `=` separator. Longest-first handles keys that themselves contain `=`
/// (for example `FOO=TOKEN`) alongside shorter prefixes.
fn known_environment_key<'a>(decoded: &str, keys: &'a [String]) -> Option<&'a str> {
    keys.iter()
        .filter(|key| {
            decoded
                .strip_prefix(key.as_str())
                .is_some_and(|rest| rest.starts_with('='))
        })
        .max_by_key(|key| key.len())
        .map(String::as_str)
}

fn is_sensitive_key(key: &str) -> bool {
    crate::transfer::is_sensitive_environment_key(key)
}

fn contains_command_token(tokens: &[String], decoded: &str) -> bool {
    tokens.iter().any(|token| token == decoded)
}

/// Builds the masked replacement for an assignment-looking token without ever
/// producing an empty-prefix `'=***'` (which used to swallow an executable
/// whose name merely contained a sensitive substring).
fn mask_posix_token(decoded: &str) -> String {
    match decoded.split_once('=') {
        Some((prefix, _)) if !prefix.is_empty() => quote_posix(&format!("{prefix}={PREVIEW_MASK}")),
        _ => quote_posix(PREVIEW_MASK),
    }
}

/// Bash and Zsh render environment entries as `command env 'KEY=value' ...`.
///
/// With database context, tokens matching a known environment key (longest key
/// first, so keys containing `=` work) are handled as assignments and known
/// command tokens end the environment list. Any other token first switches to
/// the conservative assignment scan for the rest of this `command env` block,
/// so a stale file whose keys changed in the database still masks every later
/// sensitive assignment; tokens without `=` are always treated as the
/// executable/argument boundary and copied unchanged.
fn mask_posix_environment(content: &str, context: Option<(&[String], &[String])>) -> String {
    let needle: Vec<char> = "command env ".chars().collect();
    let chars: Vec<char> = content.chars().collect();
    let mut out = String::with_capacity(content.len());
    let mut index = 0;
    while index < chars.len() {
        if !chars[index..].starts_with(&needle) {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        out.extend(chars[index..index + needle.len()].iter());
        let mut cursor = index + needle.len();
        let mut conservative = context.is_none();
        loop {
            let space_start = cursor;
            while cursor < chars.len() && chars[cursor] == ' ' {
                cursor += 1;
            }
            if cursor >= chars.len() || chars[cursor] != '\'' {
                out.extend(chars[space_start..cursor].iter());
                index = cursor;
                break;
            }
            let (decoded, token_end) = parse_posix_single_quoted(&chars, cursor);
            if let Some((keys, commands)) = context {
                if !conservative {
                    if let Some(key) = known_environment_key(&decoded, keys) {
                        out.extend(chars[space_start..cursor].iter());
                        if is_sensitive_key(key) {
                            out.push_str(&quote_posix(&format!("{key}={PREVIEW_MASK}")));
                        } else {
                            out.extend(chars[cursor..token_end].iter());
                        }
                        cursor = token_end;
                        continue;
                    }
                    if contains_command_token(commands, &decoded) {
                        out.extend(chars[space_start..token_end].iter());
                        index = token_end;
                        break;
                    }
                    // Unknown token with database context means the generated
                    // file may be stale (env keys added/removed); fall back to
                    // conservative scanning for the rest of this block.
                    conservative = true;
                } else if contains_command_token(commands, &decoded) {
                    out.extend(chars[space_start..token_end].iter());
                    index = token_end;
                    break;
                }
            }
            out.extend(chars[space_start..cursor].iter());
            match decoded.split_once('=') {
                Some((prefix, _)) => {
                    let sensitive = is_sensitive_key(prefix) || is_sensitive_key(&decoded);
                    if sensitive {
                        out.push_str(&mask_posix_token(&decoded));
                    } else {
                        out.extend(chars[cursor..token_end].iter());
                    }
                    cursor = token_end;
                }
                None => {
                    // A token without `=` is the executable (or an argument
                    // once conservative mode has started); everything after it
                    // stays untouched.
                    out.extend(chars[cursor..token_end].iter());
                    index = token_end;
                    break;
                }
            }
        }
    }
    out
}

/// Decodes a PowerShell single-quoted literal (`''` escapes `'`) starting at
/// the opening quote.
fn parse_powershell_single_quoted(chars: &[char], start: usize) -> (String, usize) {
    let mut index = start + 1;
    let mut decoded = String::new();
    while index < chars.len() {
        if chars[index] == '\'' {
            if index + 1 < chars.len() && chars[index + 1] == '\'' {
                decoded.push('\'');
                index += 2;
                continue;
            }
            return (decoded, index + 1);
        }
        decoded.push(chars[index]);
        index += 1;
    }
    (decoded, index)
}

/// PowerShell renders environment assignments as
/// `[Environment]::SetEnvironmentVariable('KEY', 'value')`. Restore calls use a
/// variable expression for the second argument and are left untouched.
fn mask_powershell_environment(content: &str) -> String {
    let needle: Vec<char> = "[Environment]::SetEnvironmentVariable(".chars().collect();
    let chars: Vec<char> = content.chars().collect();
    let mut out = String::with_capacity(content.len());
    let mut index = 0;
    while index < chars.len() {
        if !chars[index..].starts_with(&needle) {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        out.extend(chars[index..index + needle.len()].iter());
        let mut cursor = index + needle.len();
        let first_start = cursor;
        while cursor < chars.len() && chars[cursor] == ' ' {
            cursor += 1;
        }
        if cursor >= chars.len() || chars[cursor] != '\'' {
            out.extend(chars[first_start..cursor].iter());
            index = cursor;
            continue;
        }
        let (key, key_end) = parse_powershell_single_quoted(&chars, cursor);
        out.extend(chars[first_start..key_end].iter());
        let mut next = key_end;
        while next < chars.len() && chars[next] == ' ' {
            next += 1;
        }
        if next >= chars.len() || chars[next] != ',' {
            index = key_end;
            continue;
        }
        out.extend(chars[key_end..=next].iter());
        next += 1;
        let value_space_start = next;
        while next < chars.len() && chars[next] == ' ' {
            next += 1;
        }
        out.extend(chars[value_space_start..next].iter());
        if next < chars.len() && chars[next] == '\'' {
            let (_value, value_end) = parse_powershell_single_quoted(&chars, next);
            if crate::transfer::is_sensitive_environment_key(&key) {
                out.push_str("'***'");
            } else {
                out.extend(chars[next..value_end].iter());
            }
            index = value_end;
        } else {
            index = next;
        }
    }
    out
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

    fn mask_test_alias() -> AliasRecord {
        let mut alias = AliasRecord {
            name: "demo".into(),
            executable: "cmd".into(),
            fixed_args: vec!["PASSWORD=literal-arg".into()],
            working_directory: Some("/tmp/work".into()),
            ..Default::default()
        };
        for (key, value) in [
            ("PASSWORD", "SECRET_MARKER_password it's quoted"),
            ("password", "SECRET_MARKER_lower"),
            ("DB_PASSWORD_FILE", "SECRET_MARKER_prefixed"),
            ("TOKEN", "SECRET_MARKER_token"),
            ("access_token", "SECRET_MARKER_access"),
            ("SECRET", "SECRET_MARKER_secret"),
            ("client_secret_id", "SECRET_MARKER_client"),
            ("API_KEY", "SECRET_MARKER_api_key"),
            ("my_api_key", "SECRET_MARKER_my_api"),
            ("APIKEY", "SECRET_MARKER_apikey"),
            ("XAPIKEYFILE", "SECRET_MARKER_xapikey"),
            ("EMPTY_PASSWORD", ""),
            ("FOO", "bar"),
            ("PAGER", "cat"),
        ] {
            alias.environment.insert(key.into(), value.into());
        }
        alias
    }

    const SENSITIVE_TEST_KEYS: [&str; 12] = [
        "PASSWORD",
        "password",
        "DB_PASSWORD_FILE",
        "TOKEN",
        "access_token",
        "SECRET",
        "client_secret_id",
        "API_KEY",
        "my_api_key",
        "APIKEY",
        "XAPIKEYFILE",
        "EMPTY_PASSWORD",
    ];

    #[test]
    fn generated_preview_masker_redacts_sensitive_bash_and_zsh_assignments() {
        let alias = mask_test_alias();
        let names = ManagedNameSet {
            current: Vec::new(),
            retired: Vec::new(),
        };
        for shell in [ShellKind::Bash, ShellKind::Zsh] {
            let rendered = if shell == ShellKind::Bash {
                crate::shells::bash::render(&alias, &names).unwrap()
            } else {
                crate::shells::zsh::render(&alias, &names).unwrap()
            };
            let content =
                format!("# Alias Manager\n# revision: 4\n{rendered}# file_checksum: abc123\n");
            assert!(content.contains("SECRET_MARKER_password"));
            let masked = mask_generated_environment(&content, &shell);
            assert!(
                !masked.contains("SECRET_MARKER"),
                "{shell:?} preview leaked a secret: {masked}"
            );
            for key in SENSITIVE_TEST_KEYS {
                assert!(
                    masked.contains(&format!("'{key}=***'")),
                    "{shell:?} did not mask {key}: {masked}"
                );
            }
            assert!(masked.contains("'FOO=bar'"), "{masked}");
            assert!(masked.contains("'PAGER=cat'"), "{masked}");
            // A fixed argument that looks like an assignment after the command
            // token is not an environment entry and stays untouched.
            assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");
            assert!(masked.contains("'cmd'"), "{masked}");
            assert!(masked.contains("'/tmp/work'"), "{masked}");
            assert!(masked.contains("# file_checksum: abc123\n"), "{masked}");
            assert!(
                masked.starts_with("# Alias Manager\n# revision: 4\n"),
                "{masked}"
            );
            assert!(
                masked.lines().count() == content.lines().count(),
                "{masked}"
            );
        }
    }

    #[test]
    fn generated_preview_masker_redacts_sensitive_powershell_assignments() {
        let alias = mask_test_alias();
        let names = ManagedNameSet {
            current: Vec::new(),
            retired: Vec::new(),
        };
        for shell in [ShellKind::PowerShell5, ShellKind::PowerShell7] {
            let rendered =
                crate::shells::powershell::render(&alias, shell.clone(), &names).unwrap();
            let content =
                format!("# Alias Manager\n# revision: 4\n{rendered}# file_checksum: abc123\n");
            assert!(content.contains("SECRET_MARKER_password"));
            let masked = mask_generated_environment(&content, &shell);
            assert!(
                !masked.contains("SECRET_MARKER"),
                "{shell:?} preview leaked a secret: {masked}"
            );
            for key in SENSITIVE_TEST_KEYS {
                assert!(
                    masked.contains(&format!(
                        "[Environment]::SetEnvironmentVariable('{key}', '***')"
                    )),
                    "{shell:?} did not mask {key}: {masked}"
                );
            }
            assert!(
                masked.contains("[Environment]::SetEnvironmentVariable('FOO', 'bar')"),
                "{masked}"
            );
            assert!(
                masked.contains("[Environment]::SetEnvironmentVariable('PAGER', 'cat')"),
                "{masked}"
            );
            // Restore and save lines never contain literal values and stay intact.
            assert!(
                masked.contains("[Environment]::SetEnvironmentVariable('PASSWORD', $__aliasmgr_environment['PASSWORD'])"),
                "{masked}"
            );
            assert!(
                masked.contains("$__aliasmgr_environment['PASSWORD'] = [Environment]::GetEnvironmentVariable('PASSWORD')"),
                "{masked}"
            );
            assert!(masked.contains("# file_checksum: abc123\n"), "{masked}");
            assert!(
                masked.lines().count() == content.lines().count(),
                "{masked}"
            );
        }
    }

    #[test]
    fn generated_preview_masker_handles_equals_in_keys_and_executable_paths() {
        let marker = "SENSITIVE_MARKER_EQUALS";
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-mask-equals-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let executable_path = root.join("a=b").join("cmd");
        fs::create_dir_all(executable_path.parent().unwrap()).unwrap();
        fs::write(&executable_path, b"stub").unwrap();
        let executable = executable_path.to_string_lossy().into_owned();
        let executable_token = quote_posix(&executable);
        let mut alias = AliasRecord {
            name: "eq".into(),
            executable,
            fixed_args: vec!["PASSWORD=literal-arg".into()],
            ..Default::default()
        };
        alias.environment.insert("FOO=TOKEN".into(), marker.into());
        alias.environment.insert("PASSWORD".into(), marker.into());
        alias.environment.insert("NORMAL".into(), "ok".into());
        let keys: Vec<String> = alias.environment.keys().cloned().collect();
        let commands = vec![alias.executable.clone()];
        let names = ManagedNameSet {
            current: Vec::new(),
            retired: Vec::new(),
        };

        for shell in [ShellKind::Bash, ShellKind::Zsh] {
            let rendered = if shell == ShellKind::Bash {
                crate::shells::bash::render(&alias, &names).unwrap()
            } else {
                crate::shells::zsh::render(&alias, &names).unwrap()
            };
            let content = format!(
                "# Alias Manager
{rendered}"
            );

            let masked =
                mask_generated_environment_with_context(&content, &shell, &keys, &commands);
            assert!(!masked.contains(marker), "{shell:?} leaked: {masked}");
            assert!(
                masked.contains("'FOO=TOKEN=***'"),
                "{shell:?} must preserve and mask the full '=' key: {masked}"
            );
            assert!(masked.contains("'PASSWORD=***'"), "{masked}");
            assert!(masked.contains("'NORMAL=ok'"), "{masked}");
            assert!(
                masked.contains(&executable_token),
                "{shell:?} executable path must stay intact: {masked}"
            );
            assert!(
                masked.contains("'PASSWORD=literal-arg'"),
                "{shell:?} fixed argument must not be masked after an '=' executable: {masked}"
            );

            // Without the key list the fallback stays conservative (no leak).
            let fallback_content =
                "demo() { ( command env 'FOO=TOKEN=LEAK_MARKER' 'NORMAL=ok' 'cmd' ); }
";
            let fallback = mask_generated_environment(fallback_content, &shell);
            assert!(!fallback.contains("LEAK_MARKER"), "{fallback}");
            assert!(fallback.contains("'NORMAL=ok'"), "{fallback}");
        }

        for shell in [ShellKind::PowerShell5, ShellKind::PowerShell7] {
            let rendered =
                crate::shells::powershell::render(&alias, shell.clone(), &names).unwrap();
            let content = format!(
                "# Alias Manager
{rendered}"
            );
            for masked in [
                mask_generated_environment(&content, &shell),
                mask_generated_environment_with_context(&content, &shell, &keys, &commands),
            ] {
                assert!(!masked.contains(marker), "{shell:?} leaked: {masked}");
                assert!(
                    masked.contains("[Environment]::SetEnvironmentVariable('FOO=TOKEN', '***')"),
                    "{shell:?} must mask the full '=' key: {masked}"
                );
                assert!(masked.contains("[Environment]::SetEnvironmentVariable('PASSWORD', '***')"));
                assert!(masked.contains("[Environment]::SetEnvironmentVariable('NORMAL', 'ok')"));
                assert!(masked.contains(&executable_token), "{masked}");
                assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");
            }
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn generated_preview_masker_key_aware_masks_stale_env_after_db_keys_change() {
        for shell in [ShellKind::Bash, ShellKind::Zsh] {
            // The database key set is a subset of the old file's keys (FOO was
            // removed): the unknown token must not end mask scanning.
            let content = "demo() { ( command env 'FOO=bar' 'PASSWORD=STALE_SECRET_1' 'cmd' ); }
";
            let masked = mask_generated_environment_with_context(
                content,
                &shell,
                &["PASSWORD".to_string()],
                &["cmd".to_string()],
            );
            assert!(!masked.contains("STALE_SECRET_1"), "{shell:?}: {masked}");
            assert!(masked.contains("'FOO=bar'"), "{masked}");
            assert!(masked.contains("'PASSWORD=***'"), "{masked}");
            assert!(masked.contains("'cmd'"), "{masked}");

            // First unknown token is itself sensitive; later sensitive tokens
            // in the same block are still masked.
            let content =
                "demo() { ( command env 'PASSWORD=STALE_SECRET_1' 'TOKEN=STALE_SECRET_2' 'cmd' ); }
";
            let masked = mask_generated_environment_with_context(
                content,
                &shell,
                &["NORMAL".to_string()],
                &["cmd".to_string()],
            );
            assert!(
                !masked.contains("STALE_SECRET_1") && !masked.contains("STALE_SECRET_2"),
                "{shell:?}: {masked}"
            );
            assert!(masked.contains("'PASSWORD=***'"), "{masked}");
            assert!(masked.contains("'TOKEN=***'"), "{masked}");

            // Stale keys followed by an '=' executable that is a known command
            // token: masking stops at the real boundary, keeping fixed args.
            let content = "demo() { ( command env 'FOO=bar' 'PASSWORD=STALE_SECRET' '/opt/a=b/cmd' 'PASSWORD=literal-arg' ); }
";
            let masked = mask_generated_environment_with_context(
                content,
                &shell,
                &["PASSWORD".to_string()],
                &["/opt/a=b/cmd".to_string()],
            );
            assert!(!masked.contains("STALE_SECRET"), "{shell:?}: {masked}");
            assert!(masked.contains("'PASSWORD=***'"), "{masked}");
            assert!(masked.contains("'/opt/a=b/cmd'"), "{masked}");
            assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");

            // The key-only wrapper stays leak-free on the same stale file, but
            // without executable tokens it cannot find the '=' command
            // boundary and conservatively masks the fixed argument too.
            let masked =
                mask_generated_environment_with_keys(content, &shell, &["PASSWORD".to_string()]);
            assert!(!masked.contains("STALE_SECRET"), "{shell:?}: {masked}");
            assert!(masked.contains("'PASSWORD=***'"), "{masked}");
            assert!(
                !masked.contains("'PASSWORD=literal-arg'"),
                "{shell:?} key-only wrapper must conservatively mask the fixed arg: {masked}"
            );
        }
    }

    #[test]
    fn generated_preview_masker_key_aware_preserves_sensitive_named_executables() {
        for shell in [ShellKind::Bash, ShellKind::Zsh] {
            for executable in [
                "C:/tools/token-cli/bin/app.exe",
                "password-manager",
                "C:/secret/app.exe",
            ] {
                let content = format!(
                    "demo() {{ ( command env 'FOO=bar' '{executable}' 'PASSWORD=literal-arg' ); }}
"
                );
                let masked = mask_generated_environment_with_context(
                    &content,
                    &shell,
                    &["FOO".to_string()],
                    &[executable.to_string()],
                );
                assert!(
                    masked.contains(&quote_posix(executable)),
                    "{shell:?} {executable}: {masked}"
                );
                assert!(masked.contains("'FOO=bar'"), "{masked}");
                assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");
                assert!(!masked.contains("'=***'"), "{masked}");

                // Without '=' in the executable, even the key-only wrapper
                // stops at the non-'=' command token and preserves both the
                // executable and the fixed argument.
                let masked =
                    mask_generated_environment_with_keys(&content, &shell, &["FOO".to_string()]);
                assert!(masked.contains(&quote_posix(executable)), "{masked}");
                assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");
                assert!(!masked.contains("'=***'"), "{masked}");
            }

            // Executable containing both '=' and a sensitive substring stays
            // intact when known, and never turns into '=***' otherwise.
            let executable = "C:/tools/token-cli/a=b/app.exe";
            let content = format!(
                "demo() {{ ( command env 'FOO=bar' '{executable}' 'PASSWORD=literal-arg' ); }}
"
            );
            let masked = mask_generated_environment_with_context(
                &content,
                &shell,
                &["FOO".to_string()],
                &[executable.to_string()],
            );
            assert!(
                masked.contains(&quote_posix(executable)),
                "{shell:?}: {masked}"
            );
            assert!(masked.contains("'PASSWORD=literal-arg'"), "{masked}");
            // The key-only wrapper has no executable token, so it falls back
            // to conservative masking after the '=' executable: it does not
            // emit '=***', but it does mask the later sensitive-looking fixed
            // argument (which is why GUI callers pass executable tokens).
            let fallback =
                mask_generated_environment_with_keys(&content, &shell, &["FOO".to_string()]);
            assert!(!fallback.contains("'=***'"), "{fallback}");
            assert!(!fallback.contains(&quote_posix(executable)), "{fallback}");
            assert!(
                fallback.contains("'C:/tools/token-cli/a=***'"),
                "{fallback}"
            );
            assert!(fallback.contains("'PASSWORD=***'"), "{fallback}");
            assert!(
                !fallback.contains("'PASSWORD=literal-arg'"),
                "key-only wrapper conservatively masks fixed args after an '=' executable: {fallback}"
            );
        }
    }

    #[test]
    fn generated_preview_masker_is_identity_for_content_without_assignments() {
        for content in [
            "",
            "# Alias Manager\n# revision: 1\n",
            "gs() { command 'git' 'status' \"$@\"; }\n",
            "command env 'FOO=bar' 'cmd'\n",
            "command env 'MODE=fast' 'cmd'\n",
        ] {
            for shell in [
                ShellKind::Bash,
                ShellKind::Zsh,
                ShellKind::PowerShell5,
                ShellKind::PowerShell7,
            ] {
                assert_eq!(mask_generated_environment(content, &shell), content);
            }
        }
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
    // Dedupe preserving order: a re-created alias can appear in both the
    // current set and the retired tombstone list.
    let mut seen = std::collections::BTreeSet::new();
    names
        .current
        .iter()
        .chain(names.retired.iter())
        .filter(|name| seen.insert((*name).clone()))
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
        && alias
            .working_directory
            .as_deref()
            .and_then(crate::validation::rendered_working_directory)
            .is_none()
        && alias.environment.is_empty()
        && alias.target_type != crate::model::TargetType::ChangeDirectory
        && !alias
            .executable
            .chars()
            .any(|c| c.is_whitespace() || "'\"$;&|<>".contains(c))
}
