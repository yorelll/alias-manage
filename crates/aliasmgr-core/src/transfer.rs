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
    read_toml_detailed(path).map(|parsed| parsed.records)
}

/// Records parsed from an import source plus per-record warnings (unknown
/// fields that were ignored). Warning text never includes environment values.
#[derive(Debug, Clone, Default)]
pub struct ParsedImport {
    pub records: Vec<AliasRecord>,
    pub warnings: Vec<String>,
}

/// Every known `AliasRecord` field name (serde snake_case). Used to report
/// unknown fields per record without rejecting forward-compatible files
/// wholesale (`deny_unknown_fields` would break older readers).
const ALIAS_RECORD_FIELDS: [&str; 20] = [
    "id",
    "name",
    "description",
    "target_type",
    "executable",
    "fixed_args",
    "pass_args",
    "working_directory",
    "environment",
    "shells",
    "enabled",
    "advanced_shell_mode",
    "tags",
    "restriction",
    "path_mode",
    "path_origin",
    "created_at",
    "updated_at",
    "record_checksum",
    "revision",
];

fn sanitized_key(key: &str) -> String {
    sanitized_name(key)
}

fn collect_unknown_field_warnings<'a>(
    warnings: &mut Vec<String>,
    keys: impl IntoIterator<Item = &'a str>,
    name: &str,
    record_number: usize,
) {
    let label = if name.trim().is_empty() {
        format!("record #{record_number}")
    } else {
        format!("record #{record_number} ({})", sanitized_name(name))
    };
    for key in keys {
        if ALIAS_RECORD_FIELDS.contains(&key) {
            continue;
        }
        let clean = sanitized_key(key);
        if key.eq_ignore_ascii_case("raw_shell_command") {
            warnings.push(format!(
                "unsupported security-sensitive field ignored: {clean} on {label} (raw shell commands are never imported)"
            ));
        } else {
            warnings.push(format!("unknown field ignored: {clean} on {label}"));
        }
    }
}

/// Strips offending record values from serde schema errors while keeping the
/// structural reason (`invalid type: string, expected a map`,
/// `unknown variant, expected one of ...`, `missing field ...`). Serde embeds
/// rejected values verbatim (for example `string "PASSWORD=hunter2"` or an
/// unknown enum literal), which must never reach logs or the UI.
fn sanitize_serde_detail(detail: &str) -> String {
    let mut out = detail.to_string();
    for marker in ["invalid type: ", "invalid value: "] {
        if let Some(pos) = out.find(marker) {
            let rest = &out[pos + marker.len()..];
            // The rejected value may itself contain ", expected " (for example
            // a quoted string); the genuine separator is the last one.
            if let Some(comma) = rest.rfind(", expected ") {
                let before = &rest[..comma];
                const KINDS: [&str; 12] = [
                    "floating point",
                    "byte array",
                    "string",
                    "integer",
                    "boolean",
                    "map",
                    "sequence",
                    "tuple",
                    "unit",
                    "char",
                    "newtype variant",
                    "unit variant",
                ];
                let kind = KINDS
                    .iter()
                    .find(|kind| {
                        before == **kind
                            || before.starts_with(&format!("{kind} "))
                            || before.starts_with(&format!("{kind}\""))
                            || before.starts_with(&format!("{kind}`"))
                    })
                    .copied()
                    .unwrap_or_else(|| before.split_whitespace().next().unwrap_or("value"));
                out = format!("{}{}{}", &out[..pos + marker.len()], kind, &rest[comma..]);
            }
        }
    }
    if let Some(pos) = out.find("unknown variant `") {
        let tail_start = pos + "unknown variant `".len();
        if let Some(end) = out[tail_start..].find('`') {
            let after = &out[tail_start + end + 1..];
            out = format!("{}unknown variant{}", &out[..pos], after);
        }
    }
    out
}

/// Human-readable error for one record that does not match the export
/// schema. Keeps the schema reason (for example a missing `record_checksum`)
/// and never echoes record values/source lines.
fn readable_record_error(label: &str, raw: &str) -> String {
    let first = raw.lines().next().unwrap_or(raw).trim();
    let detail = first.split(" at line ").next().unwrap_or(first).trim();
    let detail = sanitize_serde_detail(detail);
    let hint = if detail.contains("missing field `record_checksum`") {
        "; record checksum missing - not a valid Alias Manager export or the record was edited"
    } else {
        ""
    };
    format!("not a valid Alias Manager export: {label}: {detail}{hint}")
}

