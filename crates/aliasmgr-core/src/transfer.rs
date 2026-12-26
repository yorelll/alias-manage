use crate::fsutil::write_atomic_with_mode;
use crate::{
    error::AliasError,
    model::{contains_powershell, record_checksum, AliasRecord, PathMode, ShellKind, TargetType},
    validation::validate_alias,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};
use uuid::Uuid;

pub const FORMAT_VERSION: u32 = 1;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFile {
    pub format_version: u32,
    pub exported_at: String,
    pub exported_by_version: String,
    pub aliases: Vec<AliasRecord>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictStrategy {
    Skip,
    Overwrite,
    Rename,
    Ask,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
    pub unsupported: Vec<String>,
    #[serde(skip)]
    pub accepted_records: Vec<AliasRecord>,
}
impl ImportReport {
    pub fn into_public(self) -> Self {
        Self {
            accepted_records: Vec::new(),
            ..self
        }
    }
}

/// Environment keys matching any of these substrings (case-insensitive) are
/// treated as secrets: never exported, never imported, never logged.
const SENSITIVE_ENVIRONMENT_PARTS: [&str; 5] = ["PASSWORD", "TOKEN", "SECRET", "API_KEY", "APIKEY"];

/// Replacement shown instead of a sensitive environment value in display
/// output (CLI `get`, GUI detail rows and generated previews). It never
/// encodes the original value's length or characters.
pub const SENSITIVE_ENVIRONMENT_MASK: &str = "***";

fn empty_report() -> ImportReport {
    ImportReport {
        imported: vec![],
        skipped: vec![],
        warnings: vec![],
        unsupported: vec![],
        accepted_records: vec![],
    }
}

/// True when an environment key name denotes a secret. Matching is a
/// case-insensitive substring search, so `DB_PASSWORD`, `api_key` and
/// `APIKEY_FILE` are all treated as sensitive. The same rule is shared by
/// export/import filtering and the display mask used by `get` and previews.
pub fn is_sensitive_environment_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    SENSITIVE_ENVIRONMENT_PARTS
        .iter()
        .any(|part| upper.contains(part))
}

/// Clones an environment map for display output, replacing every sensitive
/// value with [`SENSITIVE_ENVIRONMENT_MASK`] while preserving keys, ordering
/// and non-sensitive values. Shared by CLI rows/`get` and GUI previews so every
/// display surface uses the same sensitive-key rule.
pub fn redacted_environment_for_display(
    environment: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    environment
        .iter()
        .map(|(key, value)| {
            let displayed = if is_sensitive_environment_key(key) {
                SENSITIVE_ENVIRONMENT_MASK.to_string()
            } else {
                value.clone()
            };
            (key.clone(), displayed)
        })
        .collect()
}

/// Clones `alias` for display output, replacing every sensitive environment
/// value with [`SENSITIVE_ENVIRONMENT_MASK`] while leaving non-sensitive
/// entries, key order and every other field untouched. The stored record and
/// its checksum are never modified; this is a presentation-only copy.
pub fn redacted_for_display(alias: &AliasRecord) -> AliasRecord {
    let mut redacted = alias.clone();
    redacted.environment = redacted_environment_for_display(&alias.environment);
    redacted
}

/// Warnings echo names and environment keys into terminals and logs. Control
/// characters (ANSI escapes, newlines) are stripped and the display is capped,
/// so a crafted import file cannot inject terminal sequences or split lines.
const MAX_WARNING_NAME_CHARS: usize = 128;

fn sanitized_name(name: &str) -> String {
    let filtered: Vec<char> = name
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let mut cleaned: String = filtered.iter().take(MAX_WARNING_NAME_CHARS).collect();
    if cleaned.is_empty() {
        cleaned.push_str("<unnamed>");
    }
    if filtered.len() > MAX_WARNING_NAME_CHARS {
        cleaned.push('…');
    }
    cleaned
}

fn filter_sensitive_environment(
    environment: &mut BTreeMap<String, String>,
    warnings: &mut Vec<String>,
) {
    let keys: Vec<_> = environment
        .keys()
        .filter(|key| is_sensitive_environment_key(key))
        .cloned()
        .collect();
    for key in keys {
        environment.remove(&key);
        warnings.push(format!(
            "sensitive environment variable omitted: {}",
            sanitized_name(&key)
        ));
    }
}

/// Exported records must never carry secrets. Removing a key changes the
/// record, so the checksum is recomputed before the record leaves the process.
fn sanitized_for_export(aliases: &[AliasRecord]) -> Result<Vec<AliasRecord>, AliasError> {
    aliases
        .iter()
        .cloned()
        .map(|mut alias| {
            alias
                .environment
                .retain(|key, _| !is_sensitive_environment_key(key));
            alias.record_checksum = record_checksum(&alias)?;
            Ok(alias)
        })
        .collect()
}

