use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TargetType {
    NativeExecutable,
    PythonScript,
    PowerShellScript,
    Batch,
    ShellScript,
    JavaJar,
    Cmdlet,
    ChangeDirectory,
    RawShellCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum ShellKind {
    Bash,
    Zsh,
    PowerShell5,
    PowerShell7,
    Fish,
    PosixSh,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathMode {
    Absolute,
    RelativeToWorkingDirectory,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestrictionMode {
    Whitelist,
    Blacklist,
}

/// Directory guard attached to an alias. The generated shell wrapper refuses
/// to run when the invocation directory violates the whitelist/blacklist.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathRestriction {
    pub mode: RestrictionMode,
    pub paths: Vec<String>,
}

impl RestrictionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            RestrictionMode::Whitelist => "whitelist",
            RestrictionMode::Blacklist => "blacklist",
        }
    }
}

impl PathRestriction {
    /// Trim every path, drop blanks, and deduplicate while preserving order.
    pub fn normalized(&self) -> Self {
        let mut paths: Vec<String> = Vec::new();
        for path in &self.paths {
            let trimmed = path.trim();
            if trimmed.is_empty() || paths.iter().any(|existing| existing == trimmed) {
                continue;
            }
            paths.push(trimmed.to_string());
        }
        Self {
            mode: self.mode,
            paths,
        }
    }
}

/// Normalizes an optional restriction in place. `None` stays `None`.
pub fn normalize_restriction(restriction: &mut Option<PathRestriction>) {
    if let Some(value) = restriction.as_ref() {
        *restriction = Some(value.normalized());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathOrigin {
    GuiFilePicker,
    CliArgument,
    Import,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AliasRecord {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub target_type: TargetType,
    pub executable: String,
    pub fixed_args: Vec<String>,
    pub pass_args: bool,
    pub working_directory: Option<String>,
    pub environment: BTreeMap<String, String>,
    pub shells: Vec<ShellKind>,
    pub enabled: bool,
    pub advanced_shell_mode: bool,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restriction: Option<PathRestriction>,
    pub path_mode: PathMode,
    pub path_origin: PathOrigin,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub record_checksum: String,
    pub revision: i64,
}

pub fn record_checksum(alias: &AliasRecord) -> Result<String, serde_json::Error> {
    let mut value = alias.clone();
    value.record_checksum.clear();
    value.updated_at = value.created_at;
    let json = serde_json::to_vec(&value)?;
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(json);
    Ok(format!("{:x}", digest.finalize()))
}

impl Default for AliasRecord {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            description: String::new(),
            target_type: TargetType::NativeExecutable,
            executable: String::new(),
            fixed_args: Vec::new(),
            pass_args: true,
            working_directory: None,
            environment: BTreeMap::new(),
            shells: vec![ShellKind::Bash],
            enabled: true,
            advanced_shell_mode: false,
            tags: Vec::new(),
            restriction: None,
            path_mode: PathMode::Absolute,
            path_origin: PathOrigin::CliArgument,
            created_at: now,
            updated_at: now,
            record_checksum: String::new(),
            revision: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Conflict {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShellStatus {
    Ok,
    Stale,
    Failed,
    LoaderMissing,
    Unknown,
}

/// True when a record targets either PowerShell adapter. Import conflict
/// rules use this to decide whether case-fold comparison applies.
pub fn contains_powershell(shells: &[ShellKind]) -> bool {
    shells
        .iter()
        .any(|shell| matches!(shell, ShellKind::PowerShell5 | ShellKind::PowerShell7))
}

impl TargetType {
    /// Stable snake_case name used by the CLI `--target-type`, the GUI and
    /// user-facing documentation (for example `powershell_script`).
    pub fn as_str(&self) -> &'static str {
        match self {
            TargetType::NativeExecutable => "native_executable",
            TargetType::PythonScript => "python_script",
            TargetType::PowerShellScript => "powershell_script",
            TargetType::Batch => "batch",
            TargetType::ShellScript => "shell_script",
            TargetType::JavaJar => "java_jar",
            TargetType::Cmdlet => "cmdlet",
            TargetType::ChangeDirectory => "change_directory",
            TargetType::RawShellCommand => "raw_shell_command",
        }
    }

    /// Exact serde/JSON snake_case spelling. Usually the same as [`Self::as_str`]
    /// except `PowerShellScript`, whose derived serde rename is
    /// `power_shell_script`.
    pub fn serde_name(&self) -> &'static str {
        match self {
            TargetType::NativeExecutable => "native_executable",
            TargetType::PythonScript => "python_script",
            TargetType::PowerShellScript => "power_shell_script",
            TargetType::Batch => "batch",
            TargetType::ShellScript => "shell_script",
            TargetType::JavaJar => "java_jar",
            TargetType::Cmdlet => "cmdlet",
            TargetType::ChangeDirectory => "change_directory",
            TargetType::RawShellCommand => "raw_shell_command",
        }
    }
}

impl ShellKind {
    /// Stable lowercase name used by the CLI, the GUI and stored metadata.
    pub fn as_str(&self) -> &'static str {
        match self {
            ShellKind::Bash => "bash",
            ShellKind::Zsh => "zsh",
            ShellKind::PowerShell5 => "powershell5",
            ShellKind::PowerShell7 => "powershell7",
            ShellKind::Fish => "fish",
            ShellKind::PosixSh => "posix_sh",
        }
    }

    /// Exact serde/JSON snake_case spelling (`power_shell5`, `posix_sh`, ...).
    /// Search accepts this alongside [`Self::as_str`] so JSON and CLI spellings
    /// both match.
    pub fn serde_name(&self) -> &'static str {
        match self {
            ShellKind::Bash => "bash",
            ShellKind::Zsh => "zsh",
            ShellKind::PowerShell5 => "power_shell5",
            ShellKind::PowerShell7 => "power_shell7",
            ShellKind::Fish => "fish",
            ShellKind::PosixSh => "posix_sh",
        }
    }

    /// Parses one of the four installable shells from its stable spelling.
    /// Deliberately does not accept serde enum spellings such as
    /// `power_shell5`, and does not accept `fish`/`posix_sh`.
    pub fn parse_supported(value: &str) -> Option<Self> {
        match value {
            "bash" => Some(ShellKind::Bash),
            "zsh" => Some(ShellKind::Zsh),
            "powershell5" => Some(ShellKind::PowerShell5),
            "powershell7" => Some(ShellKind::PowerShell7),
            _ => None,
        }
    }

    /// Human-readable label used by setup previews and diagnostics.
    pub fn label(&self) -> &'static str {
        match self {
            ShellKind::Bash => "Bash",
            ShellKind::Zsh => "Zsh",
            ShellKind::PowerShell5 => "PowerShell 5.1",
            ShellKind::PowerShell7 => "PowerShell 7",
            ShellKind::Fish => "Fish",
            ShellKind::PosixSh => "POSIX sh",
        }
    }
}