const ENVELOPE_FIELDS: [&str; 4] = [
    "format_version",
    "exported_at",
    "exported_by_version",
    "aliases",
];

fn top_level_unknown_warnings<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    keys.into_iter()
        .filter(|key| !ENVELOPE_FIELDS.contains(key))
        .map(|key| format!("unknown top-level field ignored: {}", sanitized_key(key)))
        .collect()
}

fn parse_record_values(values: &[serde_json::Value]) -> Result<ParsedImport, AliasError> {
    let mut parsed = ParsedImport::default();
    for (index, value) in values.iter().enumerate() {
        let record_number = index + 1;
        let object = value.as_object().ok_or_else(|| {
            AliasError::Config(format!(
                "not a valid Alias Manager export: record #{record_number} must be an object"
            ))
        })?;
        let name = object
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let label = if name.trim().is_empty() {
            format!("record #{record_number}")
        } else {
            format!("record #{record_number} ({})", sanitized_name(name))
        };
        let record: AliasRecord = serde_json::from_value(value.clone()).map_err(|error| {
            AliasError::Config(readable_record_error(&label, &error.to_string()))
        })?;
        collect_unknown_field_warnings(
            &mut parsed.warnings,
            object.keys().map(String::as_str),
            name,
            record_number,
        );
        parsed.records.push(record);
    }
    Ok(parsed)
}

/// Parses an in-memory JSON export and reports ignored unknown fields.
/// Accepts the `ExportFile` envelope or a bare array of records and gives a
/// readable error when an envelope/record is malformed (for example a record
/// without `record_checksum`).
pub fn parse_json_import(content: &str) -> Result<ParsedImport, AliasError> {
    let value: serde_json::Value = serde_json::from_str(content)
        .map_err(|_| AliasError::Config("invalid JSON export".into()))?;
    match &value {
        serde_json::Value::Array(records) => parse_record_values(records),
        serde_json::Value::Object(map) => {
            let aliases = map.get("aliases").ok_or_else(|| {
                AliasError::Config(
                    "not a valid Alias Manager export: expected an object with `aliases` or an array of records"
                        .into(),
                )
            })?;
            let format_version = map
                .get("format_version")
                .and_then(|value| value.as_u64())
                .ok_or_else(|| {
                    AliasError::Config(
                        "not a valid Alias Manager export: missing or invalid `format_version`"
                            .into(),
                    )
                })?;
            if format_version != u64::from(FORMAT_VERSION) {
                return Err(AliasError::Config(format!(
                    "unsupported format_version: {format_version}"
                )));
            }
            for required in ["exported_at", "exported_by_version"] {
                if !map.get(required).is_some_and(|value| value.is_string()) {
                    return Err(AliasError::Config(format!(
                        "not a valid Alias Manager export: missing or invalid `{required}`"
                    )));
                }
            }
            let records = aliases.as_array().ok_or_else(|| {
                AliasError::Config(
                    "not a valid Alias Manager export: `aliases` must be an array".into(),
                )
            })?;
            let mut warnings = top_level_unknown_warnings(map.keys().map(String::as_str));
            let mut parsed = parse_record_values(records)?;
            warnings.extend(parsed.warnings);
            parsed.warnings = warnings;
            Ok(parsed)
        }
        _ => Err(AliasError::Config(
            "not a valid Alias Manager export: expected an object with `aliases` or an array of records"
                .into(),
        )),
    }
}

/// File variant of [`parse_json_import`].
pub fn read_json_detailed(path: &Path) -> Result<ParsedImport, AliasError> {
    parse_json_import(&fs::read_to_string(path)?)
}

/// In-memory JSON reader kept for callers that only need the records.
pub fn read_json_str(content: &str) -> Result<Vec<AliasRecord>, AliasError> {
    parse_json_import(content).map(|parsed| parsed.records)
}