pub fn export_toml(path: &Path, aliases: &[AliasRecord]) -> Result<(), AliasError> {
    let file = ExportFile {
        format_version: FORMAT_VERSION,
        exported_at: Utc::now().to_rfc3339(),
        exported_by_version: env!("CARGO_PKG_VERSION").into(),
        aliases: sanitized_for_export(aliases)?,
    };
    write_atomic_with_mode(
        path,
        &toml::to_string_pretty(&file).map_err(|error| AliasError::Config(error.to_string()))?,
        0o666,
    )?;
    Ok(())
}
pub fn read_toml(path: &Path) -> Result<Vec<AliasRecord>, AliasError> {
    read_toml_str(&fs::read_to_string(path)?)
}
/// Parses an in-memory TOML export. Accepts either the `ExportFile` envelope
/// or a bare array of records, like `read_json_str`, and honours the same
/// `FORMAT_VERSION` gate as the file reader.
///
/// Parse errors are deliberately generic: `toml::de::Error` renders the
/// offending source line, which would echo secret values from a malformed
/// import straight into the UI.
pub fn read_toml_str(content: &str) -> Result<Vec<AliasRecord>, AliasError> {
    if let Ok(file) = toml::from_str::<ExportFile>(content) {
        return export_file_records(file);
    }
    toml::from_str::<Vec<AliasRecord>>(content)
        .map_err(|_| AliasError::Config("invalid TOML export".into()))
}
pub fn import_toml(
    path: &Path,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
) -> Result<ImportReport, AliasError> {
    import_records(read_toml(path)?, existing, strategy).map(|report| report.into_public())
}

pub fn export_json(path: &Path, aliases: &[AliasRecord]) -> Result<(), AliasError> {
    let file = ExportFile {
        format_version: FORMAT_VERSION,
        exported_at: Utc::now().to_rfc3339(),
        exported_by_version: env!("CARGO_PKG_VERSION").into(),
        aliases: sanitized_for_export(aliases)?,
    };
    write_atomic_with_mode(path, &serde_json::to_string_pretty(&file)?, 0o666)?;
    Ok(())
}
pub fn read_json(path: &Path) -> Result<Vec<AliasRecord>, AliasError> {
    read_json_str(&fs::read_to_string(path)?)
}
/// Parses an in-memory JSON export. Accepts either the `ExportFile` envelope
/// or a bare array of records (the GUI's manual sample uses a bare array) and
/// honours the same `FORMAT_VERSION` gate as the file reader.
pub fn read_json_str(content: &str) -> Result<Vec<AliasRecord>, AliasError> {
    if let Ok(file) = serde_json::from_str::<ExportFile>(content) {
        return export_file_records(file);
    }
    Ok(serde_json::from_str::<Vec<AliasRecord>>(content)?)
}

/// Shared `FORMAT_VERSION` gate for both file and in-memory readers.
fn export_file_records(file: ExportFile) -> Result<Vec<AliasRecord>, AliasError> {
    if file.format_version != FORMAT_VERSION {
        return Err(AliasError::Config(format!(
            "unsupported format_version: {}",
            file.format_version
        )));
    }
    Ok(file.aliases)
}
pub fn import_json(
    path: &Path,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
) -> Result<ImportReport, AliasError> {
    import_records(read_json(path)?, existing, strategy).map(|report| report.into_public())
}

/// Mirrors the storage-level conflict rule: an exact name always conflicts, and
/// incoming PowerShell aliases additionally conflict with existing PowerShell
/// aliases whose name differs only by case. Folding uses `str::to_lowercase`,
/// exactly like the `name_folded` column, so non-ASCII names agree with storage.
/// True when an incoming PowerShell record folds to the name of a different
/// existing PowerShell record. `excluding` lets an exact-name overwrite ignore
/// its own row while still detecting a second case-fold conflict.
///
/// This is public so front ends can mirror the core import decision in a
/// preview instead of reimplementing it.
pub fn powershell_casefold_conflict(
    name: &str,
    shells: &[ShellKind],
    existing: &BTreeMap<String, AliasRecord>,
    excluding: Option<Uuid>,
) -> bool {
    if !contains_powershell(shells) {
        return false;
    }
    let folded = name.to_lowercase();
    existing.values().any(|record| {
        Some(record.id) != excluding
            && record.name != name
            && record.name.to_lowercase() == folded
            && contains_powershell(&record.shells)
    })
}

fn conflicts_with_existing(
    name: &str,
    powershell: bool,
    existing: &BTreeMap<String, AliasRecord>,
) -> bool {
    if existing.contains_key(name) {
        return true;
    }
    if !powershell {
        return false;
    }
    let folded = name.to_lowercase();
    existing.values().any(|record| {
        record.name != name
            && record.name.to_lowercase() == folded
            && contains_powershell(&record.shells)
    })
}

fn conflicts_within_file(name: &str, powershell: bool, accepted: &[AliasRecord]) -> bool {
    if accepted.iter().any(|record| record.name == name) {
        return true;
    }
    if !powershell {
        return false;
    }
    let folded = name.to_lowercase();
    accepted
        .iter()
        .any(|record| record.name.to_lowercase() == folded && contains_powershell(&record.shells))
}