/// The four shells Alias Manager can integrate, in canonical order.
pub const SUPPORTED_SHELLS: [ShellKind; 4] = [
    ShellKind::Bash,
    ShellKind::Zsh,
    ShellKind::PowerShell5,
    ShellKind::PowerShell7,
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShellState {
    pub shell: ShellKind,
    pub applied_revision: i64,
    pub file_checksum: String,
    pub loader_installed: bool,
    pub status: ShellStatus,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManagedNameSet {
    pub current: Vec<String>,
    pub retired: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShellSyncResult {
    pub shell: ShellKind,
    pub status: ShellStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncReceipt {
    pub revision: i64,
    pub results: Vec<ShellSyncResult>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_is_stable_for_same_content() {
        let alias = AliasRecord::default();
        assert_eq!(
            record_checksum(&alias).unwrap(),
            record_checksum(&alias).unwrap()
        );
    }

    #[test]
    fn checksum_changes_when_record_content_changes() {
        let alias = AliasRecord::default();
        let original = record_checksum(&alias).unwrap();
        let mut changed = alias.clone();
        changed.description = "changed".into();
        assert_ne!(original, record_checksum(&changed).unwrap());
    }

    #[test]
    fn alias_round_trips_as_json() {
        let alias = AliasRecord::default();
        let json = serde_json::to_string(&alias).unwrap();
        let decoded: AliasRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(alias, decoded);
        assert!(json.contains("created_at"));
    }

    #[test]
    fn unknown_enum_value_is_rejected() {
        assert!(serde_json::from_str::<ShellKind>("\"unknown\"").is_err());
    }

    #[test]
    fn restriction_normalization_trims_dedupes_and_drops_blanks() {
        let restriction = PathRestriction {
            mode: RestrictionMode::Blacklist,
            paths: vec![
                " /a ".into(),
                "".into(),
                "   ".into(),
                "/a".into(),
                "/b".into(),
            ],
        };
        let normalized = restriction.normalized();
        assert_eq!(normalized.mode, RestrictionMode::Blacklist);
        assert_eq!(normalized.paths, vec!["/a", "/b"]);

        let mut none = None;
        normalize_restriction(&mut none);
        assert_eq!(none, None);
        let mut some = Some(restriction);
        normalize_restriction(&mut some);
        assert_eq!(some.unwrap().paths, vec!["/a", "/b"]);
    }

    #[test]
    fn enum_spelling_helpers_match_serde_and_cli_names() {
        use crate::model::TargetType;
        let target_types = [
            (TargetType::NativeExecutable, "native_executable"),
            (TargetType::PythonScript, "python_script"),
            (TargetType::PowerShellScript, "powershell_script"),
            (TargetType::Batch, "batch"),
            (TargetType::ShellScript, "shell_script"),
            (TargetType::JavaJar, "java_jar"),
            (TargetType::Cmdlet, "cmdlet"),
            (TargetType::ChangeDirectory, "change_directory"),
            (TargetType::RawShellCommand, "raw_shell_command"),
        ];
        for (target_type, cli_name) in &target_types {
            assert_eq!(target_type.as_str(), *cli_name);
            let serialized = serde_json::to_value(target_type).unwrap();
            assert_eq!(
                serialized.as_str(),
                Some(target_type.serde_name()),
                "{target_type:?} serde spelling drifted"
            );
        }
        assert_eq!(
            TargetType::PowerShellScript.serde_name(),
            "power_shell_script"
        );

        let shells = [
            (ShellKind::Bash, "bash"),
            (ShellKind::Zsh, "zsh"),
            (ShellKind::PowerShell5, "powershell5"),
            (ShellKind::PowerShell7, "powershell7"),
            (ShellKind::Fish, "fish"),
            (ShellKind::PosixSh, "posix_sh"),
        ];
        for (shell, cli_name) in &shells {
            assert_eq!(shell.as_str(), *cli_name);
            let serialized = serde_json::to_value(shell).unwrap();
            assert_eq!(
                serialized.as_str(),
                Some(shell.serde_name()),
                "{shell:?} serde spelling drifted"
            );
        }
        assert_eq!(ShellKind::PowerShell5.serde_name(), "power_shell5");
        assert_eq!(ShellKind::PosixSh.serde_name(), "posix_sh");
    }
}