/// Parses an in-memory TOML export with ignored-field warnings. Parse errors
/// are deliberately generic: `toml::de::Error` renders the offending source
/// line, which would echo secret values from a malformed import straight into
/// the UI.
pub fn parse_toml_import(content: &str) -> Result<ParsedImport, AliasError> {
    let value: toml::Value =
        toml::from_str(content).map_err(|_| AliasError::Config("invalid TOML export".into()))?;
    let table = value
        .as_table()
        .ok_or_else(|| AliasError::Config("invalid TOML export".into()))?;
    let Some(aliases) = table.get("aliases") else {
        return Err(AliasError::Config(
            "not a valid Alias Manager export: missing `aliases`".into(),
        ));
    };
    let format_version = table
        .get("format_version")
        .and_then(|value| value.as_integer())
        .ok_or_else(|| {
            AliasError::Config(
                "not a valid Alias Manager export: missing or invalid `format_version`".into(),
            )
        })?;
    if format_version != i64::from(FORMAT_VERSION) {
        return Err(AliasError::Config(format!(
            "unsupported format_version: {format_version}"
        )));
    }
    for required in ["exported_at", "exported_by_version"] {
        if !table.get(required).is_some_and(|value| value.is_str()) {
            return Err(AliasError::Config(format!(
                "not a valid Alias Manager export: missing or invalid `{required}`"
            )));
        }
    }
    let records = aliases.as_array().ok_or_else(|| {
        AliasError::Config("not a valid Alias Manager export: `aliases` must be an array".into())
    })?;
    let mut parsed = ParsedImport {
        records: Vec::new(),
        warnings: top_level_unknown_warnings(table.keys().map(String::as_str)),
    };
    for (index, value) in records.iter().enumerate() {
        let record_number = index + 1;
        let table = value.as_table().ok_or_else(|| {
            AliasError::Config(format!(
                "not a valid Alias Manager export: record #{record_number} must be a table"
            ))
        })?;
        let name = table
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let label = if name.trim().is_empty() {
            format!("record #{record_number}")
        } else {
            format!("record #{record_number} ({})", sanitized_name(name))
        };
        let record: AliasRecord = value.clone().try_into().map_err(|error: toml::de::Error| {
            AliasError::Config(readable_record_error(&label, &error.to_string()))
        })?;
        collect_unknown_field_warnings(
            &mut parsed.warnings,
            table.keys().map(String::as_str),
            name,
            record_number,
        );
        parsed.records.push(record);
    }
    Ok(parsed)
}

/// File variant of [`parse_toml_import`].
pub fn read_toml_detailed(path: &Path) -> Result<ParsedImport, AliasError> {
    parse_toml_import(&fs::read_to_string(path)?)
}

/// In-memory TOML reader kept for callers that only need the records.
pub fn read_toml_str(content: &str) -> Result<Vec<AliasRecord>, AliasError> {
    parse_toml_import(content).map(|parsed| parsed.records)
}
pub fn import_toml(
    path: &Path,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
) -> Result<ImportReport, AliasError> {
    let parsed = read_toml_detailed(path)?;
    import_records_with_policy_and_warnings(
        parsed.records,
        existing,
        strategy,
        false,
        parsed.warnings,
    )
    .map(|report| report.into_public())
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
    read_json_detailed(path).map(|parsed| parsed.records)
}
pub fn import_json(
    path: &Path,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
) -> Result<ImportReport, AliasError> {
    let parsed = read_json_detailed(path)?;
    import_records_with_policy_and_warnings(
        parsed.records,
        existing,
        strategy,
        false,
        parsed.warnings,
    )
    .map(|report| report.into_public())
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
    aliases: Vec<AliasRecord>,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
    allow_relative_paths: bool,
) -> Result<ImportReport, AliasError> {
    import_records_with_policy_and_warnings(
        aliases,
        existing,
        strategy,
        allow_relative_paths,
        Vec::new(),
    )
}