/// Returns the target when it is an absolute path for another platform's
/// filesystem (Windows drive or UNC path on a non-Windows host).
fn incompatible_platform_target(executable: &str) -> Option<&str> {
    if cfg!(windows) {
        return None;
    }
    let trimmed = executable.trim();
    let bytes = trimmed.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    let unc = trimmed.starts_with("\\\\");
    (drive || unc).then_some(trimmed)
}

pub fn import_records(
    aliases: Vec<AliasRecord>,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
) -> Result<ImportReport, AliasError> {
    import_records_with_policy(aliases, existing, strategy, false)
}

/// Import evaluation with the shared `runtime.allow_relative_paths` switch.
/// Relative working directories are normalized to absolute ones when `~` is
/// expandable; otherwise they are skipped with an explicit warning unless the
/// policy allows them. Stores the normalized (trimmed/expanded) path.
pub fn import_records_with_policy(
    mut aliases: Vec<AliasRecord>,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
    allow_relative_paths: bool,
) -> Result<ImportReport, AliasError> {
    let mut report = empty_report();
    let mut accepted: Vec<AliasRecord> = Vec::new();
    for mut alias in aliases.drain(..) {
        if alias.advanced_shell_mode || alias.target_type == TargetType::RawShellCommand {
            report.unsupported.push(alias.name);
            continue;
        }
        filter_sensitive_environment(&mut alias.environment, &mut report.warnings);
        if alias.path_mode == PathMode::RelativeToWorkingDirectory {
            report.warnings.push(format!(
                "relative path requires a selected base directory: {}",
                sanitized_name(&alias.name)
            ));
            report.skipped.push(alias.name);
            continue;
        }
        // A Windows drive/UNC target cannot run on a POSIX host (the generated
        // shell wrapper would fail validation at sync time and break every
        // shell in the batch). Skip it up front with an explicit reason.
        if let Some(target) = incompatible_platform_target(&alias.executable) {
            report.warnings.push(format!(
                "target path cannot run on this platform: {} ({})",
                sanitized_name(&alias.name),
                sanitized_name(target)
            ));
            report.skipped.push(alias.name);
            continue;
        }
        if let Err(error) =
            crate::validation::normalize_alias_working_directory(&mut alias, allow_relative_paths)
        {
            let detail = error.to_string();
            if detail.contains("allow_relative_paths") {
                report.warnings.push(format!(
                    "relative working directory requires allow_relative_paths: {}",
                    sanitized_name(&alias.name)
                ));
            } else {
                report.warnings.push(format!(
                    "invalid alias rejected: {} ({detail})",
                    sanitized_name(&alias.name)
                ));
            }
            report.skipped.push(alias.name);
            continue;
        }
        let powershell = contains_powershell(&alias.shells);
        if conflicts_with_existing(&alias.name, powershell, existing) {
            match strategy {
                ConflictStrategy::Skip | ConflictStrategy::Ask => {
                    report.warnings.push(format!(
                        "name conflict skipped: {}",
                        sanitized_name(&alias.name)
                    ));
                    report.skipped.push(alias.name);
                    continue;
                }
                ConflictStrategy::Rename => {
                    let original = alias.name.clone();
                    let mut candidate = format!("{original}_imported");
                    while conflicts_with_existing(&candidate, powershell, existing)
                        || conflicts_within_file(&candidate, powershell, &accepted)
                    {
                        candidate.push_str("_imported");
                    }
                    alias.name = candidate;
                    report.warnings.push(format!(
                        "renamed due to name conflict: {} -> {}",
                        sanitized_name(&original),
                        sanitized_name(&alias.name)
                    ));
                }
                ConflictStrategy::Overwrite => {}
            }
        }
        if conflicts_within_file(&alias.name, powershell, &accepted) {
            report.warnings.push(format!(
                "name conflict skipped: {}",
                sanitized_name(&alias.name)
            ));
            report.skipped.push(alias.name);
            continue;
        }
        // Imports must satisfy the same rules as `add`/`create`; otherwise a
        // file could persist names the CLI itself rejects (invalid characters
        // or PowerShell-reserved names). Normalize restriction paths first so
        // surrounding whitespace is never persisted. The warning carries only
        // the error text, never environment values.
        crate::model::normalize_restriction(&mut alias.restriction);
        if let Err(error) = validate_alias(&alias) {
            let cross_platform = alias.restriction.is_some()
                && matches!(
                    &error,
                    AliasError::InvalidAliasRecord(message) if message.contains("absolute path for this platform")
                );
            let reason = if cross_platform {
                format!(
                    "restriction path is not absolute on this platform; records with cross-platform restriction paths are skipped wholesale ({error})"
                )
            } else {
                error.to_string()
            };
            report.warnings.push(format!(
                "invalid alias rejected: {} ({reason})",
                sanitized_name(&alias.name)
            ));
            report.skipped.push(alias.name);
            continue;
        }
        alias.id = Uuid::new_v4();
        alias.record_checksum = record_checksum(&alias)?;
        report.imported.push(alias.name.clone());
        accepted.push(alias);
    }
    report.accepted_records = accepted;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AliasRecord;
    #[test]
    fn export_import_preserves_fields_and_filters_sensitive_values() {
        let root =
            std::env::temp_dir().join(format!("aliasmgr-transfer-{}.json", std::process::id()));
        let mut alias = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "secret".into());
        alias.environment.insert("MODE".into(), "test".into());
        export_json(&root, &[alias.clone()]).unwrap();
        let report = import_json(&root, &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(report.imported, vec!["gs"]);
        assert!(report.warnings.is_empty());
        let _ = fs::remove_file(root);
    }
    #[test]
    fn toml_round_trip_uses_same_metadata_and_conflicts() {
        let root =
            std::env::temp_dir().join(format!("aliasmgr-transfer-{}.toml", std::process::id()));
        let alias = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        };
        export_toml(&root, std::slice::from_ref(&alias)).unwrap();
        let mut existing = BTreeMap::new();
        existing.insert("gs".into(), alias);
        let report = import_toml(&root, &existing, ConflictStrategy::Skip).unwrap();
        assert_eq!(report.skipped, vec!["gs"]);
        let _ = fs::remove_file(root);
    }
    #[test]
    fn rejects_unknown_or_missing_format_version() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-transfer-invalid-{}.json",
            std::process::id()
        ));
        fs::write(&root, "{\"aliases\":[]}").unwrap();
        assert!(import_json(&root, &BTreeMap::new(), ConflictStrategy::Ask).is_err());
        let _ = fs::remove_file(root);
    }

    #[test]
    fn string_readers_accept_in_memory_exports_and_honour_format_version() {
        let file = ExportFile {
            format_version: FORMAT_VERSION,
            exported_at: "2026-11-01T00:00:00Z".into(),
            exported_by_version: "0.1.0".into(),
            aliases: vec![AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                ..Default::default()
            }],
        };
        let json = serde_json::to_string(&file).unwrap();
        let toml_text = toml::to_string_pretty(&file).unwrap();
        assert_eq!(read_json_str(&json).unwrap()[0].name, "gs");
        assert_eq!(read_toml_str(&toml_text).unwrap()[0].name, "gs");

        let unsupported = ExportFile {
            format_version: FORMAT_VERSION + 1,
            ..file
        };
        assert!(read_json_str(&serde_json::to_string(&unsupported).unwrap()).is_err());
        assert!(read_toml_str(&toml::to_string_pretty(&unsupported).unwrap()).is_err());

        // The GUI's manual sample is a bare array of records, not an envelope.
        let bare = serde_json::to_string(&vec![AliasRecord {
            name: "bare".into(),
            executable: "git".into(),
            ..Default::default()
        }])
        .unwrap();
        assert_eq!(read_json_str(&bare).unwrap()[0].name, "bare");
    }

    #[test]
    fn malformed_toml_errors_do_not_echo_source_lines() {
        let content = "aliases = [\n  secret TOKEN=super-secret\n";
        let error = read_toml_str(content).unwrap_err().to_string();
        assert!(!error.contains("secret"), "error leaked source: {error}");
        assert!(!error.contains("TOKEN"), "error leaked key: {error}");
        assert!(error.contains("invalid TOML export"));
    }

    #[test]
    fn conflict_skips_emit_sanitized_warnings() {
        let existing_alias = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let existing = BTreeMap::from([("gs".to_string(), existing_alias)]);
        for strategy in [ConflictStrategy::Ask, ConflictStrategy::Skip] {
            let report = import_records(
                vec![AliasRecord {
                    name: "gs".into(),
                    executable: "git".into(),
                    ..Default::default()
                }],
                &existing,
                strategy,
            )
            .unwrap();
            assert_eq!(report.skipped, vec!["gs"]);
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning == "name conflict skipped: gs"),
                "missing conflict warning: {:?}",
                report.warnings
            );
        }

        let name = "evil\u{1b}name".to_string();
        let existing = BTreeMap::from([(
            name.clone(),
            AliasRecord {
                name: name.clone(),
                executable: "tool".into(),
                ..Default::default()
            },
        )]);
        let report = import_records(
            vec![AliasRecord {
                name,
                executable: "tool".into(),
                ..Default::default()
            }],
            &existing,
            ConflictStrategy::Ask,
        )
        .unwrap();
        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("name conflict skipped"))
            .expect("conflict must emit a warning");
        assert!(
            !warning.chars().any(char::is_control),
            "conflict warning contains control characters: {warning:?}"
        );
        assert!(warning.contains("evilname"));
    }

    fn unique_path(label: &str, extension: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "aliasmgr-transfer-{label}-{}-{}.{extension}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ))
    }

    fn alias_with_secret(name: &str) -> AliasRecord {
        let mut alias = AliasRecord {
            name: name.into(),
            executable: "git".into(),
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "secret".into());
        alias.environment.insert("MODE".into(), "test".into());
        alias
    }

    #[test]
    fn display_redaction_masks_every_sensitive_key_spelling_only() {
        let marker = "SENSITIVE_MARKER_REDACT";
        let mut alias = AliasRecord {
            name: "x05".into(),
            executable: "cmd".into(),
            ..Default::default()
        };
        for key in [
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
            "FOO",
            "MYTOKENIZER_MODE",
        ] {
            alias.environment.insert(key.into(), marker.into());
        }
        alias.environment.insert("FOO".into(), "bar".into());
        alias
            .environment
            .insert("EMPTY_SECRET".into(), String::new());

        let redacted = redacted_for_display(&alias);
        let debug = format!("{redacted:?}");
        assert!(!debug.contains(marker), "{debug}");
        for key in [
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
            "MYTOKENIZER_MODE",
        ] {
            assert_eq!(
                redacted.environment.get(key).map(String::as_str),
                Some(SENSITIVE_ENVIRONMENT_MASK),
                "{key} must be masked"
            );
        }
        assert_eq!(
            redacted.environment.get("EMPTY_SECRET").map(String::as_str),
            Some(SENSITIVE_ENVIRONMENT_MASK),
            "even an empty sensitive value is replaced with the mask"
        );
        assert_eq!(
            redacted.environment.get("FOO").map(String::as_str),
            Some("bar"),
            "non-sensitive values stay readable"
        );
        assert!(debug.contains("\"FOO\": \"bar\""), "{debug}");
        // The stored record is untouched by the presentation copy.
        assert_eq!(
            alias.environment.get("PASSWORD").map(String::as_str),
            Some(marker)
        );
        assert_eq!(redacted.record_checksum, alias.record_checksum);
        assert_eq!(redacted.revision, alias.revision);
        assert_eq!(
            redacted.environment.keys().collect::<Vec<_>>(),
            alias.environment.keys().collect::<Vec<_>>(),
            "key order and the full key set stay stable"
        );
    }

    #[test]
    fn exports_never_contain_sensitive_environment_values_and_stay_importable() {
        let json = unique_path("sanitize", "json");
        let toml_path = unique_path("sanitize", "toml");
        let alias = alias_with_secret("gs");
        export_json(&json, std::slice::from_ref(&alias)).unwrap();
        export_toml(&toml_path, std::slice::from_ref(&alias)).unwrap();
        for path in [&json, &toml_path] {
            let text = fs::read_to_string(path).unwrap();
            assert!(
                !text.contains("secret"),
                "{} leaked a sensitive value",
                path.display()
            );
            assert!(
                !text.to_ascii_uppercase().contains("TOKEN"),
                "{} leaked a sensitive key",
                path.display()
            );
            assert!(text.contains("MODE"));
        }
        for records in [read_json(&json).unwrap(), read_toml(&toml_path).unwrap()] {
            assert_eq!(
                records[0].record_checksum,
                record_checksum(&records[0]).unwrap()
            );
            let report = import_records(records, &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
            assert_eq!(report.imported, vec!["gs"]);
            assert_eq!(
                report.accepted_records[0]
                    .environment
                    .get("MODE")
                    .map(String::as_str),
                Some("test")
            );
            assert!(!report.accepted_records[0].environment.contains_key("TOKEN"));
        }
        let _ = fs::remove_file(json);
        let _ = fs::remove_file(toml_path);
    }

    #[test]
    fn ask_strategy_skips_powershell_case_fold_conflicts_for_preview_and_confirm() {
        let database = crate::storage::Database::open_in_memory().unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "Foo".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::PowerShell5],
                ..Default::default()
            })
            .unwrap();
        let existing: BTreeMap<_, _> = database
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| (alias.name.clone(), alias))
            .collect();
        let incoming = AliasRecord {
            name: "foo".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        };
        let preview =
            import_records(vec![incoming.clone()], &existing, ConflictStrategy::Ask).unwrap();
        assert!(preview.imported.is_empty());
        assert_eq!(preview.skipped, vec!["foo"]);
        assert!(preview.accepted_records.is_empty());
        let confirmed = import_records(vec![incoming], &existing, ConflictStrategy::Ask).unwrap();
        assert_eq!(confirmed.skipped, vec!["foo"]);
        database
            .insert_aliases_atomic(&confirmed.accepted_records)
            .unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
    }

    #[test]
    fn non_ascii_case_fold_conflicts_are_skipped_in_preview_and_confirm() {
        let database = crate::storage::Database::open_in_memory().unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "Ä".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::PowerShell5],
                ..Default::default()
            })
            .unwrap();
        let existing: BTreeMap<_, _> = database
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| (alias.name.clone(), alias))
            .collect();
        let incoming = AliasRecord {
            name: "ä".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        };
        let preview =
            import_records(vec![incoming.clone()], &existing, ConflictStrategy::Ask).unwrap();
        assert!(preview.imported.is_empty());
        assert_eq!(preview.skipped, vec!["ä"]);
        let confirmed = import_records(vec![incoming], &existing, ConflictStrategy::Ask).unwrap();
        assert_eq!(confirmed.skipped, vec!["ä"]);
        assert!(confirmed.accepted_records.is_empty());
        database
            .insert_aliases_atomic(&confirmed.accepted_records)
            .unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
    }

    #[test]
    fn rename_strategy_appends_suffix_to_case_fold_conflicts() {
        let existing_alias = AliasRecord {
            name: "Foo".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        };
        let existing = BTreeMap::from([("Foo".to_string(), existing_alias)]);
        let incoming = AliasRecord {
            name: "foo".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        };
        let report = import_records(vec![incoming], &existing, ConflictStrategy::Rename).unwrap();
        assert_eq!(report.imported, vec!["foo_imported"]);
        assert_eq!(
            report.accepted_records[0].record_checksum,
            record_checksum(&report.accepted_records[0]).unwrap()
        );
    }

    #[test]
    fn powershell_case_fold_duplicates_within_one_import_file_are_skipped() {
        let first = AliasRecord {
            name: "Build".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell7],
            ..Default::default()
        };
        let second = AliasRecord {
            name: "build".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::PowerShell7],
            ..Default::default()
        };
        let report = import_records(
            vec![first, second],
            &BTreeMap::new(),
            ConflictStrategy::Rename,
        )
        .unwrap();
        assert_eq!(report.imported, vec!["Build"]);
        assert_eq!(report.skipped, vec!["build"]);
    }

    #[test]
    fn pure_bash_case_variants_still_import_together() {
        let first = AliasRecord {
            name: "CM".into(),
            executable: "tool".into(),
            ..Default::default()
        };
        let second = AliasRecord {
            name: "cm".into(),
            executable: "tool".into(),
            ..Default::default()
        };
        let report =
            import_records(vec![first, second], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(report.imported, vec!["CM", "cm"]);
        assert!(report.skipped.is_empty());
    }

    #[test]
    fn invalid_names_are_skipped_with_a_warning_and_never_accepted() {
        let invalid = AliasRecord {
            name: "1badname".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let valid = AliasRecord {
            name: "good".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let report = import_records(
            vec![invalid, valid],
            &BTreeMap::new(),
            ConflictStrategy::Ask,
        )
        .unwrap();
        assert_eq!(report.imported, vec!["good"]);
        assert_eq!(report.skipped, vec!["1badname"]);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("1badname"));
        assert!(report.warnings[0].contains("invalid alias name"));
        assert_eq!(report.accepted_records.len(), 1);
        assert_eq!(report.accepted_records[0].name, "good");

        let database = crate::storage::Database::open_in_memory().unwrap();
        database
            .insert_aliases_atomic(&report.accepted_records)
            .unwrap();
        let names: Vec<_> = database
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| alias.name)
            .collect();
        assert_eq!(names, vec!["good"]);
    }

    #[test]
    fn powershell_reserved_names_are_skipped_on_import() {
        let reserved = AliasRecord {
            name: "ls".into(),
            executable: "Get-ChildItem".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        };
        let report = import_records(
            vec![reserved.clone()],
            &BTreeMap::new(),
            ConflictStrategy::Ask,
        )
        .unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.skipped, vec!["ls"]);
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("name is reserved"));
        assert!(report.accepted_records.is_empty());

        // Preview and confirm run the same evaluation and agree.
        let confirmed =
            import_records(vec![reserved], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(confirmed.skipped, vec!["ls"]);
        assert!(confirmed.accepted_records.is_empty());
    }

    #[test]
    fn import_warnings_strip_control_characters_and_cap_displayed_names() {
        let control = AliasRecord {
            name: "bad\u{1b}[31mname".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let long_name = "a".repeat(200);
        let long = AliasRecord {
            name: long_name.clone(),
            executable: "git".into(),
            ..Default::default()
        };
        let relative = AliasRecord {
            name: "re\u{1b}l".into(),
            executable: "git".into(),
            path_mode: PathMode::RelativeToWorkingDirectory,
            ..Default::default()
        };
        let report = import_records(
            vec![control, long, relative],
            &BTreeMap::new(),
            ConflictStrategy::Ask,
        )
        .unwrap();
        assert_eq!(report.skipped.len(), 3);
        for warning in &report.warnings {
            assert!(
                !warning.chars().any(char::is_control),
                "warning contains control characters: {warning:?}"
            );
        }
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("bad[31mname")));
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("relative path") && warning.contains("rel")));
        assert!(report
            .warnings
            .iter()
            .all(|warning| !warning.contains(&long_name)));
    }

    #[test]
    fn rename_warnings_strip_control_characters() {
        let name = "evil\u{1b}name".to_string();
        let existing = BTreeMap::from([(
            name.clone(),
            AliasRecord {
                name: name.clone(),
                executable: "tool".into(),
                ..Default::default()
            },
        )]);
        let incoming = AliasRecord {
            name,
            executable: "tool".into(),
            ..Default::default()
        };
        let report = import_records(vec![incoming], &existing, ConflictStrategy::Rename).unwrap();
        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("renamed"))
            .expect("rename must emit a warning");
        assert!(
            !warning.chars().any(char::is_control),
            "rename warning contains control characters: {warning:?}"
        );
        assert!(warning.contains("evilname"));
    }

    #[test]
    fn export_import_preserves_description_tags_shells_and_restriction() {
        let restriction = crate::model::PathRestriction {
            mode: crate::model::RestrictionMode::Whitelist,
            paths: vec![std::env::temp_dir().to_string_lossy().into_owned()],
        };
        let alias = AliasRecord {
            name: "deploy".into(),
            description: "Deploy the app".into(),
            executable: "deploy".into(),
            tags: vec!["ops".into(), "prod".into()],
            shells: vec![
                ShellKind::Bash,
                ShellKind::Zsh,
                ShellKind::PowerShell5,
                ShellKind::PowerShell7,
            ],
            restriction: Some(restriction.clone()),
            ..Default::default()
        };
        for extension in ["json", "toml"] {
            let path = unique_path("full-fields", extension);
            let records = if extension == "json" {
                export_json(&path, std::slice::from_ref(&alias)).unwrap();
                read_json(&path).unwrap()
            } else {
                export_toml(&path, std::slice::from_ref(&alias)).unwrap();
                read_toml(&path).unwrap()
            };
            let report = import_records(records, &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
            assert_eq!(report.imported, vec!["deploy"], "{extension}");
            let database = crate::storage::Database::open_in_memory().unwrap();
            database
                .insert_aliases_atomic(&report.accepted_records)
                .unwrap();
            let stored = database.get_alias_by_name("deploy").unwrap().unwrap();
            assert_eq!(stored.description, "Deploy the app", "{extension}");
            assert_eq!(stored.tags, vec!["ops", "prod"], "{extension}");
            assert_eq!(stored.shells, alias.shells, "{extension}");
            assert_eq!(stored.restriction, Some(restriction.clone()), "{extension}");
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn old_format_json_without_restriction_still_imports() {
        let alias = AliasRecord {
            name: "old".into(),
            executable: "git".into(),
            tags: vec!["legacy".into()],
            ..Default::default()
        };
        // `None` is skipped during serialization, matching pre-restriction files.
        assert!(!serde_json::to_string(&alias)
            .unwrap()
            .contains("restriction"));
        let mut value = serde_json::to_value(&alias).unwrap();
        value.as_object_mut().unwrap().remove("restriction");
        let content = serde_json::json!({
            "format_version": FORMAT_VERSION,
            "exported_at": "2025-01-01T00:00:00Z",
            "exported_by_version": "0.0.1",
            "aliases": [value],
        })
        .to_string();
        let records = read_json_str(&content).unwrap();
        assert_eq!(records[0].restriction, None);
        assert_eq!(records[0].tags, vec!["legacy"]);
        let report = import_records(records, &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(report.imported, vec!["old"]);
        assert_eq!(report.accepted_records[0].restriction, None);
    }

    #[test]
    fn import_normalizes_untrimmed_restriction_paths_before_persisting() {
        let base = std::env::temp_dir().join("aliasmgr-normalized-restriction");
        let path = base.to_string_lossy().into_owned();
        let alias = AliasRecord {
            name: "trimmed".into(),
            executable: "rm".into(),
            restriction: Some(crate::model::PathRestriction {
                mode: crate::model::RestrictionMode::Whitelist,
                paths: vec![format!("  {path}  "), "".into(), path.clone()],
            }),
            ..Default::default()
        };
        let report = import_records(vec![alias], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(report.imported, vec!["trimmed"]);
        let accepted = &report.accepted_records[0];
        assert_eq!(
            accepted.restriction.as_ref().unwrap().paths,
            vec![path.clone()]
        );

        let database = crate::storage::Database::open_in_memory().unwrap();
        database
            .insert_aliases_atomic(&report.accepted_records)
            .unwrap();
        let stored = database.get_alias_by_name("trimmed").unwrap().unwrap();
        assert_eq!(
            stored.restriction.as_ref().unwrap().paths,
            vec![path.clone()]
        );
        let text = crate::shells::bash::render(
            &stored,
            &crate::model::ManagedNameSet {
                current: vec![],
                retired: vec![],
            },
        )
        .unwrap();
        assert!(text.contains(&format!("builtin cd -- '{path}'")), "{text}");
        assert!(!text.contains("builtin cd -- '  "), "{text}");
    }

    #[test]
    fn cross_platform_restriction_paths_skip_the_whole_record() {
        let foreign = if cfg!(windows) {
            "/srv/project"
        } else {
            r"C:\srv\project"
        };
        let alias = AliasRecord {
            name: "foreign".into(),
            executable: "rm".into(),
            restriction: Some(crate::model::PathRestriction {
                mode: crate::model::RestrictionMode::Blacklist,
                paths: vec![foreign.into()],
            }),
            ..Default::default()
        };
        let report = import_records(vec![alias], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.skipped, vec!["foreign"]);
        assert!(report.accepted_records.is_empty());
        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("invalid alias rejected"))
            .expect("cross-platform restriction must warn");
        assert!(warning.contains("cross-platform"), "{warning}");
        assert!(
            warning.contains("not absolute on this platform"),
            "{warning}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn windows_target_paths_are_skipped_with_a_platform_warning() {
        let windows_alias = AliasRecord {
            name: "edge-windows-path".into(),
            executable: r"C:\Tools\app.exe".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        let report =
            import_records(vec![windows_alias], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.skipped, vec!["edge-windows-path".to_string()]);
        assert!(report.accepted_records.is_empty());
        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("target path cannot run on this platform"))
            .unwrap_or_else(|| panic!("missing platform warning: {:?}", report.warnings));
        assert!(warning.contains("edge-windows-path"), "{warning}");
        assert!(warning.contains(r"C:\Tools\app.exe"), "{warning}");

        // POSIX targets still import normally on POSIX hosts.
        let posix_alias = AliasRecord {
            name: "posix-ok".into(),
            executable: "/usr/bin/env".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        let report =
            import_records(vec![posix_alias], &BTreeMap::new(), ConflictStrategy::Ask).unwrap();
        assert_eq!(report.imported, vec!["posix-ok".to_string()]);
    }

    #[test]
    fn import_normalizes_working_directories_and_follows_allow_relative_paths() {
        let absolute = if cfg!(windows) {
            "C:\\work"
        } else {
            "/tmp/work"
        };
        let existing = BTreeMap::new();
        let mut absolute_alias = AliasRecord {
            name: "abs".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            working_directory: Some(format!("  {absolute}  ")),
            ..Default::default()
        };
        absolute_alias.record_checksum = record_checksum(&absolute_alias).unwrap();
        let mut relative_alias = AliasRecord {
            name: "rel".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            working_directory: Some("relative/dir".into()),
            ..Default::default()
        };
        relative_alias.record_checksum = record_checksum(&relative_alias).unwrap();

        // Default policy (allow_relative_paths = false): relative working
        // directories are skipped with an explicit warning; whitespace is
        // trimmed from absolute paths.
        let report = import_records_with_policy(
            vec![absolute_alias.clone(), relative_alias.clone()],
            &existing,
            ConflictStrategy::Ask,
            false,
        )
        .unwrap();
        assert_eq!(report.imported, vec!["abs".to_string()]);
        assert_eq!(report.skipped, vec!["rel".to_string()]);
        assert!(
            report.warnings.iter().any(|warning| warning
                == "relative working directory requires allow_relative_paths: rel"),
            "{:?}",
            report.warnings
        );
        assert_eq!(
            report.accepted_records[0].working_directory.as_deref(),
            Some(absolute),
            "accepted records store the trimmed/normalized path"
        );

        // Opting in imports the relative path (still trimmed).
        let mut spaced_relative = relative_alias.clone();
        spaced_relative.name = "rel2".into();
        spaced_relative.working_directory = Some("  relative/other  ".into());
        let report = import_records_with_policy(
            vec![relative_alias, spaced_relative],
            &existing,
            ConflictStrategy::Ask,
            true,
        )
        .unwrap();
        assert_eq!(report.imported, vec!["rel".to_string(), "rel2".to_string()]);
        assert!(report.skipped.is_empty());
        assert_eq!(
            report.accepted_records[0].working_directory.as_deref(),
            Some("relative/dir")
        );
        assert_eq!(
            report.accepted_records[1].working_directory.as_deref(),
            Some("relative/other")
        );

        // ~user is never accepted, even when relative paths are allowed.
        let mut unsupported_tilde = AliasRecord {
            name: "user".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            working_directory: Some("~other/project".into()),
            ..Default::default()
        };
        unsupported_tilde.record_checksum = record_checksum(&unsupported_tilde).unwrap();
        let report = import_records_with_policy(
            vec![unsupported_tilde],
            &existing,
            ConflictStrategy::Ask,
            true,
        )
        .unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.skipped, vec!["user".to_string()]);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.starts_with("invalid alias rejected: user (")));
    }

    #[cfg(unix)]
    #[test]
    fn new_export_file_follows_the_process_umask() {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let dir =
            std::env::temp_dir().join(format!("aliasmgr-transfer-umask-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Derive this process's umask from a probe created with the same
        // requested mode, so the assertion does not assume 022.
        let probe = dir.join("probe");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(&probe)
            .unwrap();
        let umask_mode = fs::metadata(&probe).unwrap().permissions().mode() & 0o777;

        let export = dir.join("aliases.json");
        let alias = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        };
        export_json(&export, &[alias]).unwrap();
        let export_mode = fs::metadata(&export).unwrap().permissions().mode() & 0o777;
        assert_eq!(export_mode, umask_mode);
        assert_ne!(export_mode & 0o600, 0, "export must be owner read/write");
        let _ = fs::remove_dir_all(dir);
    }
}