/// Like [`import_records_with_policy`], but seeded with warnings collected
/// while parsing the file (ignored unknown fields). Report warnings always
/// carry a per-record reason for skipped/unsupported records.
pub fn import_records_with_policy_and_warnings(
    mut aliases: Vec<AliasRecord>,
    existing: &BTreeMap<String, AliasRecord>,
    strategy: ConflictStrategy,
    allow_relative_paths: bool,
    warnings: Vec<String>,
) -> Result<ImportReport, AliasError> {
    let mut report = empty_report();
    report.warnings = warnings;
    let mut accepted: Vec<AliasRecord> = Vec::new();
    for mut alias in aliases.drain(..) {
        if alias.advanced_shell_mode || alias.target_type == TargetType::RawShellCommand {
            let reason = if alias.advanced_shell_mode {
                "advanced_shell_mode is not supported"
            } else {
                "raw shell commands are not supported"
            };
            report.warnings.push(format!(
                "unsupported record skipped: {} ({reason})",
                sanitized_name(&alias.name)
            ));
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

    fn envelope_with_records_json(records: serde_json::Value) -> String {
        serde_json::json!({
            "format_version": FORMAT_VERSION,
            "exported_at": "2026-01-01T00:00:00Z",
            "exported_by_version": "test",
            "aliases": records,
        })
        .to_string()
    }

    #[test]
    fn unknown_fields_and_raw_shell_command_are_reported_per_record() {
        let first = serde_json::json!({
            "id": Uuid::new_v4().to_string(),
            "name": "rawish",
            "description": "",
            "target_type": "native_executable",
            "executable": "git",
            "fixed_args": [],
            "pass_args": true,
            "working_directory": null,
            "environment": {},
            "shells": ["bash"],
            "enabled": true,
            "advanced_shell_mode": false,
            "tags": [],
            "path_mode": "absolute",
            "path_origin": "import",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "record_checksum": "x",
            "revision": 1,
            "raw_shell_command": "rm -rf /",
        });
        let mut base = serde_json::to_value(AliasRecord {
            name: "future".into(),
            executable: "git".into(),
            ..Default::default()
        })
        .unwrap();
        base.as_object_mut()
            .unwrap()
            .insert("future_field".into(), serde_json::Value::Bool(true));
        let second = base;
        let parsed = parse_json_import(&envelope_with_records_json(serde_json::json!([
            first, second
        ])))
        .unwrap();
        assert_eq!(parsed.records.len(), 2);
        assert_eq!(parsed.warnings.len(), 2, "{:?}", parsed.warnings);
        assert!(
            parsed.warnings[0]
                .contains("unsupported security-sensitive field ignored: raw_shell_command"),
            "{:?}",
            parsed.warnings
        );
        assert!(parsed.warnings[0].contains("record #1 (rawish)"));
        assert!(
            parsed.warnings[1].contains("unknown field ignored: future_field"),
            "{:?}",
            parsed.warnings
        );
        assert!(parsed.warnings[1].contains("record #2 (future)"));

        let report = import_records_with_policy_and_warnings(
            parsed.records,
            &BTreeMap::new(),
            ConflictStrategy::Ask,
            false,
            parsed.warnings,
        )
        .unwrap();
        assert_eq!(report.imported, vec!["rawish", "future"]);
        assert_eq!(report.warnings.len(), 2);
        // The security-sensitive field is not adopted: the alias stays a plain
        // native executable record.
        assert_eq!(
            report
                .accepted_records
                .iter()
                .find(|alias| alias.name == "rawish")
                .unwrap()
                .target_type,
            TargetType::NativeExecutable
        );
        assert!(!report.accepted_records[0].advanced_shell_mode);
    }

    #[test]
    fn advanced_shell_mode_and_raw_target_records_get_individual_warnings() {
        let mut advanced = AliasRecord {
            name: "adv".into(),
            executable: "git".into(),
            advanced_shell_mode: true,
            record_checksum: "x".into(),
            ..Default::default()
        };
        advanced.record_checksum = record_checksum(&advanced).unwrap();
        let mut raw = AliasRecord {
            name: "raw".into(),
            target_type: TargetType::RawShellCommand,
            executable: "git".into(),
            ..Default::default()
        };
        raw.record_checksum = record_checksum(&raw).unwrap();
        let content =
            envelope_with_records_json(serde_json::to_value(vec![advanced, raw]).unwrap());
        let parsed = parse_json_import(&content).unwrap();
        let report = import_records_with_policy_and_warnings(
            parsed.records,
            &BTreeMap::new(),
            ConflictStrategy::Ask,
            false,
            parsed.warnings,
        )
        .unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.unsupported, vec!["adv", "raw"]);
        assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
        assert!(report.warnings[0].contains("unsupported record skipped: adv"));
        assert!(report.warnings[0].contains("advanced_shell_mode"));
        assert!(report.warnings[1].contains("unsupported record skipped: raw"));
        assert!(report.warnings[1].contains("raw shell commands"));
    }

    #[test]
    fn missing_record_checksum_reports_a_readable_export_error() {
        let mut bad = AliasRecord {
            name: "second".into(),
            executable: "git".into(),
            ..Default::default()
        };
        bad.record_checksum = record_checksum(&bad).unwrap();
        let good = AliasRecord {
            name: "first".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let mut value = serde_json::to_value(vec![good, bad]).unwrap();
        value[1].as_object_mut().unwrap().remove("record_checksum");
        let error = parse_json_import(&envelope_with_records_json(value))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("not a valid Alias Manager export"),
            "{error}"
        );
        assert!(error.contains("record #2 (second)"), "{error}");
        assert!(error.contains("record_checksum"), "{error}");
        assert!(error.contains("record checksum missing"), "{error}");
        assert!(!error.contains("expected a sequence"), "{error}");
        assert!(!error.contains("invalid type: map"), "{error}");

        // A bare array reports the same readable reason for the broken record.
        let mut bare = serde_json::to_value(AliasRecord {
            name: "bare".into(),
            executable: "git".into(),
            ..Default::default()
        })
        .unwrap();
        bare.as_object_mut().unwrap().remove("record_checksum");
        let bare_error =
            parse_json_import(&serde_json::to_string(&serde_json::json!([bare])).unwrap())
                .unwrap_err()
                .to_string();
        assert!(bare_error.contains("not a valid Alias Manager export: record #1 (bare)"));
        assert!(bare_error.contains("record_checksum"));

        // TOML exports keep the same readable schema reason.
        let toml_alias = AliasRecord {
            name: "second".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let mut record = match toml::Value::try_from(&toml_alias).unwrap() {
            toml::Value::Table(table) => table,
            _ => unreachable!(),
        };
        record.remove("record_checksum");
        let mut envelope = toml::map::Map::new();
        envelope.insert(
            "format_version".into(),
            toml::Value::Integer(FORMAT_VERSION as i64),
        );
        envelope.insert(
            "exported_at".into(),
            toml::Value::String("2026-01-01T00:00:00Z".into()),
        );
        envelope.insert(
            "exported_by_version".into(),
            toml::Value::String("test".into()),
        );
        envelope.insert(
            "aliases".into(),
            toml::Value::Array(vec![toml::Value::Table(record)]),
        );
        let toml_error =
            parse_toml_import(&toml::to_string(&toml::Value::Table(envelope)).unwrap())
                .unwrap_err()
                .to_string();
        assert!(
            toml_error.contains("not a valid Alias Manager export"),
            "{toml_error}"
        );
        assert!(toml_error.contains("record #1 (second)"), "{toml_error}");
        assert!(toml_error.contains("record_checksum"), "{toml_error}");
    }

    #[test]
    fn toml_unknown_fields_are_reported_too() {
        let alias = AliasRecord {
            name: "legacy".into(),
            executable: "git".into(),
            ..Default::default()
        };
        let mut table = toml::map::Map::new();
        table.insert(
            "format_version".into(),
            toml::Value::Integer(FORMAT_VERSION as i64),
        );
        table.insert(
            "exported_at".into(),
            toml::Value::String("2026-01-01T00:00:00Z".into()),
        );
        table.insert(
            "exported_by_version".into(),
            toml::Value::String("test".into()),
        );
        let mut record = match toml::Value::try_from(&alias).unwrap() {
            toml::Value::Table(table) => table,
            _ => unreachable!(),
        };
        record.insert(
            "raw_shell_command".into(),
            toml::Value::String("rm -rf /".into()),
        );
        table.insert(
            "aliases".into(),
            toml::Value::Array(vec![toml::Value::Table(record)]),
        );
        let content = toml::to_string(&toml::Value::Table(table)).unwrap();
        let parsed = parse_toml_import(&content).unwrap();
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
        assert!(parsed.warnings[0].contains("raw_shell_command"));
    }

    fn full_record_json(name: &str) -> serde_json::Value {
        serde_json::to_value(AliasRecord {
            name: name.into(),
            executable: "git".into(),
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn record_parse_errors_do_not_echo_secret_values() {
        // Rejected environment value (expected a map) must not leak.
        let mut environment_bad = full_record_json("envbad");
        environment_bad["environment"] = serde_json::json!("PASSWORD=hunter2");
        let error = parse_json_import(&envelope_with_records_json(serde_json::json!([
            environment_bad
        ])))
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("not a valid Alias Manager export: record #1 (envbad)"),
            "{error}"
        );
        assert!(
            error.contains("invalid type: string, expected a map"),
            "{error}"
        );
        assert!(!error.contains("hunter2"), "secret leaked: {error}");
        assert!(!error.contains("PASSWORD="), "secret leaked: {error}");

        // A rejected value that itself contains `, expected ` must not leak its
        // tail after the first (inner) separator.
        let mut tricky = full_record_json("tricky");
        tricky["environment"] = serde_json::json!("TOKEN=foo, expected a map HUNTER2");
        let error = parse_json_import(&envelope_with_records_json(serde_json::json!([tricky])))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("invalid type: string, expected a map"),
            "{error}"
        );
        assert!(!error.contains("HUNTER2"), "secret tail leaked: {error}");
        assert!(!error.contains("TOKEN="), "secret leaked: {error}");

        // Unknown enum variants must not echo their literal.
        let mut shells_bad = full_record_json("shellbad");
        shells_bad["shells"] = serde_json::json!(["bash", "SECRET_TOKEN_VALUE"]);
        let error = parse_json_import(&envelope_with_records_json(serde_json::json!([shells_bad])))
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown variant"), "{error}");
        assert!(
            !error.contains("SECRET_TOKEN_VALUE"),
            "variant leaked: {error}"
        );

        let mut target_bad = full_record_json("targetbad");
        target_bad["target_type"] = serde_json::json!("secret-target-value");
        let error = parse_json_import(&envelope_with_records_json(serde_json::json!([target_bad])))
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown variant"), "{error}");
        assert!(
            !error.contains("secret-target-value"),
            "variant leaked: {error}"
        );

        // TOML records go through the same sanitizer.
        let mut table = toml::map::Map::new();
        table.insert(
            "format_version".into(),
            toml::Value::Integer(FORMAT_VERSION as i64),
        );
        table.insert(
            "exported_at".into(),
            toml::Value::String("2026-01-01T00:00:00Z".into()),
        );
        table.insert(
            "exported_by_version".into(),
            toml::Value::String("test".into()),
        );
        let mut record = match toml::Value::try_from(&AliasRecord {
            name: "tomlbad".into(),
            executable: "git".into(),
            ..Default::default()
        })
        .unwrap()
        {
            toml::Value::Table(table) => table,
            _ => unreachable!(),
        };
        record.insert(
            "environment".into(),
            toml::Value::String("TOKEN=topsecret".into()),
        );
        table.insert(
            "aliases".into(),
            toml::Value::Array(vec![toml::Value::Table(record)]),
        );
        let content = toml::to_string(&toml::Value::Table(table)).unwrap();
        let error = parse_toml_import(&content).unwrap_err().to_string();
        assert!(
            error.contains("not a valid Alias Manager export: record #1 (tomlbad)"),
            "{error}"
        );
        assert!(!error.contains("topsecret"), "secret leaked: {error}");
        assert!(!error.contains("TOKEN="), "secret leaked: {error}");
    }

    #[test]
    fn unknown_top_level_fields_warn_and_toml_missing_aliases_is_readable() {
        let content = serde_json::json!({
            "format_version": FORMAT_VERSION,
            "exported_at": "2026-01-01T00:00:00Z",
            "exported_by_version": "test",
            "aliases": [],
            "future_top_level": true,
        })
        .to_string();
        let parsed = parse_json_import(&content).unwrap();
        assert!(parsed.records.is_empty());
        assert_eq!(parsed.warnings.len(), 1, "{:?}", parsed.warnings);
        assert!(parsed.warnings[0].contains("unknown top-level field ignored: future_top_level"));

        let toml_missing = "format_version = 1\nexported_at = \"2026-01-01T00:00:00Z\"\nexported_by_version = \"test\"\nfuture_top = true\n";
        let error = parse_toml_import(toml_missing).unwrap_err().to_string();
        assert!(
            error.contains("not a valid Alias Manager export: missing `aliases`"),
            "{error}"
        );
        assert!(!error.contains("invalid TOML export"), "{error}");

        let toml_with_alias = "format_version = 1\nexported_at = \"2026-01-01T00:00:00Z\"\nexported_by_version = \"test\"\nfuture_top = true\n[[aliases]]\nname = \"a\"\nexecutable = \"git\"\n";
        // Minimal TOML records still fail schema validation (missing fields),
        // which is fine; the top-level unknown key check is covered above.
        let _ = toml_with_alias;
    }
}
