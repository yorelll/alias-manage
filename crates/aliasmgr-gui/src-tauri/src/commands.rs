use aliasmgr_core::{
    config::{AppConfig, AppPaths},
    detection::{self, detect, find_definition_source, DetectionContext},
    model::{
        normalize_restriction, AliasRecord, ManagedNameSet, PathMode, PathOrigin, PathRestriction,
        ShellKind, TargetType, SUPPORTED_SHELLS,
    },
    search::{SearchField, SearchQuery, SortField},
    service::AliasService,
    shell_setup::{self, LoaderStatus, ShellSetupOptions},
    shells::{bash, powershell, zsh},
    storage::Database,
    sync::{self, SyncRun},
    transfer::{self, ConflictStrategy, ImportReport},
    validation::validate_alias,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Serializable status returned to the frontend on startup.
#[derive(Debug, Clone, Serialize)]
pub struct StartupStatus {
    /// Version string from aliasmgr-core (e.g. "0.1.0").
    pub version: String,
    /// The detected shell kind as a stable lowercase string, or null when none detected.
    pub detected_shell: Option<String>,
    /// Shells found on PATH, as stable lowercase strings, in detection order.
    pub installed_shells: Vec<String>,
    /// Which detection source was used (e.g. "explicit", "parent", "shell_env",
    /// "login_shell", or "installed").
    pub detection_source: String,
    /// Resolved config directory path as a string.
    pub config_directory: String,
}

/// Convert a `ShellKind` to a stable, explicit string representation.
///
/// Uses an explicit match to guarantee stable, human-readable values that are
/// independent of any `Debug` or `Display` formatting and are stable across
/// renames or serde attribute changes.
fn shell_kind_to_str(kind: &ShellKind) -> &'static str {
    match kind {
        ShellKind::Bash => "bash",
        ShellKind::Zsh => "zsh",
        ShellKind::PowerShell5 => "powershell5",
        ShellKind::PowerShell7 => "powershell7",
        ShellKind::Fish => "fish",
        ShellKind::PosixSh => "posix_sh",
    }
}

/// Tauri command: return startup information to the frontend.
///
/// Delegates to aliasmgr-core for:
/// - version via `aliasmgr_core::version()`
/// - shell detection via `aliasmgr_core::detection::detect()`
/// - config directory via `aliasmgr_core::config::AppPaths::discover()`
#[tauri::command(async)]
pub fn startup_status() -> StartupStatus {
    let version = aliasmgr_core::version().to_owned();

    let context = DetectionContext {
        explicit: None,
        parent_shell: None,
        shell_env: std::env::var("SHELL").ok(),
        login_shell: None,
    };
    let detection = detect(&context);
    let detected_shell = detection
        .selected
        .as_ref()
        .map(shell_kind_to_str)
        .map(str::to_owned);
    let installed_shells = detection
        .installed
        .iter()
        .map(shell_kind_to_str)
        .map(str::to_owned)
        .collect();
    let detection_source = detection.source;

    let paths = AppPaths::discover(None);
    let config_directory = paths.root.to_string_lossy().into_owned();

    StartupStatus {
        version,
        detected_shell,
        installed_shells,
        detection_source,
        config_directory,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AliasDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub executable: String,
    pub target_type: String,
    pub fixed_args: Vec<String>,
    pub pass_args: bool,
    pub working_directory: Option<String>,
    pub environment: BTreeMap<String, String>,
    pub shells: Vec<String>,
    pub enabled: bool,
    pub tags: Vec<String>,
    #[serde(default)]
    pub restriction: Option<PathRestriction>,
    pub revision: i64,
    #[serde(default)]
    pub path_mode: Option<String>,
    #[serde(default)]
    pub path_origin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    pub fuzzy: bool,
    pub limit: usize,
    pub tag_filter: Vec<String>,
}

fn target_type_to_str(target: &TargetType) -> &'static str {
    match target {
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

fn target_type_from_str(value: &str) -> Result<TargetType, String> {
    match value {
        "native_executable" => Ok(TargetType::NativeExecutable),
        "python_script" => Ok(TargetType::PythonScript),
        "powershell_script" | "power_shell_script" => Ok(TargetType::PowerShellScript),
        "batch" => Ok(TargetType::Batch),
        "shell_script" => Ok(TargetType::ShellScript),
        "java_jar" => Ok(TargetType::JavaJar),
        "cmdlet" => Ok(TargetType::Cmdlet),
        "change_directory" => Ok(TargetType::ChangeDirectory),
        "raw_shell_command" => Ok(TargetType::RawShellCommand),
        other => Err(format!("unknown target type: {other}")),
    }
}

fn shell_from_str(value: &str) -> Result<ShellKind, String> {
    match value {
        "bash" => Ok(ShellKind::Bash),
        "zsh" => Ok(ShellKind::Zsh),
        "powershell5" | "power_shell5" => Ok(ShellKind::PowerShell5),
        "powershell7" | "power_shell7" => Ok(ShellKind::PowerShell7),
        "fish" => Ok(ShellKind::Fish),
        "posix_sh" => Ok(ShellKind::PosixSh),
        other => Err(format!("unknown shell: {other}")),
    }
}

fn path_mode_to_str(mode: &PathMode) -> &'static str {
    match mode {
        PathMode::Absolute => "absolute",
        PathMode::RelativeToWorkingDirectory => "relative_to_working_directory",
    }
}

fn path_mode_from_str(value: &str) -> Result<PathMode, String> {
    match value {
        "absolute" => Ok(PathMode::Absolute),
        "relative_to_working_directory" => Ok(PathMode::RelativeToWorkingDirectory),
        other => Err(format!("unknown path mode: {other}")),
    }
}

fn path_origin_to_str(origin: &PathOrigin) -> &'static str {
    match origin {
        PathOrigin::GuiFilePicker => "gui_file_picker",
        PathOrigin::CliArgument => "cli_argument",
        PathOrigin::Import => "import",
    }
}

fn path_origin_from_str(value: &str) -> Result<PathOrigin, String> {
    match value {
        "gui_file_picker" => Ok(PathOrigin::GuiFilePicker),
        "cli_argument" => Ok(PathOrigin::CliArgument),
        "import" => Ok(PathOrigin::Import),
        other => Err(format!("unknown path origin: {other}")),
    }
}

fn alias_to_dto(alias: &AliasRecord) -> AliasDto {
    AliasDto {
        id: alias.id.to_string(),
        name: alias.name.clone(),
        description: alias.description.clone(),
        executable: alias.executable.clone(),
        target_type: target_type_to_str(&alias.target_type).to_owned(),
        fixed_args: alias.fixed_args.clone(),
        pass_args: alias.pass_args,
        working_directory: alias.working_directory.clone(),
        // Raw environment values are sent only so the edit wizard can
        // round-trip them; read-only surfaces (table details, alias and
        // generated previews) mask sensitive keys with the shared rule.
        environment: alias.environment.clone(),
        shells: alias
            .shells
            .iter()
            .map(shell_kind_to_str)
            .map(str::to_owned)
            .collect(),
        enabled: alias.enabled,
        tags: alias.tags.clone(),
        restriction: alias.restriction.clone(),
        revision: alias.revision,
        path_mode: Some(path_mode_to_str(&alias.path_mode).to_owned()),
        path_origin: Some(path_origin_to_str(&alias.path_origin).to_owned()),
    }
}

fn database() -> Result<Database, String> {
    let paths = AppPaths::discover(None);
    Database::open(paths.root.join("aliases.db")).map_err(|error| error.to_string())
}

/// Opens the shared database only when it already exists. Read-only GUI
/// commands must never create `aliases.db` or its open lock file, so a purged
/// or unused configuration root stays without a database after refreshes,
/// navigation, Doctor, preview and tag queries.
fn existing_database() -> Result<Option<Database>, String> {
    let path = AppPaths::discover(None).root.join("aliases.db");
    if !path.exists() {
        return Ok(None);
    }
    Database::open_existing(path)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn list_aliases() -> Result<Vec<AliasDto>, String> {
    let Some(database) = existing_database()? else {
        return Ok(Vec::new());
    };
    AliasService::new(&database)
        .list()
        .map(|aliases| aliases.iter().map(alias_to_dto).collect())
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn search_aliases(request: SearchRequest) -> Result<Vec<AliasDto>, String> {
    let Some(database) = existing_database()? else {
        return Ok(Vec::new());
    };
    let query = SearchQuery {
        query: request.query,
        fuzzy: request.fuzzy,
        limit: request.limit,
        tag_filter: request.tag_filter,
        field: SearchField::All,
        sort: SortField::Name,
        descending: false,
    };
    AliasService::new(&database)
        .search(&query)
        .map(|results| {
            results
                .iter()
                .map(|result| alias_to_dto(&result.alias))
                .collect()
        })
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn tag_counts() -> Result<BTreeMap<String, usize>, String> {
    let Some(database) = existing_database()? else {
        return Ok(BTreeMap::new());
    };
    AliasService::new(&database)
        .tag_counts()
        .map_err(|error| error.to_string())
}

fn dto_to_alias(dto: AliasDto) -> Result<AliasRecord, String> {
    let mut alias = AliasRecord {
        id: uuid::Uuid::parse_str(&dto.id).map_err(|error| error.to_string())?,
        name: dto.name,
        description: dto.description,
        executable: dto.executable,
        fixed_args: dto.fixed_args,
        pass_args: dto.pass_args,
        working_directory: dto.working_directory,
        environment: dto.environment,
        enabled: dto.enabled,
        tags: dto.tags,
        restriction: dto.restriction,
        revision: dto.revision,
        target_type: target_type_from_str(&dto.target_type)?,
        shells: dto
            .shells
            .iter()
            .map(|shell| shell_from_str(shell))
            .collect::<Result<_, _>>()?,
        path_mode: match dto.path_mode.as_deref() {
            Some(value) => path_mode_from_str(value)?,
            None => PathMode::Absolute,
        },
        path_origin: match dto.path_origin.as_deref() {
            Some(value) => path_origin_from_str(value)?,
            None => PathOrigin::GuiFilePicker,
        },
        ..AliasRecord::default()
    };
    normalize_restriction(&mut alias.restriction);
    validate_alias(&alias).map_err(|error| error.to_string())?;
    Ok(alias)
}

/// Rendered shell definition for the wizard preview. `error` is populated per
/// shell so one unsupported shell cannot hide the others.
#[derive(Debug, Clone, Serialize)]
pub struct ShellPreviewDto {
    pub shell: String,
    pub content: String,
    pub error: Option<String>,
}

fn render_shell_preview(alias: &AliasRecord, shell: &ShellKind) -> Result<String, String> {
    // Preview never has tombstones to clean up: the alias is not persisted yet.
    let names = ManagedNameSet {
        current: Vec::new(),
        retired: Vec::new(),
    };
    match shell {
        ShellKind::Bash => bash::render(alias, &names),
        ShellKind::Zsh => zsh::render(alias, &names),
        ShellKind::PowerShell5 | ShellKind::PowerShell7 => {
            powershell::render_with_restriction_support(alias, shell.clone(), &names)
        }
        other => return Err(format!("unsupported shell: {}", shell_kind_to_str(other))),
    }
    .map_err(|error| error.to_string())
}

/// Tauri command: render an unsaved alias for each requested shell.
///
/// `dto_to_alias` applies the same validation as create/update, but nothing is
/// inserted and no generated file or database is touched.
#[tauri::command]
pub fn preview_alias(alias: AliasDto) -> Result<Vec<ShellPreviewDto>, String> {
    let mut record = dto_to_alias(alias)?;
    // Same working-directory normalization and policy as create/update so
    // Preview cannot accept a draft that Save will reject.
    let allow_relative = AppPaths::discover(None)
        .load_config()
        .map(|config| config.runtime.allow_relative_paths)
        .unwrap_or(false);
    aliasmgr_core::validation::normalize_alias_working_directory(&mut record, allow_relative)
        .map_err(|error| error.to_string())?;
    // Previews are display output: mask sensitive environment values with the
    // same rule the CLI `get` command and export/import filtering use, while
    // leaving the user's draft and the rendered command structure intact.
    let display = aliasmgr_core::transfer::redacted_for_display(&record);
    Ok(record
        .shells
        .iter()
        .map(|shell| match render_shell_preview(&display, shell) {
            Ok(content) => ShellPreviewDto {
                shell: shell_kind_to_str(shell).to_owned(),
                content,
                error: None,
            },
            Err(error) => ShellPreviewDto {
                shell: shell_kind_to_str(shell).to_owned(),
                content: String::new(),
                error: Some(error),
            },
        })
        .collect())
}

/// Tauri command: create an alias after a strict target-shell preflight.
///
/// A blocked preflight returns `saved=false` with the draft untouched; the UI
/// keeps the wizard open and offers the shell setup flow. After a successful
/// database write, affected shells are synced once when `runtime.auto_sync`
/// is true. The GUI has no `--allow-missing-loader` escape (CLI-only).
#[tauri::command(async)]
pub fn create_alias(mut alias: AliasDto) -> Result<SaveAliasResult, String> {
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    alias.id = uuid::Uuid::new_v4().to_string();
    let mut record = dto_to_alias(alias)?;
    aliasmgr_core::validation::normalize_alias_working_directory(
        &mut record,
        config.runtime.allow_relative_paths,
    )
    .map_err(|error| error.to_string())?;
    let preflight = preflight_for(&paths, &config, &record.shells)?;
    if !preflight.ok {
        return Ok(SaveAliasResult {
            saved: false,
            alias: None,
            preflight,
            auto_sync: AutoSyncDto::skipped("preflight"),
        });
    }
    let database = database()?;
    let saved = AliasService::new(&database)
        .create(record)
        .map_err(|error| error.to_string())?;
    let auto_sync = auto_sync_after_write(&paths, &saved.shells);
    Ok(SaveAliasResult {
        saved: true,
        alias: Some(alias_to_dto(&saved)),
        preflight,
        auto_sync,
    })
}

/// Tauri command: update an alias with the same strict preflight. The stored
/// revision is honored (optimistic concurrency), and removing a shell retires
/// the name for it so the next sync emits the cleanup block. Affected shells
/// are the old ∪ new sets, synced once after the write.
#[tauri::command(async)]
pub fn update_alias(alias: AliasDto) -> Result<SaveAliasResult, String> {
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    let mut record = dto_to_alias(alias)?;
    aliasmgr_core::validation::normalize_alias_working_directory(
        &mut record,
        config.runtime.allow_relative_paths,
    )
    .map_err(|error| error.to_string())?;
    let preflight = preflight_for(&paths, &config, &record.shells)?;
    if !preflight.ok {
        return Ok(SaveAliasResult {
            saved: false,
            alias: None,
            preflight,
            auto_sync: AutoSyncDto::skipped("preflight"),
        });
    }
    let database = database()?;
    let previous = database
        .get_alias(record.id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "alias not found".to_owned())?;
    let expected_revision = record.revision;
    let mut affected = previous.shells.clone();
    for shell in &record.shells {
        if !affected.contains(shell) {
            affected.push(shell.clone());
        }
    }
    let saved = AliasService::new(&database)
        .update_checked(record, expected_revision)
        .map_err(|error| error.to_string())?;
    let auto_sync = auto_sync_after_write(&paths, &affected);
    Ok(SaveAliasResult {
        saved: true,
        alias: Some(alias_to_dto(&saved)),
        preflight,
        auto_sync,
    })
}

/// Tauri command: flip only `enabled` on an existing alias and sync its shells
/// once when auto-sync is enabled.
///
/// Mirrors the CLI `enable`/`disable` and the TUI toggle: the stored record is
/// re-read by id and validated with `validate_alias` (name, shells, restriction),
/// but the `runtime.allow_relative_paths` working-directory policy is not
/// re-applied because the working directory is not being edited. This keeps
/// legacy records with a relative working directory manageable (disable/enable,
/// sync) even while full edits remain blocked until the policy is enabled.
#[tauri::command(async)]
pub fn set_alias_enabled(id: String, enabled: bool) -> Result<SaveAliasResult, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::discover(None);
    let database = database()?;
    let alias = database
        .get_alias(parsed)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("alias not found: {id}"))?;
    let saved = AliasService::new(&database)
        .set_enabled_checked(&alias, enabled, alias.revision)
        .map_err(|error| error.to_string())?;
    let auto_sync = auto_sync_after_write(&paths, &saved.shells);
    Ok(SaveAliasResult {
        saved: true,
        alias: Some(alias_to_dto(&saved)),
        preflight: AliasPreflightDto {
            ok: true,
            problems: Vec::new(),
        },
        auto_sync,
    })
}

/// Tauri command: delete an alias (retiring its names) and sync the affected
/// shells once when auto-sync is enabled. The retire/delete pair is committed
/// before sync; a sync failure never rolls back the database write.
#[tauri::command(async)]
pub fn delete_alias(id: String) -> Result<DeleteAliasResult, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::discover(None);
    let database = database()?;
    let Some(alias) = database
        .get_alias(parsed)
        .map_err(|error| error.to_string())?
    else {
        return Ok(DeleteAliasResult {
            deleted: false,
            auto_sync: AutoSyncDto::skipped("no_shells"),
        });
    };
    for shell in &alias.shells {
        // Match the CLI: the tombstone must outrank the deleted revision so a
        // later sync renders the cleanup block for this name.
        database
            .retire_name(&alias.name, shell, alias.revision.saturating_add(1))
            .map_err(|error| error.to_string())?;
    }
    let deleted = database
        .delete_alias(parsed)
        .map_err(|error| error.to_string())?;
    let auto_sync = if deleted {
        auto_sync_after_write(&paths, &alias.shells)
    } else {
        AutoSyncDto::skipped("not_saved")
    };
    Ok(DeleteAliasResult { deleted, auto_sync })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorFindingDto {
    pub shell: Option<String>,
    pub severity: String,
    pub code: String,
    pub message: String,
    pub action: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportPreviewDto {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
    pub unsupported: Vec<String>,
    /// Post-write sync outcome. Preview reports `attempted=false`
    /// (`skipped_reason="preview"`); a confirmed import syncs once.
    pub auto_sync: AutoSyncDto,
}

fn default_language() -> String {
    "en".to_owned()
}

fn default_auto_sync() -> bool {
    true
}

/// Normalize a persisted language value, falling back to the English default.
fn normalized_language(value: &str) -> String {
    match value.trim() {
        "zh" => "zh".to_owned(),
        _ => "en".to_owned(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsDto {
    pub config_directory: String,
    pub default_shell: String,
    pub backup_keep: usize,
    pub log_keep: usize,
    pub allow_relative_paths: bool,
    #[serde(default = "default_language")]
    pub language: String,
    /// Sync affected shells automatically after a successful GUI write.
    #[serde(default = "default_auto_sync")]
    pub auto_sync: bool,
}

/// Partial settings update sent by the Settings editor. Only fields present
/// in the request are applied on top of a freshly loaded `config.toml`, so a
/// stale form draft (or a language-only save) never overwrites fields changed
/// externally by the CLI, TUI or another window.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsPatchDto {
    #[serde(default)]
    pub config_directory: Option<String>,
    #[serde(default)]
    pub default_shell: Option<String>,
    #[serde(default)]
    pub backup_keep: Option<usize>,
    #[serde(default)]
    pub log_keep: Option<usize>,
    #[serde(default)]
    pub allow_relative_paths: Option<bool>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub auto_sync: Option<bool>,
}

/// Tauri command: return read-only diagnostics from the shared core helper.
///
/// Target shells, the revision floor, generated-file checks, and loader probes
/// all live in `aliasmgr_core::doctor`, so the CLI and GUI cannot disagree.
#[tauri::command(async)]
pub fn doctor_status() -> Result<Vec<DoctorFindingDto>, String> {
    let paths = AppPaths::discover(None);
    let database_path = paths.root.join("aliases.db");
    let database_path_exists = database_path.exists();
    // Never create the database on a diagnostic read: use the existing file
    // (with normal migration/backup rules) or an in-memory empty schema so
    // `diagnose` still reports `database_missing`.
    let database = if database_path_exists {
        Database::open_existing(&database_path).map_err(|error| error.to_string())?
    } else {
        Database::open_in_memory().map_err(|error| error.to_string())?
    };
    let aliases = database.list_aliases().map_err(|error| error.to_string())?;
    let findings =
        aliasmgr_core::doctor::diagnose(&paths.root, database_path_exists, &database, &aliases)
            .map_err(|error| error.to_string())?;
    Ok(findings
        .into_iter()
        .map(|finding| DoctorFindingDto {
            shell: finding
                .shell
                .map(|shell| shell_kind_to_str(&shell).to_owned()),
            severity: finding.severity.to_owned(),
            code: finding.code.to_owned(),
            message: finding.message,
            action: finding.action,
            detail: finding.detail,
        })
        .collect())
}

/// Stable error code for a generated-file read failure. The UI maps these to
/// localized, actionable copy; the raw OS message never becomes the primary
/// user-facing error.
fn generated_read_error_code(kind: std::io::ErrorKind) -> &'static str {
    match kind {
        std::io::ErrorKind::NotFound => "generated_missing",
        std::io::ErrorKind::PermissionDenied => "generated_permission",
        std::io::ErrorKind::InvalidData => "generated_unreadable",
        _ => "generated_read_error",
    }
}

/// Environment keys and executable tokens of the database records rendered for
/// `kind`. Generated POSIX files encode environment entries and the executable
/// as adjacent quoted tokens, so knowing the exact keys and executable tokens
/// lets the masker find the real command boundary even when a path contains `=`
/// or a key itself contains `=`, and lets it fall back safely when a stale file
/// no longer matches the database. Only executable tokens are collected (never
/// fixed arguments, which are not needed to find the boundary). Missing or
/// unreadable databases return `None` and callers use the conservative content
/// masker.
fn generated_mask_context(
    paths: &AppPaths,
    kind: &ShellKind,
) -> Option<(Vec<String>, Vec<String>)> {
    let database = Database::open_read_only(paths.root.join("aliases.db")).ok()?;
    let aliases = database.list_aliases().ok()?;
    let mut keys = std::collections::BTreeSet::new();
    let mut commands = std::collections::BTreeSet::new();
    for alias in aliases {
        if !alias.shells.contains(kind) {
            continue;
        }
        keys.extend(alias.environment.into_keys());
        // Only the executable token marks the command boundary; fixed
        // arguments are never needed for boundary detection and including
        // them could prematurely stop masking if a stale env value happened
        // to equal one.
        commands.insert(alias.executable);
    }
    Some((keys.into_iter().collect(), commands.into_iter().collect()))
}

#[tauri::command(async)]
pub fn generated_preview(shell: String) -> Result<String, String> {
    let kind = shell_from_str(&shell)?;
    if matches!(kind, ShellKind::Fish | ShellKind::PosixSh) {
        return Err("generated_unsupported_shell".into());
    }
    let paths = AppPaths::discover(None);
    let path = paths.generated_path(shell_kind_to_str(&kind));
    match std::fs::read(&path) {
        Ok(bytes) => {
            let content =
                String::from_utf8(bytes).map_err(|_| format!("generated_unreadable:{shell}"))?;
            // Preview is display output: sensitive environment assignments are
            // masked in place while headers, checksum, quoting and
            // non-sensitive values stay byte-for-byte identical. The generated
            // file on disk is never rewritten.
            match generated_mask_context(&paths, &kind) {
                Some((keys, commands)) => Ok(
                    aliasmgr_core::shells::common::mask_generated_environment_with_context(
                        &content, &kind, &keys, &commands,
                    ),
                ),
                None => Ok(aliasmgr_core::shells::common::mask_generated_environment(
                    &content, &kind,
                )),
            }
        }
        Err(error) => {
            // Return a stable code instead of the raw OS error ("os error 3").
            // The UI maps the code to localized, actionable copy.
            let code = generated_read_error_code(error.kind());
            Err(format!("{code}:{shell}"))
        }
    }
}

#[tauri::command]
pub fn reload_command(shell: String) -> Result<String, String> {
    let kind = shell_from_str(&shell)?;
    let paths = AppPaths::discover(None);
    Ok(aliasmgr_core::sync::reload_command(&paths.root, &kind))
}

/// Stable code for a sync orchestration failure. The UI translates the code;
/// raw OS text is only kept in per-shell detail, never as the headline.
fn sync_error_code(error: &aliasmgr_core::error::AliasError) -> String {
    use aliasmgr_core::error::AliasError;
    let code = match error {
        AliasError::Io(io) => match io.kind() {
            std::io::ErrorKind::NotFound => "sync_missing",
            std::io::ErrorKind::PermissionDenied => "sync_permission",
            _ => "sync_io",
        },
        AliasError::Config(_) => "sync_config",
        AliasError::Database(_) => "sync_database",
        AliasError::LockTimeout => "sync_locked",
        AliasError::UnsafePath => "sync_unsafe",
        _ => "sync_failed",
    };
    code.to_string()
}

/// Stable code for a loader install/uninstall failure.
fn loader_error_code(error: &aliasmgr_core::error::AliasError) -> String {
    aliasmgr_core::integration::loader_error_code(error).to_string()
}

/// Serializable per-shell sync outcome for the Sync page.
#[derive(Debug, Clone, Serialize)]
pub struct SyncShellResultDto {
    pub shell: String,
    pub status: String,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub generated_path: String,
    pub reload_command: String,
    pub loader_installed: bool,
    /// Stable `loader_*` code when the loader could not be verified.
    pub loader_error_code: Option<String>,
}

/// Serializable result of a full sync triggered from the GUI.
#[derive(Debug, Clone, Serialize)]
pub struct SyncRunDto {
    pub revision: i64,
    pub failed: bool,
    pub results: Vec<SyncShellResultDto>,
}

fn shell_status_str(status: &aliasmgr_core::model::ShellStatus) -> &'static str {
    use aliasmgr_core::model::ShellStatus;
    match status {
        ShellStatus::Ok => "ok",
        ShellStatus::Stale => "stale",
        ShellStatus::Failed => "failed",
        ShellStatus::LoaderMissing => "loader_missing",
        ShellStatus::Unknown => "unknown",
    }
}

/// Tauri command: generate every referenced shell's definition file.
///
/// Uses the same core orchestration as `aliasmgr sync`, so the target-shell
/// set and monotonic revision rules cannot drift between front ends.
#[tauri::command(async)]
pub fn sync_aliases() -> Result<SyncRunDto, String> {
    let paths = AppPaths::discover(None);
    let run = aliasmgr_core::sync::sync_config_dir_collect_io(&paths.root)
        .map_err(|error| sync_error_code(&error))?;
    Ok(sync_run_dto(&paths, &run))
}

/// Serializable outcome of installing a shell loader block.
#[derive(Debug, Clone, Serialize)]
pub struct LoaderInstallDto {
    pub shell: String,
    pub target: String,
    pub changed: bool,
    pub installed: bool,
}

/// Tauri command: install the marked loader block for one shell.
///
/// Delegates path resolution and profile editing to
/// `aliasmgr_core::integration`, which is the same code the CLI uses. The
/// install is rollback-protected: if the profile write fails after a backup
/// was created (or after older backups were rotated), the profile bytes and
/// the backup directory are restored before the stable error code is returned.
#[tauri::command(async)]
pub fn shell_install(shell: String) -> Result<LoaderInstallDto, String> {
    let paths = AppPaths::discover(None);
    // Doctor's loader install has no enable-intent follow-up (enabling is a
    // separate shell setup action), so the closure is a no-op; wrapping it
    // still gives the loader write the rollback guarantee for backup/profile
    // failures.
    let (outcome, ()) = aliasmgr_core::integration::install_loader_with_rollback(
        &paths,
        &shell,
        |_config, _outcome| Ok::<(), aliasmgr_core::error::AliasError>(()),
    )
    .map_err(|error| loader_error_code(&error))?;
    Ok(LoaderInstallDto {
        shell: outcome.shell,
        target: outcome.target.to_string_lossy().into_owned(),
        changed: outcome.changed,
        installed: outcome.installed,
    })
}

/// Serializable reason a per-shell loader action is refused before writing.
#[derive(Debug, Clone, Serialize)]
pub struct LoaderActionBlockerDto {
    /// `wsl_manual`, `loader_unavailable`, `loader_unsafe`,
    /// `loader_unreadable`, `loader_permission`, `loader_io` or `loader_config`.
    pub code: String,
    pub detail: String,
}

/// Serializable read-only impact preview for one shell loader action.
#[derive(Debug, Clone, Serialize)]
pub struct LoaderActionPlanDto {
    pub shell: String,
    /// `install_repair` or `uninstall`.
    pub action: String,
    pub target: Option<String>,
    /// `missing`, `valid`, `stale`, `other_config_root`, `unreadable`,
    /// `unsafe`, `unavailable` or `error`.
    pub current: String,
    /// Other shells resolving to the same profile path (shared-profile caveat).
    pub shared_with: Vec<String>,
    pub enabled: bool,
    pub detected: bool,
    pub wsl: bool,
    /// Expected managed block for install/repair (preview only).
    pub block: Option<String>,
    /// Safely paired block currently in the profile, if any.
    pub current_block: Option<String>,
    /// `none`, `write`, `replace` or `remove`.
    pub block_change: String,
    /// `Some(true)` enables, `Some(false)` disables, `None` leaves intent unchanged.
    pub enabled_change: Option<bool>,
    pub backup_dir: Option<String>,
    pub backup_keep: usize,
    pub backup_will_create: bool,
    pub blocked: Option<LoaderActionBlockerDto>,
}

/// Serializable result of a confirmed per-shell loader action.
#[derive(Debug, Clone, Serialize)]
pub struct LoaderActionOutcomeDto {
    pub shell: String,
    pub action: String,
    pub target: String,
    pub loader_changed: bool,
    /// `none`, `write`, `replace` or `remove` (actual change).
    pub block_change: String,
    pub loader_installed: bool,
    pub enabled: bool,
    pub enabled_changed: bool,
    pub backup_created: bool,
    pub backup_dir: Option<String>,
}

fn parse_loader_action(action: &str) -> Result<shell_setup::LoaderAction, String> {
    shell_setup::LoaderAction::parse(action)
        .ok_or_else(|| format!("unsupported loader action: {action}"))
}

/// Stable code for a loader action rejection so the UI localizes by code.
fn loader_action_error(error: &aliasmgr_core::error::AliasError) -> String {
    use aliasmgr_core::error::AliasError;
    match error {
        // WSL refusal / unavailable target from the shared plan.
        AliasError::ShellNotReady(_) => "loader_not_ready".to_string(),
        AliasError::ShellNotInstalled => "loader_unavailable".to_string(),
        _ => aliasmgr_core::integration::loader_error_code(error).to_string(),
    }
}

/// Tauri command: preview a per-shell loader install/repair or removal without
/// writing anything. The frontend must show this impact and obtain explicit
/// confirmation before calling [`shell_loader_apply`].
#[tauri::command(async)]
pub fn shell_loader_plan(shell: String, action: String) -> Result<LoaderActionPlanDto, String> {
    let kind = shell_from_str(&shell)?;
    let action = parse_loader_action(&action)?;
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    let plan = shell_setup::plan_loader_action(&config, &paths, &kind, action)
        .map_err(|error| loader_action_error(&error))?;
    Ok(LoaderActionPlanDto {
        shell: shell_kind_to_str(&plan.kind).to_owned(),
        action: plan.action.as_str().to_owned(),
        target: plan
            .target
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        current: plan.current.as_str().to_owned(),
        shared_with: plan
            .shared_with
            .iter()
            .map(shell_kind_to_str)
            .map(str::to_owned)
            .collect(),
        enabled: plan.enabled,
        detected: plan.detected,
        wsl: plan.wsl,
        block: plan.block,
        current_block: plan.current_block,
        block_change: plan.block_change.as_str().to_owned(),
        enabled_change: plan.enabled_change,
        backup_dir: plan
            .backup
            .directory
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        backup_keep: plan.backup.keep,
        backup_will_create: plan.backup.will_create,
        blocked: plan.blocked.map(|blocker| LoaderActionBlockerDto {
            code: blocker.code,
            detail: blocker.detail,
        }),
    })
}

/// Tauri command: confirmed per-shell loader action. Mirrors the CLI ordering
/// (`shell install` enables after a successful loader write; `shell uninstall`
/// removes the loader then disables). Only the marked block, `shells.enabled`
/// and (when uninstall disables a detected shell) `shells.seen` change; the
/// database, generated files and user targets are untouched.
///
/// Install/repair is rollback-protected: if saving `shells.enabled` fails,
/// the profile and any backup created or rotated by this call are restored.
/// Uninstall still cannot roll back a completed loader removal when the
/// following disable write fails; in that case this returns a stable error
/// while the removal remains applied, and the frontend keeps the dialog error
/// and refreshes `shell_status` so the partial state stays visible.
#[tauri::command(async)]
pub fn shell_loader_apply(shell: String, action: String) -> Result<LoaderActionOutcomeDto, String> {
    let kind = shell_from_str(&shell)?;
    let action = parse_loader_action(&action)?;
    let paths = AppPaths::discover(None);
    let outcome = shell_setup::apply_loader_action(&paths, &kind, action)
        .map_err(|error| loader_action_error(&error))?;
    Ok(LoaderActionOutcomeDto {
        shell: shell_kind_to_str(&outcome.kind).to_owned(),
        action: outcome.action.as_str().to_owned(),
        target: outcome.target.to_string_lossy().into_owned(),
        loader_changed: outcome.loader_changed,
        block_change: outcome.block_change.as_str().to_owned(),
        loader_installed: outcome.loader_installed,
        enabled: outcome.enabled,
        enabled_changed: outcome.enabled_changed,
        backup_created: outcome.backup_created,
        backup_dir: outcome
            .backup_dir
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
    })
}

/// One detected/configured shell as shown by the first-run wizard, the startup
/// banner and the Settings shell panel.
#[derive(Debug, Clone, Serialize)]
pub struct ShellStatusDto {
    pub shell: String,
    pub detected: bool,
    pub executable: Option<String>,
    /// `manual`, `path`, `known_path`, `wsl` or `not_found`.
    pub source: String,
    pub version: Option<String>,
    pub wsl: bool,
    pub enabled: bool,
    /// `installed`, `missing`, `unavailable` or `error`.
    pub loader_status: String,
    pub loader_target: Option<String>,
    pub loader_error: Option<String>,
    pub loader_error_code: Option<String>,
    /// Next step for a setup UI: `enable`, `install_loader`, `needs_path` or
    /// `wsl_manual`.
    pub action: String,
}

/// Startup summary used by the GUI; it never writes configuration.
#[derive(Debug, Clone, Serialize)]
pub struct ShellStartupStateDto {
    /// True only for a brand-new configuration (no `config.toml`). Skipping the
    /// first-run wizard persists an empty configuration, so the full wizard is
    /// not shown again on every launch.
    pub first_run: bool,
    pub auto_sync: bool,
    pub shells: Vec<ShellStatusDto>,
    /// Enabled shells whose loader block is missing, unavailable or invalid.
    pub invalid_enabled: Vec<String>,
    /// Detected non-WSL shells the user has not enabled yet.
    pub newly_detected: Vec<String>,
}

/// Read-only setup plan plus the exact loader block that would be written.
#[derive(Debug, Clone, Serialize)]
pub struct ShellSetupPlanDto {
    pub shell: String,
    pub detected: bool,
    pub executable: Option<String>,
    pub source: String,
    pub version: Option<String>,
    pub wsl: bool,
    pub enabled: bool,
    pub action: String,
    pub loader_status: String,
    pub loader_target: Option<String>,
    pub loader_error: Option<String>,
    pub loader_error_code: Option<String>,
    /// Preview target (`profile`/RC) and managed block; both `None` when this
    /// platform has no resolvable profile until a path is supplied.
    pub preview_target: Option<String>,
    pub loader_block: Option<String>,
    /// Default profile path used to prefill a manual-path prompt.
    pub default_profile: Option<String>,
}

/// Per-step result of a confirmed setup: configuration intent, loader block,
/// sync and the reload guidance. Failures stay visible instead of claiming the
/// integration is healthy.
#[derive(Debug, Clone, Serialize)]
pub struct ShellSetupOutcomeDto {
    pub shell: String,
    pub enabled: bool,
    pub executable: Option<String>,
    pub loader_target: Option<String>,
    pub loader_changed: bool,
    pub loader_installed: bool,
    pub loader_error: Option<String>,
    pub loader_error_code: Option<String>,
    pub sync: Option<SyncRunDto>,
    pub sync_error: Option<String>,
    pub warnings: Vec<String>,
    pub reload_command: Option<String>,
}

/// Reason a target shell cannot load aliases yet, mirroring core preflight.
#[derive(Debug, Clone, Serialize)]
pub struct AliasShellProblemDto {
    pub shell: String,
    /// `shell_disabled`, `loader_missing` or a `loader_*` code.
    pub code: String,
    pub message: String,
    pub loader_target: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AliasPreflightDto {
    pub ok: bool,
    pub problems: Vec<AliasShellProblemDto>,
}

/// Result of an automatic post-write sync. `attempted=false` explains why no
/// sync ran; an attempted sync always reports either a run or an error.
#[derive(Debug, Clone, Serialize)]
pub struct AutoSyncDto {
    pub attempted: bool,
    pub skipped_reason: Option<String>,
    pub run: Option<SyncRunDto>,
    pub error: Option<String>,
    pub error_code: Option<String>,
}

impl AutoSyncDto {
    fn skipped(reason: &str) -> Self {
        Self {
            attempted: false,
            skipped_reason: Some(reason.to_owned()),
            run: None,
            error: None,
            error_code: None,
        }
    }
}

/// Structured create/update result. A blocked preflight saves nothing and
/// keeps the caller's draft intact.
#[derive(Debug, Clone, Serialize)]
pub struct SaveAliasResult {
    pub saved: bool,
    pub alias: Option<AliasDto>,
    pub preflight: AliasPreflightDto,
    pub auto_sync: AutoSyncDto,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeleteAliasResult {
    pub deleted: bool,
    pub auto_sync: AutoSyncDto,
}

fn canonical_shells(shells: &[ShellKind]) -> Vec<ShellKind> {
    SUPPORTED_SHELLS
        .iter()
        .filter(|kind| shells.contains(kind))
        .cloned()
        .collect()
}

fn parse_enabled_shells(values: &[String]) -> Result<Vec<ShellKind>, String> {
    values
        .iter()
        .map(|value| shell_from_str(value))
        .collect::<Result<Vec<_>, _>>()
}

fn non_empty_path(value: Option<String>) -> Option<PathBuf> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn loader_status_str(status: &LoaderStatus) -> &'static str {
    status.as_str()
}

fn shell_statuses(paths: &AppPaths, config: &AppConfig) -> Result<Vec<ShellStatusDto>, String> {
    let installations = detection::detect_shells(config);
    installations
        .iter()
        .map(|installation| {
            let plan = shell_setup::plan_shell_setup_with_installation(
                config,
                paths,
                &installation.kind,
                installation,
                None,
                None,
            )
            .map_err(|error| error.to_string())?;
            let (loader_error, loader_error_code) = match &plan.loader_status {
                LoaderStatus::Error { code, detail } => (Some(detail.clone()), Some(code.clone())),
                _ => (None, None),
            };
            Ok(ShellStatusDto {
                shell: shell_kind_to_str(&installation.kind).to_owned(),
                detected: installation.detected,
                executable: installation
                    .executable
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                source: installation.source.as_str().to_owned(),
                version: installation.version.clone(),
                wsl: installation.wsl,
                enabled: plan.enabled,
                loader_status: loader_status_str(&plan.loader_status).to_owned(),
                loader_target: plan
                    .loader_target
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                loader_error,
                loader_error_code,
                action: plan.action.as_str().to_owned(),
            })
        })
        .collect()
}

fn current_shell_config(paths: &AppPaths) -> Result<AppConfig, String> {
    paths.load_config().map_err(|error| error.to_string())
}

/// True when the currently detected executable was already dismissed for this
/// shell. Disabling a shell records the same snapshot, so it is not offered
/// again immediately; a reinstall at a different path prompts once more.
fn shell_prompt_dismissed(config: &AppConfig, status: &ShellStatusDto) -> bool {
    status.executable.as_deref().is_some_and(|executable| {
        config
            .shells
            .seen
            .get(&status.shell)
            .is_some_and(|seen| seen == executable)
    })
}

/// Tauri command: list all four supported shells with detection, user intent
/// and live loader status. Read-only; never writes configuration or profiles.
#[tauri::command(async)]
pub fn shell_status() -> Result<Vec<ShellStatusDto>, String> {
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    shell_statuses(&paths, &config)
}

/// Tauri command: startup shell state. A missing `config.toml` means a fresh
/// install and enables the one-time first-run panel; later launches only report
/// invalid enabled loaders and newly detected shells.
#[tauri::command(async)]
pub fn shell_startup_state() -> Result<ShellStartupStateDto, String> {
    let paths = AppPaths::discover(None);
    let config_exists = paths.config_file().exists();
    let config = current_shell_config(&paths)?;
    let shells = shell_statuses(&paths, &config)?;
    let enabled = shell_setup::enabled_shells(&config);
    let invalid_enabled = enabled
        .iter()
        .filter(|kind| {
            let key = shell_kind_to_str(kind);
            shells
                .iter()
                .find(|status| status.shell == key)
                .map(|status| !status.detected || status.loader_status != "installed")
                .unwrap_or(true)
        })
        .map(|kind| shell_kind_to_str(kind).to_owned())
        .collect();
    let newly_detected = shells
        .iter()
        .filter(|status| {
            status.detected
                && !status.enabled
                && !status.wsl
                && !shell_prompt_dismissed(&config, status)
        })
        .map(|status| status.shell.clone())
        .collect();
    Ok(ShellStartupStateDto {
        first_run: !config_exists && enabled.is_empty(),
        auto_sync: config.runtime.auto_sync,
        shells,
        invalid_enabled,
        newly_detected,
    })
}

/// Tauri command: persist the user's enabled intent atomically. It does not
/// install loaders or write generated files; confirmed setup uses
/// [`shell_setup_apply`]. Unsupported values are rejected by core validation.
#[tauri::command(async)]
pub fn shell_set_enabled(shells: Vec<String>) -> Result<Vec<ShellStatusDto>, String> {
    let paths = AppPaths::discover(None);
    let requested = parse_enabled_shells(&shells)?;
    shell_setup::set_enabled_shells(&paths, &requested).map_err(|error| error.to_string())?;
    let config = current_shell_config(&paths)?;
    shell_statuses(&paths, &config)
}

/// Tauri command: add or remove one shell by re-reading the shared config, so
/// a shell enabled by another entry point is never dropped by a stale list.
/// Disabling also records the detected executable in `shells.seen` to stop the
/// startup prompt from re-offering it.
#[tauri::command(async)]
pub fn shell_set_shell_enabled(
    shell: String,
    enabled: bool,
) -> Result<Vec<ShellStatusDto>, String> {
    let kind = shell_from_str(&shell)?;
    let paths = AppPaths::discover(None);
    shell_setup::set_shell_enabled(&paths, &kind, enabled).map_err(|error| error.to_string())?;
    let config = current_shell_config(&paths)?;
    shell_statuses(&paths, &config)
}

/// Tauri command: persist that the user dismissed the enable prompt for the
/// current executable of these shells. A later executable change prompts again.
#[tauri::command(async)]
pub fn shell_dismiss_detected(shells: Vec<String>) -> Result<Vec<ShellStatusDto>, String> {
    let requested = parse_enabled_shells(&shells)?;
    let paths = AppPaths::discover(None);
    shell_setup::mark_shells_seen(&paths, &requested).map_err(|error| error.to_string())?;
    let config = current_shell_config(&paths)?;
    shell_statuses(&paths, &config)
}

/// Validate typed executable/profile overrides before planning or applying a
/// shell setup. Returns stable `setup_*` codes the editor localizes next to the
/// offending field; empty values and the clear sentinel mean "use defaults".
fn validate_shell_path_overrides(
    executable: Option<&str>,
    profile: Option<&str>,
) -> Result<(), String> {
    let check_absolute = |label: &str, raw: &str| -> Result<PathBuf, String> {
        let path = aliasmgr_core::config::expand_home_path(std::path::Path::new(raw));
        if !path.is_absolute() {
            return Err(format!(
                "setup_config: {label} must be absolute (a leading ~ is expanded): {raw}"
            ));
        }
        Ok(path)
    };
    let is_real =
        |value: &str| !value.is_empty() && value != aliasmgr_core::shell_setup::CLEAR_OVERRIDE;
    if let Some(raw) = executable.map(str::trim).filter(|value| is_real(value)) {
        let path = check_absolute("executable path", raw)?;
        if !path.is_file() {
            return Err(format!("setup_executable_missing: {}", path.display()));
        }
    }
    if let Some(raw) = profile.map(str::trim).filter(|value| is_real(value)) {
        let path = check_absolute("profile path", raw)?;
        if path.exists() {
            if !path.is_file() {
                return Err(format!("setup_profile_missing: {}", path.display()));
            }
        } else if !path.parent().is_some_and(|parent| parent.is_dir()) {
            return Err(format!("setup_profile_missing: {}", path.display()));
        }
    }
    Ok(())
}

/// Tauri command: preview one shell setup without writing anything.
#[tauri::command(async)]
pub fn shell_setup_plan(
    shell: String,
    executable: Option<String>,
    profile: Option<String>,
) -> Result<ShellSetupPlanDto, String> {
    let kind = shell_from_str(&shell)?;
    validate_shell_path_overrides(executable.as_deref(), profile.as_deref())?;
    let executable = non_empty_path(executable);
    let profile = non_empty_path(profile);
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    let plan = shell_setup::plan_shell_setup(
        &config,
        &paths,
        &kind,
        executable.as_deref(),
        profile.as_deref(),
    )
    .map_err(setup_error)?;
    // The plan is a preview; the shell status list already reports the probed
    // version and this avoids a second bounded probe for every preview.
    let version = None;
    let preview = shell_setup::preview_loader(
        &config,
        &paths,
        &kind,
        executable.as_deref(),
        profile.as_deref(),
    )
    .map_err(setup_error)?;
    // Resolve the hint from the effective plan (unsaved overrides/clear
    // sentinels included), not from the persisted config, so "use default"
    // previews the platform default immediately.
    let default_profile = plan
        .loader_target
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let (loader_error, loader_error_code) = match &plan.loader_status {
        LoaderStatus::Error { code, detail } => (Some(detail.clone()), Some(code.clone())),
        _ => (None, None),
    };
    Ok(ShellSetupPlanDto {
        shell: shell_kind_to_str(&plan.kind).to_owned(),
        detected: plan.detected,
        executable: plan
            .executable
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        source: plan.source.as_str().to_owned(),
        version,
        wsl: plan.wsl,
        enabled: plan.enabled,
        action: plan.action.as_str().to_owned(),
        loader_status: loader_status_str(&plan.loader_status).to_owned(),
        loader_target: plan
            .loader_target
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        loader_error,
        loader_error_code,
        preview_target: preview
            .as_ref()
            .map(|preview| preview.target.to_string_lossy().into_owned()),
        loader_block: preview.map(|preview| preview.block),
        default_profile,
    })
}

/// Stable prefix for setup rejections so the UI can localize the reason.
fn setup_error(error: aliasmgr_core::error::AliasError) -> String {
    use aliasmgr_core::error::AliasError;
    let code = match &error {
        AliasError::ShellNotReady(_) => "setup_not_ready",
        AliasError::ShellNotInstalled => "setup_unsupported",
        AliasError::Config(_) => "setup_config",
        AliasError::UnsafePath => "setup_unsafe",
        AliasError::Io(io) => match io.kind() {
            std::io::ErrorKind::PermissionDenied => "setup_permission",
            std::io::ErrorKind::NotFound => "setup_missing",
            _ => "setup_io",
        },
        _ => "setup_failed",
    };
    format!("{code}: {error}")
}

fn sync_run_dto(paths: &AppPaths, run: &SyncRun) -> SyncRunDto {
    SyncRunDto {
        revision: run.revision,
        failed: run.failed(),
        results: run
            .results
            .iter()
            .map(|result| SyncShellResultDto {
                shell: shell_kind_to_str(&result.shell).to_owned(),
                status: shell_status_str(&result.status).to_owned(),
                error: result.error.clone(),
                error_code: result.error_code.clone(),
                generated_path: result.generated_path.to_string_lossy().into_owned(),
                reload_command: sync::reload_command(&paths.root, &result.shell),
                loader_installed: result.loader_installed,
                loader_error_code: result.loader_error_code.clone(),
            })
            .collect(),
    }
}

/// Tauri command: confirmed setup. Persists enabled intent and path overrides,
/// installs the loader, then syncs that shell once. The caller must have shown
/// a preview and obtained confirmation first.
#[tauri::command(async)]
pub fn shell_setup_apply(
    shell: String,
    executable: Option<String>,
    profile: Option<String>,
) -> Result<ShellSetupOutcomeDto, String> {
    let kind = shell_from_str(&shell)?;
    validate_shell_path_overrides(executable.as_deref(), profile.as_deref())?;
    let options = ShellSetupOptions {
        executable: non_empty_path(executable),
        profile: non_empty_path(profile),
        sync: true,
    };
    let paths = AppPaths::discover(None);
    let outcome = shell_setup::apply_shell_setup(&paths, &kind, &options).map_err(setup_error)?;
    let reload_command = outcome
        .sync
        .as_ref()
        .map(|_| sync::reload_command(&paths.root, &outcome.kind));
    Ok(ShellSetupOutcomeDto {
        shell: shell_kind_to_str(&outcome.kind).to_owned(),
        enabled: outcome.enabled,
        executable: outcome
            .executable
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        loader_target: outcome
            .loader_target
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        loader_changed: outcome.loader_changed,
        loader_installed: outcome.loader_installed,
        loader_error: outcome.loader_error,
        loader_error_code: outcome.loader_error_code,
        sync: outcome.sync.as_ref().map(|run| sync_run_dto(&paths, run)),
        sync_error: outcome.sync_error,
        warnings: outcome.warnings,
        reload_command,
    })
}

/// Tauri command: dismiss the first-run wizard. A fresh configuration is
/// written with an empty `shells.enabled`, so the next launch shows only a
/// compact "not configured" notice instead of the full wizard. An existing
/// configuration is never modified.
#[tauri::command(async)]
pub fn shell_setup_skip() -> Result<(), String> {
    let paths = AppPaths::discover(None);
    if !paths.config_file().exists() {
        shell_setup::set_enabled_shells(&paths, &[]).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn preflight_for(
    paths: &AppPaths,
    config: &AppConfig,
    shells: &[ShellKind],
) -> Result<AliasPreflightDto, String> {
    let problems = shell_setup::shell_readiness_problems(config, paths, shells)
        .map_err(|error| error.to_string())?;
    Ok(AliasPreflightDto {
        ok: problems.is_empty(),
        problems: problems
            .into_iter()
            .map(|problem| AliasShellProblemDto {
                shell: shell_kind_to_str(&problem.kind).to_owned(),
                code: problem.code.to_owned(),
                message: problem.message,
                loader_target: problem
                    .loader_target
                    .map(|path| path.to_string_lossy().into_owned()),
            })
            .collect(),
    })
}

/// Tauri command: preflight target shells without writing. The save commands
/// run the same check; this exposes it so the wizard can explain a shell that
/// is disabled, missing a loader, or not installed.
#[tauri::command(async)]
pub fn preflight_alias_shells(shells: Vec<String>) -> Result<AliasPreflightDto, String> {
    let requested = parse_enabled_shells(&shells)?;
    let paths = AppPaths::discover(None);
    let config = current_shell_config(&paths)?;
    preflight_for(&paths, &config, &requested)
}

fn auto_sync_after_write(paths: &AppPaths, affected: &[ShellKind]) -> AutoSyncDto {
    let shells = canonical_shells(affected);
    let config = match paths.load_config() {
        Ok(config) => config,
        Err(error) => {
            return AutoSyncDto {
                attempted: true,
                skipped_reason: None,
                run: None,
                error: Some(format!(
                    "database changes were saved, but the configuration could not be read: {error}"
                )),
                error_code: Some("sync_config".into()),
            }
        }
    };
    if !config.runtime.auto_sync {
        return AutoSyncDto::skipped("disabled");
    }
    if shells.is_empty() {
        return AutoSyncDto::skipped("no_shells");
    }
    match sync::sync_shells(&paths.root, &shells) {
        Ok(run) => AutoSyncDto {
            attempted: true,
            skipped_reason: None,
            run: Some(sync_run_dto(paths, &run)),
            error: None,
            error_code: None,
        },
        Err(error) => AutoSyncDto {
            attempted: true,
            skipped_reason: None,
            run: None,
            error: Some(format!(
                "database changes were saved, but sync failed: {error}"
            )),
            error_code: Some(sync_error_code(&error)),
        },
    }
}

/// A confirmed import is a batch write: sync every referenced shell once.
fn auto_sync_full(paths: &AppPaths) -> AutoSyncDto {
    let config = match paths.load_config() {
        Ok(config) => config,
        Err(error) => {
            return AutoSyncDto {
                attempted: true,
                skipped_reason: None,
                run: None,
                error: Some(format!(
                    "imported records were saved, but the configuration could not be read: {error}"
                )),
                error_code: Some("sync_config".into()),
            }
        }
    };
    if !config.runtime.auto_sync {
        return AutoSyncDto::skipped("disabled");
    }
    match sync::sync_config_dir_collect_io(&paths.root) {
        Ok(run) => AutoSyncDto {
            attempted: true,
            skipped_reason: None,
            run: Some(sync_run_dto(paths, &run)),
            error: None,
            error_code: None,
        },
        Err(error) => AutoSyncDto {
            attempted: true,
            skipped_reason: None,
            run: None,
            error: Some(format!(
                "imported records were saved, but sync failed: {error}"
            )),
            error_code: Some(sync_error_code(&error)),
        },
    }
}

fn existing_alias_map(database: &Database) -> Result<BTreeMap<String, AliasRecord>, String> {
    database
        .list_aliases()
        .map_err(|error| error.to_string())
        .map(|aliases| {
            aliases
                .into_iter()
                .map(|alias| (alias.name.clone(), alias))
                .collect()
        })
}

fn import_path(path: &std::path::Path, allow_relative_paths: bool) -> Result<ImportReport, String> {
    // Preview/confirm evaluation only reads existing aliases; a missing
    // database means there is nothing to conflict with yet.
    let existing = match existing_database()? {
        Some(database) => existing_alias_map(&database)?,
        None => BTreeMap::new(),
    };
    let is_toml = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
    let parsed = if is_toml {
        transfer::read_toml_detailed(path)
    } else {
        transfer::read_json_detailed(path)
    }
    .map_err(|error| error.to_string())?;
    transfer::import_records_with_policy_and_warnings(
        parsed.records,
        &existing,
        ConflictStrategy::Ask,
        allow_relative_paths,
        parsed.warnings,
    )
    .map_err(|error| error.to_string())
}

/// Resolve the in-memory export format from the caller's filename. Any
/// non-`.toml` name is treated as JSON, matching the file-based importer.
fn content_import_parsed(content: &str, filename: &str) -> Result<transfer::ParsedImport, String> {
    let is_toml = std::path::Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
    let parsed = if is_toml {
        transfer::parse_toml_import(content)
    } else {
        transfer::parse_json_import(content)
    };
    parsed.map_err(|error| error.to_string())
}

fn evaluate_content_import(
    content: &str,
    filename: &str,
    existing: &BTreeMap<String, AliasRecord>,
    allow_relative_paths: bool,
) -> Result<ImportReport, String> {
    let parsed = content_import_parsed(content, filename)?;
    transfer::import_records_with_policy_and_warnings(
        parsed.records,
        existing,
        ConflictStrategy::Ask,
        allow_relative_paths,
        parsed.warnings,
    )
    .map_err(|error| error.to_string())
}

/// Shared `runtime.allow_relative_paths` switch for import validation. A
/// missing or invalid config falls back to the conservative default (false).
fn import_allow_relative_paths(paths: &AppPaths) -> bool {
    paths
        .load_config()
        .map(|config| config.runtime.allow_relative_paths)
        .unwrap_or(false)
}

/// Tauri command: validate pasted/dropped import content without persisting it.
///
/// The existing-alias set is read through a read-only connection and a missing
/// database is treated as empty, so previewing never creates or writes files.
#[tauri::command(async)]
pub fn import_preview_content(
    content: String,
    filename: String,
) -> Result<ImportPreviewDto, String> {
    let paths = AppPaths::discover(None);
    let database_path = paths.root.join("aliases.db");
    let existing = if database_path.exists() {
        let database =
            Database::open_read_only(&database_path).map_err(|error| error.to_string())?;
        existing_alias_map(&database)?
    } else {
        BTreeMap::new()
    };
    evaluate_content_import(
        &content,
        &filename,
        &existing,
        import_allow_relative_paths(&paths),
    )
    .map(|report| import_dto(report.into_public(), AutoSyncDto::skipped("preview")))
}

/// Tauri command: evaluate and atomically persist pasted/dropped import content.
/// A confirmed import is a batch write: sync once when auto-sync is enabled.
/// Preview never syncs.
#[tauri::command(async)]
pub fn import_confirm_content(
    content: String,
    filename: String,
) -> Result<ImportPreviewDto, String> {
    let paths = AppPaths::discover(None);
    let database = database()?;
    let existing = existing_alias_map(&database)?;
    let report = evaluate_content_import(
        &content,
        &filename,
        &existing,
        import_allow_relative_paths(&paths),
    )?;
    database
        .insert_aliases_atomic(&report.accepted_records)
        .map_err(|error| error.to_string())?;
    let auto_sync = if report.accepted_records.is_empty() {
        AutoSyncDto::skipped("no_changes")
    } else {
        auto_sync_full(&paths)
    };
    Ok(import_dto(report.into_public(), auto_sync))
}

/// Maximum size of a file selected through the native import picker. 16 MiB
/// is far above normal alias exports while bounding memory for accidental
/// picks.
const MAX_IMPORT_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Serializable file content returned by the native import picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PickedImportFileDto {
    pub name: String,
    pub content: String,
}

fn is_importable_file_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".json") || lower.ends_with(".toml")
}

fn read_picked_import_file_with_limit(
    path: &std::path::Path,
    max_bytes: u64,
) -> Result<PickedImportFileDto, String> {
    use std::io::Read;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| "import_unreadable: invalid file name".to_string())?;
    if !is_importable_file_name(&name) {
        return Err(format!("import_invalid_file:{name}"));
    }
    let file =
        std::fs::File::open(path).map_err(|error| format!("import_unreadable:{name}: {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("import_unreadable:{name}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("import_unreadable:{name}: not a regular file"));
    }
    if metadata.len() > max_bytes {
        return Err(format!("import_too_large:{name}"));
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes) as usize);
    let mut limited = file.take(max_bytes + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("import_unreadable:{name}: {error}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("import_too_large:{name}"));
    }
    let content = String::from_utf8(bytes)
        .map_err(|_| format!("import_unreadable:{name}: file is not valid UTF-8"))?;
    Ok(PickedImportFileDto { name, content })
}

fn read_picked_import_file(path: &std::path::Path) -> Result<PickedImportFileDto, String> {
    read_picked_import_file_with_limit(path, MAX_IMPORT_FILE_BYTES)
}

/// Tauri command: open the native file dialog for an import file and read it.
///
/// WebView2 does not show a system file chooser for a hidden
/// `<input type=file>.click()` from a button, so the dialog lives in Rust
/// (`rfd`). Returns `None` when the user cancels. The selected file is read
/// with extension, regular-file, 16 MiB size and strict UTF-8 checks. These are
/// stricter than the browser fallback (whose `File.text()` has no size cap and
/// replaces invalid UTF-8 instead of rejecting it); extension validation is
/// shared. Accepted content then goes through the existing
/// `import_preview_content` / `import_confirm_content` validation,
/// sensitive-environment filtering and conflict handling.
#[tauri::command(async)]
pub fn import_pick_file(window: tauri::Window) -> Result<Option<PickedImportFileDto>, String> {
    let dialog = rfd::FileDialog::new()
        .add_filter("Alias Manager import (JSON, TOML)", &["json", "toml"])
        .set_parent(&window);
    match dialog.pick_file() {
        Some(path) => read_picked_import_file(&path).map(Some),
        None => Ok(None),
    }
}

fn import_dto(
    report: aliasmgr_core::transfer::ImportReport,
    auto_sync: AutoSyncDto,
) -> ImportPreviewDto {
    ImportPreviewDto {
        imported: report.imported,
        skipped: report.skipped,
        warnings: report.warnings,
        unsupported: report.unsupported,
        auto_sync,
    }
}

#[tauri::command(async)]
pub fn import_preview(file: String) -> Result<ImportPreviewDto, String> {
    let paths = AppPaths::discover(None);
    import_path(
        std::path::Path::new(&file),
        import_allow_relative_paths(&paths),
    )
    .map(|report| import_dto(report.into_public(), AutoSyncDto::skipped("preview")))
}

#[tauri::command(async)]
pub fn import_confirm(file: String) -> Result<ImportPreviewDto, String> {
    let paths = AppPaths::discover(None);
    let report = import_path(
        std::path::Path::new(&file),
        import_allow_relative_paths(&paths),
    )?;
    let database = database()?;
    database
        .insert_aliases_atomic(&report.accepted_records)
        .map_err(|error| error.to_string())?;
    let auto_sync = if report.accepted_records.is_empty() {
        AutoSyncDto::skipped("no_changes")
    } else {
        auto_sync_full(&paths)
    };
    Ok(import_dto(report.into_public(), auto_sync))
}

/// Write the shared CLI-compatible export file (format from the extension;
/// anything other than `.toml` is JSON). Sensitive environment variables are
/// omitted by the core exporter, exactly like `aliasmgr export`.
fn export_records_to_path(path: &std::path::Path, aliases: &[AliasRecord]) -> Result<(), String> {
    let normalized = if path.extension().is_none() {
        path.with_extension("json")
    } else {
        path.to_path_buf()
    };
    let is_toml = normalized
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
    if is_toml {
        transfer::export_toml(&normalized, aliases)
    } else {
        transfer::export_json(&normalized, aliases)
    }
    .map_err(|error| error.to_string())
}

/// Serializable result of a GUI export.
#[derive(Debug, Clone, Serialize)]
pub struct ExportOutcomeDto {
    pub path: String,
    pub count: usize,
}

/// Tauri command: export every alias through the native save dialog.
///
/// Reads the existing database read-only (a missing database exports an empty
/// file instead of being created). Returns `None` when the dialog is cancelled.
#[tauri::command(async)]
pub fn export_aliases(window: tauri::Window) -> Result<Option<ExportOutcomeDto>, String> {
    let paths = AppPaths::discover(None);
    let database_path = paths.root.join("aliases.db");
    let aliases = if database_path.exists() {
        let database =
            Database::open_read_only(&database_path).map_err(|error| error.to_string())?;
        database.list_aliases().map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    let dialog = rfd::FileDialog::new()
        .add_filter("Alias Manager export (JSON)", &["json"])
        .add_filter("Alias Manager export (TOML)", &["toml"])
        .set_file_name("aliases-export.json")
        .set_parent(&window);
    let Some(selected) = dialog.save_file() else {
        return Ok(None);
    };
    // A save-dialog result without an extension defaults to JSON.
    let target = if selected.extension().is_none() {
        selected.with_extension("json")
    } else {
        selected
    };
    export_records_to_path(&target, &aliases)?;
    Ok(Some(ExportOutcomeDto {
        path: target.to_string_lossy().into_owned(),
        count: aliases.len(),
    }))
}

/// Open the resolved config directory in the platform file manager. Used by
/// the aliases error state when the database cannot be loaded. The path is
/// resolved by AppPaths, never supplied by the frontend.
#[tauri::command(async)]
pub fn open_config_dir() -> Result<String, String> {
    open_config_dir_at(&AppPaths::discover(None).root)
}

/// Open `root` in the platform file manager. Errors carry the stable
/// `open_config_dir_failed: <path>: <reason>` prefix so the UI can show the
/// path the user needs to open manually instead of silently swallowing it.
fn open_config_dir_at(root: &std::path::Path) -> Result<String, String> {
    let display = root.to_string_lossy().into_owned();
    if !root.exists() {
        return Err(format!(
            "open_config_dir_failed: {display}: config directory does not exist"
        ));
    }
    let mut command = if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("explorer");
        command.arg(root);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(root);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(root);
        command
    };
    let mut child = command
        .spawn()
        .map_err(|error| format!("open_config_dir_failed: {display}: {error}"))?;
    if let Err(status) = check_launcher_status(&mut child) {
        return Err(format!(
            "open_config_dir_failed: {display}: launcher exited with {status}"
        ));
    }
    Ok(display)
}

/// Detect a launcher that fails immediately (for example `xdg-open` with no
/// desktop session). Only Unix launchers are polled: on Windows,
/// `explorer.exe <dir>` opens the folder and then commonly exits with status 1,
/// so a nonzero exit is not a failure there and spawn success is enough.
fn check_launcher_status(child: &mut std::process::Child) -> Result<(), std::process::ExitStatus> {
    #[cfg(windows)]
    {
        let _ = child;
        Ok(())
    }
    #[cfg(unix)]
    {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if !status.success() => return Err(status),
                Ok(Some(_)) => return Ok(()),
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                _ => return Ok(()),
            }
        }
    }
}

#[tauri::command(async)]
pub fn config_get() -> Result<SettingsDto, String> {
    let paths = AppPaths::discover(None);
    let config = paths.load_config().map_err(|error| error.to_string())?;
    Ok(SettingsDto {
        config_directory: paths.root.to_string_lossy().into_owned(),
        default_shell: config
            .runtime
            .default_shell
            .clone()
            .unwrap_or_else(|| "bash".into()),
        backup_keep: config.backups.rc_keep,
        log_keep: config.logs.keep_files,
        allow_relative_paths: config.runtime.allow_relative_paths,
        language: normalized_language(&config.runtime.language),
        auto_sync: config.runtime.auto_sync,
    })
}

#[tauri::command(async)]
pub fn config_save(settings: SettingsPatchDto) -> Result<SettingsDto, String> {
    // The config directory is resolved at startup and is read-only in the UI:
    // never create a different directory or report a save that did not happen.
    let paths = AppPaths::discover(None);
    if let Some(requested) = &settings.config_directory {
        let requested = PathBuf::from(requested);
        if requested != paths.root {
            return Err(format!("配置目录为只读，无法更改: {}", requested.display()));
        }
    }
    if let Some(language) = &settings.language {
        let language = language.trim();
        if language != "zh" && language != "en" {
            return Err(format!(
                "不支持的界面语言 / unsupported language: {} (expected \"zh\" or \"en\")",
                settings.language.as_deref().unwrap_or_default()
            ));
        }
    }
    // Merge the patch onto the current on-disk configuration so fields that
    // are not part of this request keep whatever another entry point wrote.
    let mut config = paths.load_config().map_err(|error| error.to_string())?;
    if let Some(backup_keep) = settings.backup_keep {
        config.backups.rc_keep = backup_keep;
    }
    if let Some(log_keep) = settings.log_keep {
        config.logs.keep_files = log_keep;
    }
    if let Some(default_shell) = &settings.default_shell {
        let default_shell = default_shell.trim().to_owned();
        config.runtime.default_shell = if default_shell.is_empty() {
            None
        } else {
            Some(default_shell)
        };
    }
    if let Some(allow_relative_paths) = settings.allow_relative_paths {
        config.runtime.allow_relative_paths = allow_relative_paths;
    }
    if let Some(language) = &settings.language {
        config.runtime.language = language.trim().to_owned();
    }
    if let Some(auto_sync) = settings.auto_sync {
        config.runtime.auto_sync = auto_sync;
    }
    // Shared validation bounds and default-shell/language rules.
    config.validate().map_err(|error| error.to_string())?;
    config.save(&paths).map_err(|error| error.to_string())?;
    Ok(settings_dto_from_config(&paths, &config))
}

fn settings_dto_from_config(
    paths: &AppPaths,
    config: &aliasmgr_core::config::AppConfig,
) -> SettingsDto {
    SettingsDto {
        config_directory: paths.root.to_string_lossy().into_owned(),
        default_shell: config
            .runtime
            .default_shell
            .clone()
            .unwrap_or_else(|| "bash".into()),
        backup_keep: config.backups.rc_keep,
        log_keep: config.logs.keep_files,
        allow_relative_paths: config.runtime.allow_relative_paths,
        language: normalized_language(&config.runtime.language),
        auto_sync: config.runtime.auto_sync,
    }
}

/// Serializable loader target row in the uninstall impact preview.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallLoaderTargetDto {
    pub shells: Vec<String>,
    pub target: String,
    /// `missing`, `present`, `shared`, `unsafe` or `unreadable`.
    pub state: String,
    pub will_remove_block: bool,
    pub will_backup: bool,
    pub backup_dir: Option<String>,
}

/// Serializable warning/blocker row in the uninstall impact preview.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallIssueDto {
    pub code: String,
    pub shell: Option<String>,
    pub path: Option<String>,
    pub detail: String,
}

/// Read-only impact preview built from the shared core uninstall plan.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPreviewDto {
    pub mode: String,
    pub loaders: Vec<UninstallLoaderTargetDto>,
    pub generated_files: Vec<String>,
    pub database: String,
    pub database_exists: bool,
    pub journal: String,
    pub journal_exists: bool,
    pub purge_deletions: Vec<String>,
    /// Core plan's retained data files (including `aliases.db.open.lock`),
    /// empty for purge plans. Front ends must not re-derive this list.
    pub retained_data_files: Vec<String>,
    pub retained_backups: Vec<String>,
    pub config_file: String,
    pub config_exists: bool,
    pub config_retained: bool,
    pub backup_keep: usize,
    pub target_files_never_deleted: bool,
    pub warnings: Vec<UninstallIssueDto>,
    pub blockers: Vec<UninstallIssueDto>,
    pub can_apply: bool,
}

fn uninstall_mode(purge: bool) -> aliasmgr_core::uninstall::UninstallMode {
    if purge {
        aliasmgr_core::uninstall::UninstallMode::Purge
    } else {
        aliasmgr_core::uninstall::UninstallMode::Retain
    }
}

fn uninstall_issue_dto(issue: &aliasmgr_core::uninstall::UninstallIssue) -> UninstallIssueDto {
    UninstallIssueDto {
        code: issue.code.clone(),
        shell: issue.shell.clone(),
        path: issue
            .path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        detail: issue.detail.clone(),
    }
}

fn uninstall_preview_dto(plan: &aliasmgr_core::uninstall::UninstallPlan) -> UninstallPreviewDto {
    UninstallPreviewDto {
        mode: plan.mode.as_str().to_string(),
        loaders: plan
            .loaders
            .iter()
            .map(|loader| UninstallLoaderTargetDto {
                shells: loader.shells.clone(),
                target: loader.target.to_string_lossy().into_owned(),
                state: loader.state.as_str().to_string(),
                will_remove_block: loader.will_remove_block,
                will_backup: loader.will_backup,
                backup_dir: loader
                    .backup_dir
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
            })
            .collect(),
        generated_files: plan
            .generated_files
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        database: plan.database.to_string_lossy().into_owned(),
        database_exists: plan.database_exists,
        journal: plan.journal.to_string_lossy().into_owned(),
        journal_exists: plan.journal_exists,
        purge_deletions: plan
            .purge_deletions
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        retained_data_files: plan
            .retained_data_files()
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        retained_backups: plan
            .retained_backups
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        config_file: plan.config_file.to_string_lossy().into_owned(),
        config_exists: plan.config_exists,
        config_retained: plan.config_retained,
        backup_keep: plan.backup_keep,
        target_files_never_deleted: plan.target_files_never_deleted,
        warnings: plan.warnings.iter().map(uninstall_issue_dto).collect(),
        blockers: plan.blockers.iter().map(uninstall_issue_dto).collect(),
        can_apply: plan.can_apply(),
    }
}

/// Read-only uninstall impact preview from the shared core plan. Never writes.
#[tauri::command(async)]
pub fn uninstall_preview(purge: bool) -> Result<UninstallPreviewDto, String> {
    let paths = AppPaths::discover(None);
    let plan = aliasmgr_core::uninstall::plan_uninstall_for(&paths, uninstall_mode(purge));
    Ok(uninstall_preview_dto(&plan))
}

/// Result of a confirmed uninstall. Post-apply failures (for example
/// `config_update_failed`) are returned as data rather than a command error:
/// loader blocks (and purge targets) may already be removed, so the GUI must
/// finish the flow and surface localized warnings instead of staying on the
/// review step with a raw English error (F2-04).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallConfirmDto {
    pub errors: Vec<UninstallIssueDto>,
}

/// Confirmed uninstall via the shared core plan/apply. Pre-apply loader
/// failures keep their stable `loader_*` code (matching the existing GUI
/// contract) and a blocked plan aborts before any profile or data file is
/// touched. Errors recorded after the apply started are returned in
/// [`UninstallConfirmDto::errors`].
#[tauri::command(async)]
pub fn uninstall_confirm(purge: bool) -> Result<UninstallConfirmDto, String> {
    let paths = AppPaths::discover(None);
    let report = aliasmgr_core::uninstall::apply_uninstall_for(&paths, uninstall_mode(purge))
        .map_err(|error| loader_error_code(&error))?;
    Ok(UninstallConfirmDto {
        errors: report.errors.iter().map(uninstall_issue_dto).collect(),
    })
}

#[tauri::command(async)]
pub fn overridden_definitions() -> Result<Vec<serde_json::Value>, String> {
    let Some(database) = existing_database()? else {
        return Ok(Vec::new());
    };
    database
        .overridden_definitions()
        .map_err(|error| error.to_string())
}

/// Candidate rc/profile files for a shell, resolved by the same core helper
/// `shell install` uses: the configured override first, then the real home RC
/// for Bash/Zsh (`$HOME/.bashrc` / `.zshrc`) or the platform PowerShell
/// profile. `loader_candidates` also retains the legacy config-root RC as a
/// read-only fallback so definitions written by older releases are still
/// discovered. Only paths are collected; nothing is read or written here.
fn override_scan_paths(
    config: &aliasmgr_core::config::AppConfig,
    paths: &AppPaths,
    shell: &ShellKind,
) -> Vec<PathBuf> {
    aliasmgr_core::integration::loader_candidates(config, paths, shell_kind_to_str(shell))
        .into_iter()
        .map(|target| target.path)
        .collect()
}

/// Tauri command: read the configured rc/profile files and record which
/// aliases are already defined there. File content is only read, never
/// executed, and only metadata is stored: the raw definition line is never
/// persisted or returned to the frontend.
#[tauri::command(async)]
pub fn scan_overrides() -> Result<Vec<serde_json::Value>, String> {
    let paths = AppPaths::discover(None);
    let Some(database) = existing_database()? else {
        // A fresh or purged config has no aliases to scan. Returning early
        // keeps Doctor's `database_missing` finding deterministic instead of
        // creating the database.
        return Ok(Vec::new());
    };
    let config = paths.load_config().map_err(|error| error.to_string())?;
    let aliases = database.list_aliases().map_err(|error| error.to_string())?;
    let mut found: BTreeMap<(String, ShellKind), aliasmgr_core::storage::OverrideEntry> =
        BTreeMap::new();
    for alias in &aliases {
        for shell in &alias.shells {
            let candidates = override_scan_paths(&config, &paths, shell);
            if candidates.is_empty() {
                continue;
            }
            let Some(source) = find_definition_source(&candidates, &alias.name)
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            found.insert(
                (alias.name.clone(), shell.clone()),
                aliasmgr_core::storage::OverrideEntry {
                    name: alias.name.clone(),
                    shell: shell.clone(),
                    definition_kind: source.kind.as_str().to_owned(),
                    recoverable: source.recoverable,
                },
            );
        }
    }
    let entries: Vec<_> = found.into_values().collect();
    // Replaces every scan-produced row atomically, so a definition removed
    // from the rc file also disappears from the UI.
    database
        .replace_overrides(&entries)
        .map_err(|error| error.to_string())?;
    database
        .overridden_definitions()
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aliasmgr_core::sync::content_checksum;
    use std::path::Path;

    /// Serializes tests that mutate the process-wide `ALIASMGR_CONFIG_DIR`.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Owns a temporary config directory, an isolated home directory, and the
    /// process-wide overrides for the duration of a test.
    ///
    /// `USERPROFILE`/`HOME` are redirected so default PowerShell loader paths
    /// can never resolve to (or rewrite) the developer's real profiles.
    struct TempConfig {
        root: std::path::PathBuf,
        home: std::path::PathBuf,
        previous_config: Option<std::ffi::OsString>,
        previous_userprofile: Option<std::ffi::OsString>,
        previous_home: Option<std::ffi::OsString>,
    }

    impl TempConfig {
        fn new(label: &str) -> Self {
            let unique = format!(
                "aliasmgr-gui-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_nanos())
                    .unwrap_or_default()
            );
            let root = std::env::temp_dir().join(&unique);
            let home = std::env::temp_dir().join(format!("{unique}-home"));
            std::fs::create_dir_all(&root).unwrap();
            std::fs::create_dir_all(&home).unwrap();
            let previous_config = std::env::var_os("ALIASMGR_CONFIG_DIR");
            let previous_userprofile = std::env::var_os("USERPROFILE");
            let previous_home = std::env::var_os("HOME");
            std::env::set_var("ALIASMGR_CONFIG_DIR", &root);
            std::env::set_var("USERPROFILE", &home);
            std::env::set_var("HOME", &home);
            Self {
                root,
                home,
                previous_config,
                previous_userprofile,
                previous_home,
            }
        }
    }

    impl Drop for TempConfig {
        fn drop(&mut self) {
            match self.previous_config.take() {
                Some(value) => std::env::set_var("ALIASMGR_CONFIG_DIR", value),
                None => std::env::remove_var("ALIASMGR_CONFIG_DIR"),
            }
            match self.previous_userprofile.take() {
                Some(value) => std::env::set_var("USERPROFILE", value),
                None => std::env::remove_var("USERPROFILE"),
            }
            match self.previous_home.take() {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.root);
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    /// Restores a process-wide OS variable on drop. Tests hold `ENV_LOCK`, so
    /// no parallel test observes the temporary value.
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

    fn fake_wsl_launcher(system_root: &Path) -> PathBuf {
        let system32 = system_root.join("System32");
        std::fs::create_dir_all(&system32).unwrap();
        let launcher = system32.join("bash.exe");
        std::fs::write(&launcher, b"fake wsl launcher\n").unwrap();
        launcher
    }

    fn export_content(aliases: &[AliasRecord]) -> String {
        serde_json::to_string(&aliasmgr_core::transfer::ExportFile {
            format_version: aliasmgr_core::transfer::FORMAT_VERSION,
            exported_at: "2026-11-01T00:00:00Z".into(),
            exported_by_version: "0.1.0".into(),
            aliases: aliases.to_vec(),
        })
        .unwrap()
    }

    fn preview_dto() -> AliasDto {
        AliasDto {
            id: uuid::Uuid::new_v4().to_string(),
            name: "gsp".into(),
            description: String::new(),
            executable: "git".into(),
            target_type: "native_executable".into(),
            fixed_args: vec!["status".into()],
            pass_args: true,
            working_directory: None,
            environment: BTreeMap::new(),
            shells: vec!["bash".into(), "zsh".into(), "powershell7".into()],
            enabled: true,
            tags: Vec::new(),
            restriction: None,
            revision: 1,
            path_mode: Some("absolute".into()),
            path_origin: Some("gui_file_picker".into()),
        }
    }

    #[test]
    fn preview_alias_renders_each_shell_and_writes_nothing() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview");

        let previews = preview_alias(preview_dto()).unwrap();
        assert_eq!(previews.len(), 3);
        assert_eq!(
            previews
                .iter()
                .map(|preview| preview.shell.as_str())
                .collect::<Vec<_>>(),
            vec!["bash", "zsh", "powershell7"]
        );
        assert!(previews.iter().all(|preview| preview.error.is_none()));
        assert!(previews
            .iter()
            .all(|preview| preview.content.contains("gsp")));

        let mut invalid = preview_dto();
        invalid.name = "invalid name".into();
        assert!(preview_alias(invalid).is_err());

        // Preview is pure: no database and no generated directory appear.
        assert!(!config.root.join("aliases.db").exists());
        assert!(!config.root.join("generated").exists());
        assert_eq!(std::fs::read_dir(&config.root).unwrap().count(), 0);
    }

    #[test]
    fn preview_alias_masks_sensitive_environment_values_only() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("preview-sensitive");
        let marker = "SENSITIVE_MARKER_PREVIEW";
        let mut dto = preview_dto();
        dto.environment = [
            ("PASSWORD".to_string(), marker.to_string()),
            ("db_token".to_string(), marker.to_string()),
            ("API_KEY".to_string(), marker.to_string()),
            ("FOO".to_string(), "bar".to_string()),
        ]
        .into_iter()
        .collect();

        let previews = preview_alias(dto).unwrap();
        assert!(!previews.is_empty());
        for preview in &previews {
            assert!(
                !preview.content.contains(marker),
                "{} preview leaked a sensitive value: {}",
                preview.shell,
                preview.content
            );
            assert!(
                preview.content.contains("***"),
                "{} preview must show the mask: {}",
                preview.shell,
                preview.content
            );
            assert!(
                preview.content.contains("bar"),
                "{} preview must keep non-sensitive values: {}",
                preview.shell,
                preview.content
            );
        }
    }

    #[test]
    fn preview_alias_includes_the_restriction_guard() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("preview-restriction");
        let mut dto = preview_dto();
        dto.restriction = Some(PathRestriction {
            mode: aliasmgr_core::model::RestrictionMode::Whitelist,
            paths: vec![std::env::temp_dir().to_string_lossy().into_owned()],
        });

        let previews = preview_alias(dto).unwrap();
        assert_eq!(previews.len(), 3);
        for preview in &previews {
            assert!(
                preview.error.is_none(),
                "{}: {:?}",
                preview.shell,
                preview.error
            );
            assert!(
                preview.content.contains("__aliasmgr_cwd"),
                "{} preview lacks the guard: {}",
                preview.shell,
                preview.content
            );
            assert!(!preview.content.contains("Set-Alias -Name gsp"));
            assert!(!preview.content.contains("alias gsp="));
        }
    }

    #[test]
    fn search_aliases_all_field_matches_description_tags_shells_and_target_type() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("search-all-fields");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        let mut a1 = AliasRecord {
            name: "a1".into(),
            executable: "tool".into(),
            description: "alpha desc".into(),
            tags: vec!["git".into(), "vcs".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        let mut a2 = AliasRecord {
            name: "a2".into(),
            executable: "tool".into(),
            description: "beta desc".into(),
            tags: vec!["git".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        let a3 = AliasRecord {
            name: "a3".into(),
            executable: "python3".into(),
            description: "gamma".into(),
            tags: vec!["other".into()],
            shells: vec![ShellKind::Zsh],
            target_type: TargetType::PythonScript,
            ..Default::default()
        };
        let a4 = AliasRecord {
            name: "a4".into(),
            executable: "tool".into(),
            description: "pwsh target".into(),
            shells: vec![ShellKind::PowerShell5],
            target_type: TargetType::PowerShellScript,
            ..Default::default()
        };
        let a5 = AliasRecord {
            name: "a5".into(),
            executable: "tool".into(),
            description: "cd target".into(),
            shells: vec![ShellKind::PosixSh],
            target_type: TargetType::ChangeDirectory,
            ..Default::default()
        };
        a1.record_checksum = aliasmgr_core::model::record_checksum(&a1).unwrap();
        a2.record_checksum = aliasmgr_core::model::record_checksum(&a2).unwrap();
        let mut a3 = a3;
        a3.record_checksum = aliasmgr_core::model::record_checksum(&a3).unwrap();
        for alias in [a1, a2, a3, a4, a5] {
            let mut alias = alias;
            alias.record_checksum = aliasmgr_core::model::record_checksum(&alias).unwrap();
            database.insert_alias(&alias).unwrap();
        }
        drop(database);

        let names = |query: &str, fuzzy: bool| {
            search_aliases(SearchRequest {
                query: query.into(),
                fuzzy,
                limit: 50,
                tag_filter: vec![],
            })
            .unwrap()
            .into_iter()
            .map(|alias| alias.name)
            .collect::<Vec<_>>()
        };
        assert_eq!(names("alpha", false), vec!["a1"]);
        assert_eq!(names("git", false), vec!["a1", "a2"]);
        assert_eq!(names("vcs", false), vec!["a1"]);
        assert_eq!(names("zsh", false), vec!["a3"]);
        assert_eq!(names("python", false), vec!["a3"]);
        assert_eq!(names("alpa", false), Vec::<String>::new());
        assert_eq!(names("alpa", true), vec!["a1"]);
        assert_eq!(names("a3", false), vec!["a3"]);
        // Target-type and shell names match CLI/serde snake_case and legacy
        // no-underscore spellings.
        assert_eq!(names("python_script", false), vec!["a3"]);
        assert_eq!(names("pythonscript", false), vec!["a3"]);
        assert_eq!(names("python script", false), vec!["a3"]);
        assert_eq!(names("native_executable", false), vec!["a1", "a2"]);
        assert_eq!(names("nativeexecutable", false), vec!["a1", "a2"]);
        assert_eq!(names("powershell_script", false), vec!["a4"]);
        assert_eq!(names("power_shell_script", false), vec!["a4"]);
        assert_eq!(names("powershellscript", false), vec!["a4"]);
        assert_eq!(names("change_directory", false), vec!["a5"]);
        assert_eq!(names("powershell5", false), vec!["a4"]);
        assert_eq!(names("power_shell5", false), vec!["a4"]);
        assert_eq!(names("powershell 5", false), vec!["a4"]);
        assert_eq!(names("posix_sh", false), vec!["a5"]);
        assert_eq!(names("posixsh", false), vec!["a5"]);
    }

    #[test]
    fn content_import_preview_does_not_persist_or_create_the_database() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("import-preview");
        let content = export_content(&[AliasRecord {
            name: "gui-import".into(),
            executable: "Write-Output imported".into(),
            shells: vec![ShellKind::PowerShell5],
            ..Default::default()
        }]);

        let preview = import_preview_content(content.clone(), "gui-import.json".into()).unwrap();
        assert_eq!(preview.imported, vec!["gui-import"]);
        assert!(!config.root.join("aliases.db").exists());

        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "existing".into(),
                executable: "tool".into(),
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let preview = import_preview_content(content, "gui-import.json".into()).unwrap();
        assert_eq!(preview.imported, vec!["gui-import"]);
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
    }

    #[test]
    fn content_import_confirm_persists_valid_records_and_skips_invalid() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("import-confirm");
        let content = export_content(&[
            AliasRecord {
                name: "gui-import".into(),
                executable: "Write-Output imported".into(),
                shells: vec![ShellKind::PowerShell5],
                ..Default::default()
            },
            AliasRecord {
                name: "INVALID NAME WITH SPACES".into(),
                executable: "bad".into(),
                shells: vec![ShellKind::PowerShell5],
                ..Default::default()
            },
        ]);

        let report = import_confirm_content(content, "gui-import.json".into()).unwrap();
        assert_eq!(report.imported, vec!["gui-import"]);
        assert_eq!(report.skipped, vec!["INVALID NAME WITH SPACES"]);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("invalid alias")));

        let database = Database::open(config.root.join("aliases.db")).unwrap();
        let names: Vec<_> = database
            .list_aliases()
            .unwrap()
            .into_iter()
            .map(|alias| alias.name)
            .collect();
        assert_eq!(names, vec!["gui-import"]);
    }

    #[test]
    fn doctor_reports_missing_files_only_for_referenced_shells() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-missing");
        Database::open(config.root.join("aliases.db")).unwrap();

        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .all(|finding| finding.code != "generated_missing"),
            "unreferenced shells must not be reported missing: {findings:?}"
        );
    }

    #[test]
    fn doctor_reports_unreadable_generated_files() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-unreadable");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        let generated = config.root.join("generated/bash.sh");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();

        let findings = doctor_status().unwrap();
        let unreadable = findings
            .iter()
            .find(|finding| {
                finding.code == "generated_unreadable" && finding.shell.as_deref() == Some("bash")
            })
            .expect("invalid UTF-8 must be reported instead of skipped");
        assert_eq!(unreadable.severity, "warning");
        assert!(unreadable.detail.is_some());
    }

    #[test]
    fn doctor_detects_stale_content_behind_a_valid_checksum() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-stale-content");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                revision: 2,
                ..Default::default()
            })
            .unwrap();
        database
            .upsert_shell_state(&aliasmgr_core::model::ShellState {
                shell: ShellKind::Bash,
                applied_revision: 2,
                file_checksum: String::new(),
                loader_installed: true,
                status: aliasmgr_core::model::ShellStatus::Ok,
                last_error: None,
            })
            .unwrap();
        drop(database);

        // Self-consistent checksum, but the rendered body predates the alias.
        let body = "# Alias Manager\n# revision: 1\n# managed: \n# retired: \n";
        let checksum = content_checksum(body);
        let generated = config.root.join("generated/bash.sh");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, format!("{body}# file_checksum: {checksum}\n")).unwrap();

        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .all(|finding| finding.code != "generated_modified"),
            "checksum-valid file must not be reported as modified"
        );
        let stale = findings
            .iter()
            .find(|finding| finding.code == "stale" && finding.shell.as_deref() == Some("bash"))
            .expect("rendered-content mismatch must be reported as stale");
        assert_eq!(stale.severity, "warning");
        assert!(stale
            .detail
            .as_deref()
            .unwrap()
            .contains("expected checksum"));
    }

    #[test]
    fn config_save_rejects_changing_the_config_directory() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("config-save");
        let requested = config.root.join("elsewhere");
        let result = config_save(SettingsPatchDto {
            config_directory: Some(requested.to_string_lossy().into_owned()),
            default_shell: Some("bash".into()),
            backup_keep: Some(1),
            log_keep: Some(1),
            allow_relative_paths: Some(false),
            language: Some("zh".into()),
            auto_sync: Some(true),
        });
        assert!(result.is_err());
        assert!(
            !requested.exists(),
            "a rejected save must not create directories"
        );
        assert!(!config.root.join("config.toml").exists());
    }

    #[test]
    fn content_import_accepts_bare_arrays_and_uppercase_toml_filenames() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("import-formats");

        let bare = serde_json::to_string(&vec![AliasRecord {
            name: "bare-json".into(),
            executable: "git".into(),
            ..Default::default()
        }])
        .unwrap();
        let preview = import_preview_content(bare, "sample.json".into()).unwrap();
        assert_eq!(preview.imported, vec!["bare-json"]);

        let toml_path = config.root.join("import.TOML");
        aliasmgr_core::transfer::export_toml(
            &toml_path,
            &[AliasRecord {
                name: "toml-one".into(),
                executable: "git".into(),
                ..Default::default()
            }],
        )
        .unwrap();
        let toml_content = std::fs::read_to_string(&toml_path).unwrap();
        let preview = import_preview_content(toml_content, "import.TOML".into()).unwrap();
        assert_eq!(preview.imported, vec!["toml-one"]);

        let file_preview = import_preview(toml_path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(file_preview.imported, vec!["toml-one"]);
    }

    #[test]
    fn gui_read_commands_do_not_create_a_missing_database() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("read-no-create");
        configure_powershell_profiles(&config.root);
        let database_path = config.root.join("aliases.db");
        let lock_path = config.root.join("aliases.db.open.lock");
        assert!(!database_path.exists());

        assert!(list_aliases().unwrap().is_empty());
        assert!(search_aliases(SearchRequest {
            query: "gs".into(),
            fuzzy: false,
            limit: 50,
            tag_filter: vec![],
        })
        .unwrap()
        .is_empty());
        assert!(tag_counts().unwrap().is_empty());
        assert!(overridden_definitions().unwrap().is_empty());
        assert!(scan_overrides().unwrap().is_empty());
        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .any(|finding| finding.code == "database_missing"),
            "missing database must still be reported: {findings:?}"
        );
        assert_eq!(
            generated_preview("bash".into()).unwrap_err(),
            "generated_missing:bash"
        );
        let import_file = config.root.join("import.json");
        std::fs::write(&import_file, "[]").unwrap();
        let preview = import_preview(import_file.to_string_lossy().into_owned()).unwrap();
        assert!(preview.imported.is_empty());

        assert!(
            !database_path.exists(),
            "GUI read commands must not create aliases.db"
        );
        assert!(
            !lock_path.exists(),
            "GUI read commands must not create aliases.db.open.lock"
        );
        let _ = std::fs::remove_dir_all(config.root.clone());
    }

    #[test]
    fn purge_then_gui_refresh_queries_do_not_recreate_database_or_lock() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("purge-read-guard");
        configure_powershell_profiles(&config.root);
        std::fs::write(
            config.root.join("bashrc"),
            "user line
",
        )
        .unwrap();
        shell_install("bash".into()).unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        sync_aliases().unwrap();
        let database_path = config.root.join("aliases.db");
        let lock_path = config.root.join("aliases.db.open.lock");
        assert!(database_path.exists() && lock_path.exists());
        assert!(config.root.join("generated/bash.sh").exists());

        uninstall_confirm(true).unwrap();
        assert!(
            !database_path.exists() && !lock_path.exists(),
            "purge itself must remove the database and lock"
        );

        // Simulate onUninstalled (hidden AliasesPage reload + tag counts) and
        // later page switches/focus refreshes, including Doctor and previews.
        assert!(list_aliases().unwrap().is_empty());
        assert!(
            !database_path.exists() && !lock_path.exists(),
            "list_aliases refresh recreated the purged database"
        );
        assert!(search_aliases(SearchRequest {
            query: "gs".into(),
            fuzzy: false,
            limit: 50,
            tag_filter: vec!["git".into()],
        })
        .unwrap()
        .is_empty());
        assert!(tag_counts().unwrap().is_empty());
        assert!(overridden_definitions().unwrap().is_empty());
        assert!(scan_overrides().unwrap().is_empty());
        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .any(|finding| finding.code == "database_missing"),
            "Doctor must report the purged database as missing: {findings:?}"
        );
        assert_eq!(
            generated_preview("bash".into()).unwrap_err(),
            "generated_missing:bash"
        );
        // Repeating queries must not create anything either.
        assert!(list_aliases().unwrap().is_empty());
        assert!(tag_counts().unwrap().is_empty());
        assert!(
            !database_path.exists() && !lock_path.exists(),
            "GUI refresh/navigation reads must not recreate the purged database or lock"
        );
    }

    #[test]
    fn uninstall_retain_keeps_the_database_for_gui_refreshes() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("retain-read-keeps");
        configure_powershell_profiles(&config.root);
        std::fs::write(
            config.root.join("bashrc"),
            "user line
",
        )
        .unwrap();
        shell_install("bash".into()).unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                tags: vec!["git".into()],
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        sync_aliases().unwrap();

        uninstall_confirm(false).unwrap();
        assert!(config.root.join("aliases.db").exists());
        assert!(config.root.join("aliases.db.open.lock").exists());
        assert!(config.root.join("generated/bash.sh").exists());
        let aliases = list_aliases().unwrap();
        assert_eq!(aliases.len(), 1);
        assert_eq!(aliases[0].name, "gs");
        assert_eq!(tag_counts().unwrap().get("git"), Some(&1));
        assert!(search_aliases(SearchRequest {
            query: "gs".into(),
            fuzzy: false,
            limit: 50,
            tag_filter: vec![],
        })
        .unwrap()
        .iter()
        .any(|alias| alias.name == "gs"));
    }

    #[test]
    fn scan_overrides_does_not_create_a_missing_database() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("overrides-missing-db");

        let overrides = scan_overrides().unwrap();
        assert!(overrides.is_empty());
        assert!(
            !config.root.join("aliases.db").exists(),
            "scan must not create the database on a fresh config"
        );
    }

    #[test]
    fn concurrent_startup_commands_share_one_database_without_errors() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("concurrent-startup");
        // Seed an existing database: read paths no longer create a missing one.
        drop(Database::open(config.root.join("aliases.db")).unwrap());
        const THREADS: usize = 8;
        const ROUNDS: usize = 3;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let mut errors = Vec::new();
                    for _ in 0..ROUNDS {
                        if let Err(error) = list_aliases() {
                            errors.push(format!("list_aliases: {error}"));
                        }
                        if let Err(error) = tag_counts() {
                            errors.push(format!("tag_counts: {error}"));
                        }
                        if let Err(error) = overridden_definitions() {
                            errors.push(format!("overridden_definitions: {error}"));
                        }
                    }
                    errors
                })
            })
            .collect();
        let mut errors = Vec::new();
        for handle in handles {
            errors.extend(handle.join().expect("startup command thread panicked"));
        }
        assert!(
            errors.is_empty(),
            "concurrent startup database access failed: {errors:?}"
        );

        let database = Database::open(config.root.join("aliases.db")).unwrap();
        assert_eq!(
            database.schema_version().unwrap(),
            aliasmgr_core::migrations::CURRENT_VERSION
        );
        assert!(database.list_aliases().unwrap().is_empty());
        let backups: Vec<_> = std::fs::read_dir(config.root.join("backups/db"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        assert!(!backups.is_empty(), "reopens must leave backups");
        for backup in backups {
            let snapshot = Database::open_read_only(&backup).unwrap_or_else(|error| {
                panic!(
                    "backup {} is not a readable snapshot: {error}",
                    backup.display()
                )
            });
            assert_eq!(
                snapshot.schema_version().unwrap(),
                aliasmgr_core::migrations::CURRENT_VERSION,
                "backup {} is incomplete",
                backup.display()
            );
        }
    }

    #[test]
    fn scan_overrides_records_metadata_and_clears_stale_rows() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("overrides");
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let rc = config.root.join("bashrc.custom");
        let mut app_config = aliasmgr_core::config::AppConfig::default();
        app_config.shells.bash_rc_path = Some(rc.clone());
        app_config.shells.powershell7_profile_path = Some(rc.clone());
        app_config.save(&paths).unwrap();
        std::fs::write(
            &rc,
            "alias gs='git status'\nfunction multi {\nalias mygs='other'\nSet-Alias -Name psa -Value git -Scope Global\n",
        )
        .unwrap();
        std::fs::write(
            config.root.join(".bashrc"),
            "function deploy() { echo hi; }\n",
        )
        .unwrap();

        let database = Database::open(config.root.join("aliases.db")).unwrap();
        for (name, shells) in [
            ("gs", vec![ShellKind::Bash]),
            ("multi", vec![ShellKind::Bash]),
            ("deploy", vec![ShellKind::Bash]),
            ("psa", vec![ShellKind::PowerShell7]),
        ] {
            database
                .insert_alias(&AliasRecord {
                    name: name.into(),
                    executable: "tool".into(),
                    shells,
                    ..Default::default()
                })
                .unwrap();
        }
        drop(database);
        let rc_before = std::fs::read_to_string(&rc).unwrap();

        let overrides = scan_overrides().unwrap();
        // Repeated scans replace rows instead of appending duplicates.
        let repeated = scan_overrides().unwrap();
        assert_eq!(
            repeated.len(),
            overrides.len(),
            "repeated scans must not duplicate override rows"
        );
        // Scanning only reads the rc file: content and encoding stay untouched.
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), rc_before);

        let find = |list: &[serde_json::Value], name: &str| {
            list.iter()
                .find(|entry| entry["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing from overrides"))
                .clone()
        };

        let gs = find(&overrides, "gs");
        assert_eq!(gs["shell"], "bash");
        assert_eq!(gs["definition_kind"], "alias");
        assert_eq!(gs["recoverable"], true);
        assert!(
            gs.get("original_definition").is_none(),
            "raw rc lines must not cross the IPC boundary"
        );

        let multi = find(&overrides, "multi");
        assert_eq!(multi["definition_kind"], "function");
        assert_eq!(
            multi["recoverable"], false,
            "an opening brace alone is not a complete definition"
        );

        let deploy = find(&overrides, "deploy");
        assert_eq!(deploy["definition_kind"], "function");
        assert_eq!(deploy["recoverable"], true);

        let psa = find(&overrides, "psa");
        assert_eq!(psa["shell"], "powershell7");
        assert_eq!(psa["definition_kind"], "set_alias");
        assert_eq!(psa["recoverable"], true);

        assert!(
            overrides.iter().all(|entry| entry["name"] != "mygs"),
            "a longer name must not create an override for gs"
        );
        assert!(overrides
            .iter()
            .all(|entry| entry.get("original_definition").is_none()));

        // Removing the definitions from the rc file clears their rows.
        std::fs::write(&rc, "# now empty\n").unwrap();
        let after_removal = scan_overrides().unwrap();
        assert_eq!(
            after_removal.len(),
            1,
            "only deploy remains: {after_removal:?}"
        );
        assert_eq!(after_removal[0]["name"], "deploy");
    }

    #[test]
    fn doctor_reports_nothing_for_healthy_multi_shell_install() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-healthy");
        // A healthy install includes the loader blocks the aliases rely on.
        configure_powershell_profiles(&config.root);
        for shell in ["bash", "zsh", "powershell5", "powershell7"] {
            shell_install(shell.into()).unwrap();
        }
        let aliases = [
            AliasRecord {
                name: "bash-only".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                revision: 2,
                ..Default::default()
            },
            AliasRecord {
                name: "zsh-only".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Zsh],
                revision: 2,
                ..Default::default()
            },
            AliasRecord {
                name: "everywhere".into(),
                executable: "git".into(),
                shells: vec![
                    ShellKind::Bash,
                    ShellKind::Zsh,
                    ShellKind::PowerShell5,
                    ShellKind::PowerShell7,
                ],
                revision: 2,
                ..Default::default()
            },
        ];
        // Persist the aliases, then sync through the shared core path so target
        // shells, ordering, and the revision match what Doctor renders.
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        for alias in &aliases {
            database.insert_alias(alias).unwrap();
        }
        drop(database);
        aliasmgr_core::sync::sync_config_dir(&config.root).unwrap();

        let findings = doctor_status().unwrap();
        assert!(
            findings.is_empty(),
            "a healthy multi-shell install must report nothing: {findings:?}"
        );
    }

    #[test]
    fn doctor_reports_loader_missing_after_sync_on_a_clean_config() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-loader-missing");
        configure_powershell_profiles(&config.root);

        // Insert directly: the doctor scenario is a stored alias without a
        // loader, which the strict create preflight would now refuse.
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "psonly".into(),
                executable: "git".into(),
                shells: vec![ShellKind::PowerShell7],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        let run = sync_aliases().unwrap();
        assert!(!run.failed);
        assert!(
            run.results.iter().all(|result| !result.loader_installed),
            "the clean config has no loader yet"
        );

        let findings = doctor_status().unwrap();
        let missing = findings
            .iter()
            .find(|finding| {
                finding.code == "loader_missing" && finding.shell.as_deref() == Some("powershell7")
            })
            .unwrap_or_else(|| panic!("loader_missing must be reachable: {findings:?}"));
        assert_eq!(missing.severity, "warning");
        assert!(missing.detail.is_some());
    }

    #[test]
    fn doctor_detects_a_loader_pointing_at_another_config_root() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-loader-mismatch");
        configure_powershell_profiles(&config.root);
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "psonly".into(),
                executable: "git".into(),
                shells: vec![ShellKind::PowerShell7],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        sync_aliases().unwrap();

        let profile = config.root.join("ps7-profile.ps1");
        let mut app_config = aliasmgr_core::config::AppConfig::default();
        app_config.shells.powershell7_profile_path = Some(profile.clone());
        app_config
            .save(&AppPaths {
                root: config.root.clone(),
            })
            .unwrap();
        std::fs::write(
            &profile,
            aliasmgr_core::shells::common::render_powershell_loader(std::path::Path::new(
                r"C:\other-config\generated\powershell7.ps1",
            )),
        )
        .unwrap();

        let findings = doctor_status().unwrap();
        assert!(
            findings.iter().any(|finding| {
                finding.code == "loader_missing" && finding.shell.as_deref() == Some("powershell7")
            }),
            "a loader for another config root must not count as installed: {findings:?}"
        );
    }

    #[test]
    fn doctor_reports_unreadable_loader_profiles() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-loader-unreadable");
        let profile_directory = config.root.join("bashrc-is-a-directory");
        std::fs::create_dir_all(&profile_directory).unwrap();
        let mut app_config = aliasmgr_core::config::AppConfig::default();
        app_config.shells.bash_rc_path = Some(profile_directory);
        app_config
            .save(&AppPaths {
                root: config.root.clone(),
            })
            .unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        sync_aliases().unwrap();

        let findings = doctor_status().unwrap();
        let finding = findings
            .iter()
            .find(|finding| {
                matches!(
                    finding.code.as_str(),
                    "loader_unreadable" | "loader_io" | "loader_permission"
                ) && finding.shell.as_deref() == Some("bash")
            })
            .unwrap_or_else(|| panic!("unreadable profile must be reported: {findings:?}"));
        assert_eq!(finding.severity, "warning");
        assert!(finding.detail.is_some());
    }

    #[test]
    fn doctor_does_not_report_stale_for_a_revision_zero_record() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-revision-zero");
        configure_powershell_profiles(&config.root);
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "zero".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                revision: 0,
                ..Default::default()
            })
            .unwrap();
        drop(database);

        // Sync floors the revision at 1; Doctor must use the same rule.
        let run = aliasmgr_core::sync::sync_config_dir(&config.root).unwrap();
        assert_eq!(run.revision, 1);
        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .all(|finding| finding.code != "stale" && finding.code != "generated_modified"),
            "Doctor must not invent a stale finding sync cannot clear: {findings:?}"
        );
    }

    #[test]
    fn uninstall_removes_a_loader_installed_at_the_default_powershell_profile() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-default-profile");
        // No configured profile path: install and uninstall must agree on the
        // platform default, resolved against the isolated temp home.
        let outcome = shell_install("powershell7".into()).unwrap();
        let expected = aliasmgr_core::integration::default_powershell_profile_path("powershell7")
            .expect("PowerShell 7 has a default profile on this platform");
        let profile = PathBuf::from(&outcome.target);
        assert_eq!(profile, expected);
        assert!(
            profile.starts_with(&config.home),
            "default loader must stay inside the isolated home: {}",
            profile.display()
        );
        assert!(profile.exists());
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));

        uninstall_confirm(false).unwrap();
        let content = std::fs::read_to_string(&profile).unwrap_or_default();
        assert!(
            !content.contains(aliasmgr_core::shells::common::START_MARKER),
            "GUI uninstall must remove the default-profile loader: {content}"
        );
    }

    #[test]
    fn doctor_reports_render_failures_instead_of_ignoring_them() {
        use aliasmgr_core::model::{ShellState, ShellStatus};

        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-render-failed");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "broken".into(),
                executable: "./definitely-missing-tool".into(),
                shells: vec![ShellKind::Bash],
                revision: 2,
                ..Default::default()
            })
            .unwrap();
        database
            .upsert_shell_state(&ShellState {
                shell: ShellKind::Bash,
                applied_revision: 2,
                file_checksum: String::new(),
                loader_installed: true,
                status: ShellStatus::Ok,
                last_error: None,
            })
            .unwrap();
        drop(database);

        // A checksum-valid file, so only the fresh render can fail.
        let body = "# Alias Manager\n# revision: 2\n";
        let checksum = content_checksum(body);
        let generated = config.root.join("generated/bash.sh");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, format!("{body}# file_checksum: {checksum}\n")).unwrap();

        let findings = doctor_status().unwrap();
        let failure = findings
            .iter()
            .find(|finding| {
                finding.code == "render_failed" && finding.shell.as_deref() == Some("bash")
            })
            .expect("render failure must be reported");
        assert_eq!(failure.severity, "warning");
        assert!(failure
            .detail
            .as_deref()
            .unwrap()
            .contains("target is missing"));
    }

    #[test]
    fn doctor_detects_tampered_generated_file_and_stale_state() {
        use aliasmgr_core::model::{ShellState, ShellStatus};

        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                revision: 3,
                ..Default::default()
            })
            .unwrap();
        database
            .upsert_shell_state(&ShellState {
                shell: ShellKind::Bash,
                applied_revision: 1,
                file_checksum: String::new(),
                loader_installed: true,
                status: ShellStatus::Ok,
                last_error: None,
            })
            .unwrap();
        drop(database);

        let body = "# Alias Manager\n# revision: 1\nalias gs='git'\n";
        let expected = aliasmgr_core::sync::content_checksum(body);
        let tampered = body.replace("alias gs='git'", "alias gs='rm'");
        let generated = config.root.join("generated/bash.sh");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(
            &generated,
            format!("{tampered}# file_checksum: {expected}\n"),
        )
        .unwrap();

        let findings = doctor_status().unwrap();
        let modified = findings
            .iter()
            .find(|finding| {
                finding.code == "generated_modified" && finding.shell.as_deref() == Some("bash")
            })
            .expect("tampered generated file must be reported");
        assert_eq!(modified.severity, "warning");
        let detail = modified.detail.as_deref().unwrap();
        assert!(detail.contains(&expected));
        assert!(detail.contains(&aliasmgr_core::sync::content_checksum(&tampered)));

        let stale = findings
            .iter()
            .find(|finding| finding.code == "stale" && finding.shell.as_deref() == Some("bash"))
            .expect("older applied revision must be reported as stale");
        assert_eq!(stale.severity, "warning");
        assert!(stale
            .detail
            .as_deref()
            .unwrap()
            .contains("applied revision 1"));
    }

    #[test]
    fn startup_status_serializes_to_json() {
        let status = StartupStatus {
            version: "0.1.0".to_owned(),
            detected_shell: Some("bash".to_owned()),
            installed_shells: vec!["bash".to_owned(), "zsh".to_owned()],
            detection_source: "shell_env".to_owned(),
            config_directory: "/home/user/.config/alias-manager".to_owned(),
        };
        let json = serde_json::to_string(&status).expect("serialization failed");
        assert!(json.contains("\"version\":\"0.1.0\""));
        assert!(json.contains("\"detected_shell\":\"bash\""));
        assert!(json.contains("\"installed_shells\":[\"bash\",\"zsh\"]"));
        assert!(json.contains("\"detection_source\":\"shell_env\""));
        assert!(json.contains("\"config_directory\""));
    }

    #[test]
    fn startup_status_null_shell_serializes() {
        let status = StartupStatus {
            version: "0.1.0".to_owned(),
            detected_shell: None,
            installed_shells: Vec::new(),
            detection_source: "installed".to_owned(),
            config_directory: "/tmp/test".to_owned(),
        };
        let json = serde_json::to_string(&status).expect("serialization failed");
        assert!(json.contains("\"detected_shell\":null"));
    }

    #[test]
    fn shell_kind_to_str_returns_stable_values() {
        assert_eq!(shell_kind_to_str(&ShellKind::Bash), "bash");
        assert_eq!(shell_kind_to_str(&ShellKind::Zsh), "zsh");
        assert_eq!(shell_kind_to_str(&ShellKind::PowerShell5), "powershell5");
        assert_eq!(shell_kind_to_str(&ShellKind::PowerShell7), "powershell7");
        assert_eq!(shell_kind_to_str(&ShellKind::Fish), "fish");
        assert_eq!(shell_kind_to_str(&ShellKind::PosixSh), "posix_sh");
    }

    #[test]
    fn version_is_non_empty() {
        let v = aliasmgr_core::version();
        assert!(!v.is_empty(), "core version must not be empty");
    }

    #[test]
    fn target_type_names_round_trip_for_all_variants() {
        for target in [
            TargetType::NativeExecutable,
            TargetType::PythonScript,
            TargetType::PowerShellScript,
            TargetType::Batch,
            TargetType::ShellScript,
            TargetType::JavaJar,
            TargetType::Cmdlet,
            TargetType::ChangeDirectory,
            TargetType::RawShellCommand,
        ] {
            assert_eq!(
                target_type_from_str(target_type_to_str(&target)).unwrap(),
                target
            );
        }
        assert_eq!(
            target_type_to_str(&TargetType::PowerShellScript),
            "powershell_script"
        );
    }

    #[test]
    fn shell_names_round_trip_for_all_variants() {
        for shell in [
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::PowerShell5,
            ShellKind::PowerShell7,
            ShellKind::Fish,
            ShellKind::PosixSh,
        ] {
            assert_eq!(shell_from_str(shell_kind_to_str(&shell)).unwrap(), shell);
        }
        assert_eq!(shell_kind_to_str(&ShellKind::PowerShell5), "powershell5");
        assert_eq!(shell_kind_to_str(&ShellKind::PowerShell7), "powershell7");
    }

    #[test]
    fn dto_to_alias_normalizes_untrimmed_restriction_paths() {
        let path = std::env::temp_dir().to_string_lossy().into_owned();
        let mut dto = preview_dto();
        dto.restriction = Some(PathRestriction {
            mode: aliasmgr_core::model::RestrictionMode::Whitelist,
            paths: vec![format!(" {path} "), path.clone()],
        });
        let alias = dto_to_alias(dto).unwrap();
        assert_eq!(alias.restriction.unwrap().paths, vec![path]);
    }

    #[test]
    fn alias_dto_round_trip_preserves_target_type_and_shells() {
        let alias = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            target_type: TargetType::PowerShellScript,
            shells: vec![
                ShellKind::Bash,
                ShellKind::Zsh,
                ShellKind::PowerShell5,
                ShellKind::PowerShell7,
                ShellKind::Fish,
                ShellKind::PosixSh,
            ],
            ..Default::default()
        };
        let dto = alias_to_dto(&alias);
        assert_eq!(dto.target_type, "powershell_script");
        assert_eq!(
            dto.shells,
            vec![
                "bash",
                "zsh",
                "powershell5",
                "powershell7",
                "fish",
                "posix_sh"
            ]
        );
        let restored = dto_to_alias(dto).unwrap();
        assert_eq!(restored.target_type, alias.target_type);
        assert_eq!(restored.shells, alias.shells);
    }

    #[test]
    fn legacy_serde_spellings_are_accepted() {
        let mut dto = alias_to_dto(&AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        });
        dto.target_type = "power_shell_script".into();
        dto.shells = vec!["power_shell5".into(), "power_shell7".into()];
        let alias = dto_to_alias(dto).unwrap();
        assert_eq!(alias.target_type, TargetType::PowerShellScript);
        assert_eq!(
            alias.shells,
            vec![ShellKind::PowerShell5, ShellKind::PowerShell7]
        );
    }

    #[test]
    fn unknown_enum_names_are_rejected() {
        assert!(target_type_from_str("nope").is_err());
        assert!(shell_from_str("nope").is_err());
    }

    #[test]
    fn alias_dto_round_trip_preserves_path_mode_and_origin() {
        let alias = AliasRecord {
            name: "rel".into(),
            executable: "./tool".into(),
            path_mode: PathMode::RelativeToWorkingDirectory,
            path_origin: PathOrigin::Import,
            ..Default::default()
        };
        let dto = alias_to_dto(&alias);
        assert_eq!(
            dto.path_mode.as_deref(),
            Some("relative_to_working_directory")
        );
        assert_eq!(dto.path_origin.as_deref(), Some("import"));
        let restored = dto_to_alias(dto).unwrap();
        assert_eq!(restored.path_mode, PathMode::RelativeToWorkingDirectory);
        assert_eq!(restored.path_origin, PathOrigin::Import);
    }

    #[test]
    fn missing_path_fields_default_to_absolute_gui_picker() {
        let mut dto = alias_to_dto(&AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        });
        dto.path_mode = None;
        dto.path_origin = None;
        let restored = dto_to_alias(dto).unwrap();
        assert_eq!(restored.path_mode, PathMode::Absolute);
        assert_eq!(restored.path_origin, PathOrigin::GuiFilePicker);
    }

    #[test]
    fn unknown_path_values_are_rejected() {
        let mut dto = alias_to_dto(&AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            ..Default::default()
        });
        dto.path_mode = Some("sideways".into());
        assert!(dto_to_alias(dto.clone()).is_err());
        dto.path_mode = Some("absolute".into());
        dto.path_origin = Some("magic".into());
        assert!(dto_to_alias(dto).is_err());
        assert!(path_mode_from_str("nope").is_err());
        assert!(path_origin_from_str("nope").is_err());
    }

    #[test]
    fn delete_alias_retires_name_before_removing_the_record() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = std::env::temp_dir().join(format!(
            "aliasmgr-gui-delete-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&temp).unwrap();
        let previous = std::env::var_os("ALIASMGR_CONFIG_DIR");
        std::env::set_var("ALIASMGR_CONFIG_DIR", &temp);

        let database = database().unwrap();
        let alias = AliasService::new(&database)
            .create(AliasRecord {
                name: "gsdel".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        let id = alias.id.to_string();

        let deleted = delete_alias(id.clone()).unwrap();
        let database = Database::open(temp.join("aliases.db")).unwrap();
        let remaining = database
            .get_alias(uuid::Uuid::parse_str(&id).unwrap())
            .unwrap();
        let bash_names = database.managed_name_set(&ShellKind::Bash).unwrap();
        let zsh_names = database.managed_name_set(&ShellKind::Zsh).unwrap();
        let retired_revision = database.max_retired_revision().unwrap();
        drop(database);

        // Restore the process-wide environment and temp directory before asserting.
        match previous {
            Some(value) => std::env::set_var("ALIASMGR_CONFIG_DIR", value),
            None => std::env::remove_var("ALIASMGR_CONFIG_DIR"),
        }
        let _ = std::fs::remove_dir_all(&temp);

        assert!(deleted.deleted);
        assert!(deleted.auto_sync.attempted);
        assert!(remaining.is_none());
        assert!(bash_names.retired.contains(&"gsdel".to_string()));
        assert!(zsh_names.retired.contains(&"gsdel".to_string()));
        // The tombstone outranks the deleted revision (1 -> 2), like the CLI.
        assert_eq!(retired_revision, 2);
    }

    #[test]
    fn config_save_then_config_get_round_trips_runtime_settings() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = std::env::temp_dir().join(format!(
            "aliasmgr-gui-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&temp).unwrap();
        let previous = std::env::var_os("ALIASMGR_CONFIG_DIR");
        std::env::set_var("ALIASMGR_CONFIG_DIR", &temp);
        let saved = config_save(SettingsPatchDto {
            config_directory: Some(temp.to_string_lossy().into_owned()),
            default_shell: Some("zsh".into()),
            backup_keep: Some(3),
            log_keep: Some(4),
            allow_relative_paths: Some(true),
            language: Some("en".into()),
            auto_sync: Some(false),
        });
        let loaded = config_get();
        match previous {
            Some(value) => std::env::set_var("ALIASMGR_CONFIG_DIR", value),
            None => std::env::remove_var("ALIASMGR_CONFIG_DIR"),
        }
        let _ = std::fs::remove_dir_all(&temp);
        let saved = saved.unwrap();
        let loaded = loaded.unwrap();
        assert_eq!(saved.default_shell, "zsh");
        assert_eq!(loaded.default_shell, "zsh");
        assert!(loaded.allow_relative_paths);
        assert_eq!(loaded.backup_keep, 3);
        assert_eq!(loaded.log_keep, 4);
        assert_eq!(saved.language, "en");
        assert_eq!(loaded.language, "en");
        assert!(!saved.auto_sync);
        assert!(!loaded.auto_sync);
    }

    #[test]
    fn config_get_defaults_to_english_language() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("config-language-default");
        let loaded = config_get().unwrap();
        assert_eq!(loaded.language, "en");
        assert!(loaded.auto_sync);
    }

    #[test]
    fn config_save_rejects_unknown_language_without_writing() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("config-language-invalid");
        let result = config_save(SettingsPatchDto {
            config_directory: Some(config.root.to_string_lossy().into_owned()),
            default_shell: Some("bash".into()),
            backup_keep: Some(1),
            log_keep: Some(1),
            allow_relative_paths: Some(false),
            language: Some("fr".into()),
            auto_sync: Some(true),
        });
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("unsupported language"));
        assert!(!config.root.join("config.toml").exists());
    }

    #[test]
    fn config_save_patch_preserves_external_fields_not_in_the_draft() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("config-patch-external");
        // Initial persisted values from this window.
        config_save(SettingsPatchDto {
            default_shell: Some("bash".into()),
            backup_keep: Some(3),
            log_keep: Some(4),
            allow_relative_paths: Some(false),
            language: Some("zh".into()),
            auto_sync: Some(true),
            ..SettingsPatchDto::default()
        })
        .unwrap();
        // Another entry point (CLI `language en` / `config set`) updates the
        // language and log retention while this window holds a stale draft.
        let paths = AppPaths::discover(None);
        let mut external = paths.load_config().unwrap();
        external.runtime.language = "en".into();
        external.logs.keep_files = 9;
        external.save(&paths).unwrap();
        // The user only toggled Auto-sync in Settings and saves the draft.
        let saved = config_save(SettingsPatchDto {
            auto_sync: Some(false),
            ..SettingsPatchDto::default()
        })
        .unwrap();
        let reloaded = paths.load_config().unwrap();
        assert_eq!(reloaded.runtime.language, "en");
        assert_eq!(reloaded.logs.keep_files, 9);
        assert_eq!(reloaded.backups.rc_keep, 3);
        assert!(!reloaded.runtime.auto_sync);
        assert_eq!(saved.language, "en");
        assert!(!saved.auto_sync);
        assert_eq!(saved.log_keep, 9);
    }

    #[test]
    fn config_save_language_only_patch_keeps_other_external_changes() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("config-patch-language");
        let paths = AppPaths::discover(None);
        let mut external = AppConfig::default();
        external.backups.rc_keep = 7;
        external.runtime.auto_sync = false;
        external.runtime.allow_relative_paths = true;
        external.save(&paths).unwrap();
        // Settings language switch sends only the language field.
        let saved = config_save(SettingsPatchDto {
            language: Some("zh".into()),
            ..SettingsPatchDto::default()
        })
        .unwrap();
        let reloaded = paths.load_config().unwrap();
        assert_eq!(reloaded.runtime.language, "zh");
        assert_eq!(reloaded.backups.rc_keep, 7);
        assert!(!reloaded.runtime.auto_sync);
        assert!(reloaded.runtime.allow_relative_paths);
        assert_eq!(saved.backup_keep, 7);
        assert!(saved.allow_relative_paths);
        assert!(!saved.auto_sync);
    }

    #[test]
    fn config_save_empty_patch_is_a_no_op_that_still_reports_current_settings() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("config-patch-empty");
        let paths = AppPaths::discover(None);
        let mut external = AppConfig::default();
        external.runtime.language = "zh".into();
        external.backups.rc_keep = 5;
        external.save(&paths).unwrap();
        let before = std::fs::read_to_string(paths.config_file()).unwrap();
        let saved = config_save(SettingsPatchDto::default()).unwrap();
        assert_eq!(saved.language, "zh");
        assert_eq!(saved.backup_keep, 5);
        assert_eq!(
            std::fs::read_to_string(paths.config_file()).unwrap(),
            before
        );
    }

    #[test]
    fn config_get_ignores_unknown_persisted_language() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("config-language-unknown");
        let paths = AppPaths::discover(None);
        let mut app_config = aliasmgr_core::config::AppConfig::default();
        app_config.runtime.language = "fr".into();
        app_config.save(&paths).unwrap();
        assert_eq!(config_get().unwrap().language, "en");
    }

    fn configure_powershell_profiles(root: &Path) {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.powershell5_profile_path = Some(root.join("ps5-profile.ps1"));
        config.shells.powershell7_profile_path = Some(root.join("ps7-profile.ps1"));
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.save(&paths).unwrap();
    }

    #[test]
    fn sync_aliases_writes_powershell_files_with_the_definition() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-powershell");
        configure_powershell_profiles(&config.root);
        // A real, existing target whose path contains spaces. Creating it under
        // the isolated config root keeps the test hermetic across machines.
        let target = config
            .root
            .join("Program Files")
            .join("LocalSend")
            .join("localsend_app.exe");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"stub").unwrap();
        let target_string = target.to_string_lossy().into_owned();

        // Store the record directly; this test exercises the sync/page path,
        // while the strict create preflight has its own coverage below.
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "lsend2".into(),
                executable: target_string.clone(),
                shells: vec![ShellKind::PowerShell5, ShellKind::PowerShell7],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        assert!(!run.failed, "{run:?}");
        assert_eq!(run.results.len(), 2);

        for result in &run.results {
            assert_eq!(result.status, "ok");
            assert!(result.error.is_none());
            let path = PathBuf::from(&result.generated_path);
            assert!(path.exists(), "missing {}", result.generated_path);
            let content = std::fs::read_to_string(&path).unwrap();
            assert!(content.contains("lsend2"), "{content}");
            assert!(content.contains("localsend_app.exe"), "{content}");
            assert!(
                content.contains("Program Files") && content.contains("LocalSend"),
                "the spaced temp target must be the one rendered: {content}"
            );
            assert!(content.contains(&target_string), "{content}");
            assert!(
                result.reload_command.starts_with(". '"),
                "{}",
                result.reload_command
            );
            assert!(result.reload_command.contains(&format!(
                "powershell{}.ps1",
                if result.shell == "powershell5" {
                    "5"
                } else {
                    "7"
                }
            )));
            assert!(!result.loader_installed, "no loader was installed yet");
        }

        assert!(config.root.join("generated/powershell5.ps1").exists());
        assert!(config.root.join("generated/powershell7.ps1").exists());

        // Installing the loader is reported by the next sync.
        shell_install("powershell7".into()).unwrap();
        let second = sync_aliases().unwrap();
        let seven = second
            .results
            .iter()
            .find(|result| result.shell == "powershell7")
            .unwrap();
        assert!(seven.loader_installed);
    }

    #[test]
    fn sync_aliases_with_no_aliases_is_a_noop() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-empty");

        let run = sync_aliases().unwrap();
        assert!(!run.failed);
        assert!(run.results.is_empty());
        assert_eq!(run.revision, 1);
        assert!(!config.root.join("generated").exists());
    }

    #[test]
    fn sync_aliases_reports_partial_failures() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-partial");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "good".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "bad".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Zsh],
                advanced_shell_mode: true,
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        assert!(run.failed);
        assert_eq!(run.results.len(), 2);
        let bash = run
            .results
            .iter()
            .find(|result| result.shell == "bash")
            .unwrap();
        let zsh = run
            .results
            .iter()
            .find(|result| result.shell == "zsh")
            .unwrap();
        assert_eq!(bash.status, "ok");
        assert_eq!(bash.error_code, None);
        assert_eq!(zsh.status, "failed");
        assert_eq!(
            zsh.error_code.as_deref(),
            Some("sync_invalid_alias"),
            "an unsupported alias mode carries a specific code, not the generic render failure"
        );
        assert!(zsh
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("advanced"));
        assert!(PathBuf::from(&bash.generated_path).exists());
    }

    #[test]
    fn sync_aliases_collects_io_failures_and_keeps_every_shell_row() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-collect-io");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "multi".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        // A file where the generated directory must go makes every write fail
        // with an I/O error, but the run still returns one row per shell.
        std::fs::write(config.root.join("generated"), "not a directory").unwrap();

        let run = sync_aliases().unwrap();
        assert!(run.failed);
        assert_eq!(run.results.len(), 2, "I/O failure must not abort the run");
        for result in &run.results {
            assert_eq!(result.status, "failed");
            let code = result.error_code.as_deref().unwrap_or_default();
            assert!(code.starts_with("sync_"), "unexpected code: {code}");
            assert!(!code.contains("os error"), "the code must stay stable");
            assert!(result.error.is_some(), "detail is kept for diagnostics");
            assert!(!result.reload_command.is_empty());
        }
    }

    #[test]
    fn sync_aliases_surfaces_orchestration_errors() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-error");
        std::fs::write(config.root.join("aliases.db"), b"not a database").unwrap();
        let code = sync_aliases().unwrap_err();
        assert!(
            code == "sync_database" || code == "sync_io",
            "orchestration failures must return a stable code, got {code}"
        );
        assert!(!code.contains("os error"));
    }

    #[test]
    fn sync_and_loader_error_codes_are_stable() {
        use aliasmgr_core::error::AliasError;
        use std::io::{Error, ErrorKind};

        assert_eq!(
            sync_error_code(&AliasError::Io(Error::from(ErrorKind::PermissionDenied))),
            "sync_permission"
        );
        assert_eq!(
            sync_error_code(&AliasError::Io(Error::from(ErrorKind::NotFound))),
            "sync_missing"
        );
        assert_eq!(
            sync_error_code(&AliasError::Io(Error::from(ErrorKind::Other))),
            "sync_io"
        );
        assert_eq!(sync_error_code(&AliasError::UnsafePath), "sync_unsafe");
        assert_eq!(sync_error_code(&AliasError::LockTimeout), "sync_locked");

        assert_eq!(
            loader_error_code(&AliasError::Io(Error::from(ErrorKind::PermissionDenied))),
            "loader_permission"
        );
        assert_eq!(loader_error_code(&AliasError::UnsafePath), "loader_unsafe");
        assert_eq!(
            loader_error_code(&AliasError::ShellNotInstalled),
            "loader_unsupported"
        );
    }

    #[test]
    fn generated_read_error_codes_distinguish_failure_kinds() {
        use std::io::ErrorKind;
        assert_eq!(
            generated_read_error_code(ErrorKind::NotFound),
            "generated_missing"
        );
        assert_eq!(
            generated_read_error_code(ErrorKind::PermissionDenied),
            "generated_permission"
        );
        assert_eq!(
            generated_read_error_code(ErrorKind::InvalidData),
            "generated_unreadable"
        );
        assert_eq!(
            generated_read_error_code(ErrorKind::Other),
            "generated_read_error"
        );
    }

    #[test]
    fn sync_reports_loader_errors_instead_of_pointing_to_install() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-loader-unsafe");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        std::fs::write(
            &profile,
            format!(
                "{}\nuser middle\n{}\n",
                aliasmgr_core::shells::common::END_MARKER,
                aliasmgr_core::shells::common::START_MARKER
            ),
        )
        .unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        let bash = run
            .results
            .iter()
            .find(|result| result.shell == "bash")
            .unwrap();
        assert!(!bash.loader_installed);
        assert_eq!(
            bash.loader_error_code.as_deref(),
            Some("loader_unsafe"),
            "sync must report the real loader problem, not a generic install hint"
        );
    }

    #[test]
    fn invalid_utf8_profile_is_loader_unreadable_and_never_rewritten() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("loader-invalid-utf8");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        let bytes = [0xFFu8, 0xFE, 0x00, 0x80];
        std::fs::write(&profile, bytes).unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        let bash = run
            .results
            .iter()
            .find(|result| result.shell == "bash")
            .unwrap();
        assert_eq!(
            bash.loader_error_code.as_deref(),
            Some("loader_unreadable"),
            "invalid UTF-8 must map to the exact unreadable code"
        );
        assert!(!bash.loader_installed);
        assert_eq!(std::fs::read(&profile).unwrap(), bytes);

        assert_eq!(uninstall_confirm(false).unwrap_err(), "loader_unreadable");
        assert_eq!(
            std::fs::read(&profile).unwrap(),
            bytes,
            "uninstall must not rewrite an unreadable profile"
        );
    }

    #[test]
    fn sync_reports_unreadable_loader_profiles_with_a_code() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-loader-unreadable");
        configure_powershell_profiles(&config.root);
        let directory = config.root.join("bashrc-is-a-directory");
        std::fs::create_dir_all(&directory).unwrap();
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut app_config = paths.load_config().unwrap();
        app_config.shells.bash_rc_path = Some(directory);
        app_config.save(&paths).unwrap();
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        let bash = run
            .results
            .iter()
            .find(|result| result.shell == "bash")
            .unwrap();
        let code = bash.loader_error_code.as_deref().unwrap_or_default();
        assert!(code.starts_with("loader_"), "unexpected code: {code}");
        assert!(!code.contains("os error"));
        assert!(!bash.loader_installed);
    }

    #[test]
    fn uninstall_returns_a_stable_loader_code_for_unsafe_markers() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-loader-unsafe");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        std::fs::write(
            &profile,
            format!(
                "{}\nuser middle\n{}\n",
                aliasmgr_core::shells::common::END_MARKER,
                aliasmgr_core::shells::common::START_MARKER
            ),
        )
        .unwrap();

        assert_eq!(uninstall_confirm(false).unwrap_err(), "loader_unsafe");
        assert!(
            std::fs::read_to_string(&profile)
                .unwrap()
                .contains("user middle"),
            "uninstall must not rewrite the malformed profile"
        );
    }

    #[test]
    fn uninstall_confirm_clears_shell_integration_intent_for_startup_state() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-enabled-intent");
        configure_powershell_profiles(&config.root);
        std::fs::write(
            config.root.join("bashrc"),
            "user line
",
        )
        .unwrap();
        shell_install("bash".into()).unwrap();
        shell_set_shell_enabled("bash".into(), true).unwrap();
        let before = shell_startup_state().unwrap();
        assert!(
            before
                .shells
                .iter()
                .any(|status| status.shell == "bash" && status.enabled),
            "enabled intent must be visible before uninstall: {:?}",
            before
        );
        uninstall_confirm(false).unwrap();
        let after = shell_startup_state().unwrap();
        assert!(
            after.invalid_enabled.is_empty(),
            "uninstall must not leave an attention warning behind: {:?}",
            after
        );
        assert!(
            after.shells.iter().all(|status| !status.enabled),
            "all shells must be disabled after uninstall: {:?}",
            after
        );
        let config_toml = std::fs::read_to_string(config.root.join("config.toml")).unwrap();
        let reloaded = AppPaths {
            root: config.root.clone(),
        }
        .load_config()
        .unwrap();
        assert!(reloaded.shells.enabled.is_empty(), "{config_toml}");
    }

    #[test]
    fn uninstall_preview_uses_shared_plan_and_never_writes() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-preview-plan");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        let loader = aliasmgr_core::shells::common::render_loader(
            &AppPaths {
                root: config.root.clone(),
            }
            .generated_path("bash"),
        );
        let content =
            aliasmgr_core::shells::common::install_loader("user line\n", &loader).unwrap();
        std::fs::write(&profile, &content).unwrap();
        std::fs::create_dir_all(config.root.join("generated")).unwrap();
        std::fs::write(config.root.join("generated/bash.sh"), "generated\n").unwrap();
        std::fs::write(config.root.join("aliases.db"), "db\n").unwrap();
        std::fs::write(config.root.join("aliases.db.open.lock"), "pid=1\n").unwrap();
        std::fs::write(config.root.join("operation.journal"), "state=completed\n").unwrap();
        std::fs::create_dir_all(config.root.join("backups/db")).unwrap();
        std::fs::write(config.root.join("backups/db/old.db"), "old\n").unwrap();
        let target = config.root.join("tool.py");
        std::fs::write(&target, "print(1)\n").unwrap();

        let retain = uninstall_preview(false).unwrap();
        assert_eq!(retain.mode, "retain");
        assert!(retain.can_apply);
        assert!(retain.target_files_never_deleted);
        assert!(retain.config_retained);
        assert!(retain.config_exists);
        assert!(retain.purge_deletions.is_empty());
        assert!(retain.database_exists);
        assert!(retain.journal_exists);
        assert_eq!(retain.retained_data_files.len(), 4);
        for suffix in [
            "generated/bash.sh",
            "aliases.db",
            "aliases.db.open.lock",
            "operation.journal",
        ] {
            assert!(
                retain
                    .retained_data_files
                    .iter()
                    .any(|path| Path::new(path).ends_with(suffix)),
                "retained_data_files must expose {suffix}: {:?}",
                retain.retained_data_files
            );
        }
        assert!(retain
            .retained_backups
            .iter()
            .any(|path| Path::new(path).ends_with("backups/db")));
        let bash = retain
            .loaders
            .iter()
            .find(|loader| loader.shells == vec!["bash".to_string()])
            .unwrap();
        assert_eq!(bash.state, "present");
        assert!(bash.will_remove_block);
        assert!(bash.will_backup);
        assert!(bash
            .backup_dir
            .as_deref()
            .is_some_and(|dir| Path::new(dir).ends_with("backups/rc")));

        let purge = uninstall_preview(true).unwrap();
        assert_eq!(purge.mode, "purge");
        assert_eq!(purge.purge_deletions.len(), 4);
        assert!(purge
            .purge_deletions
            .iter()
            .any(|path| Path::new(path).ends_with("aliases.db")));
        assert!(purge
            .purge_deletions
            .iter()
            .any(|path| Path::new(path).ends_with("aliases.db.open.lock")));
        assert!(purge
            .purge_deletions
            .iter()
            .any(|path| Path::new(path).ends_with("generated/bash.sh")));
        assert!(purge
            .purge_deletions
            .iter()
            .any(|path| Path::new(path).ends_with("operation.journal")));
        assert!(
            purge.retained_data_files.is_empty(),
            "purge plans retain no data files"
        );

        // The preview must be read-only: profile, data files, backups untouched.
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), content);
        assert!(config.root.join("aliases.db").exists());
        assert!(config.root.join("aliases.db.open.lock").exists());
        assert!(config.root.join("generated/bash.sh").exists());
        assert!(config.root.join("operation.journal").exists());
        assert!(config.root.join("backups/db/old.db").exists());
        assert!(target.exists());
        assert_eq!(
            std::fs::read_dir(config.root.join("backups/rc"))
                .unwrap()
                .count(),
            0,
            "preview must not create a profile backup"
        );

        // Unsafe markers block the plan and refuse confirmation before writing.
        let malformed = format!(
            "{}\nuser middle\n{}\n",
            aliasmgr_core::shells::common::END_MARKER,
            aliasmgr_core::shells::common::START_MARKER
        );
        std::fs::write(&profile, &malformed).unwrap();
        let blocked = uninstall_preview(true).unwrap();
        assert!(!blocked.can_apply);
        assert_eq!(blocked.blockers.len(), 1);
        assert_eq!(blocked.blockers[0].code, "loader_unsafe");
        assert_eq!(uninstall_confirm(true).unwrap_err(), "loader_unsafe");
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), malformed);
        assert!(config.root.join("aliases.db").exists());
        assert!(config.root.join("aliases.db.open.lock").exists());
        assert!(config.root.join("generated/bash.sh").exists());
    }

    #[test]
    fn uninstall_confirm_purge_removes_only_managed_files_and_keeps_backups_and_targets() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-confirm-purge");
        configure_powershell_profiles(&config.root);
        let target = config.root.join("script.py");
        std::fs::write(&target, "print(1)\n").unwrap();
        std::fs::write(config.root.join("aliases.db"), "db\n").unwrap();
        std::fs::write(config.root.join("aliases.db.open.lock"), "pid=1\n").unwrap();
        std::fs::write(config.root.join("operation.journal"), "state=completed\n").unwrap();
        std::fs::create_dir_all(config.root.join("generated")).unwrap();
        for file in ["bash.sh", "zsh.sh", "powershell5.ps1", "powershell7.ps1"] {
            std::fs::write(config.root.join("generated").join(file), "generated\n").unwrap();
        }
        std::fs::create_dir_all(config.root.join("backups/rc")).unwrap();
        std::fs::write(config.root.join("backups/rc/old.bak"), "backup\n").unwrap();
        let profile = config.root.join("bashrc");
        std::fs::write(&profile, "user line\n").unwrap();
        shell_install("bash".into()).unwrap();
        let loaded = std::fs::read_to_string(&profile).unwrap();
        assert!(loaded.contains(aliasmgr_core::shells::common::START_MARKER));

        let outcome = uninstall_confirm(true).unwrap();
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert!(target.exists());
        assert!(config.root.join("backups/rc/old.bak").exists());
        assert!(config.root.join("config.toml").exists());
        assert!(!config.root.join("aliases.db").exists());
        assert!(!config.root.join("aliases.db.open.lock").exists());
        assert!(!config.root.join("operation.journal").exists());
        for file in ["bash.sh", "zsh.sh", "powershell5.ps1", "powershell7.ps1"] {
            assert!(!config.root.join("generated").join(file).exists());
        }
        let after = std::fs::read_to_string(&profile).unwrap();
        assert!(!after.contains(aliasmgr_core::shells::common::START_MARKER));
        assert_eq!(after, "user line\n");
        // Backup created by removing the loader is kept as well.
        // shell_install backed up the profile, old.bak existed, and uninstall
        // backed up the profile again before removing the loader block.
        let profile_backups = std::fs::read_dir(config.root.join("backups/rc"))
            .unwrap()
            .count();
        assert_eq!(profile_backups, 3);
    }

    #[test]
    fn uninstall_confirm_reports_config_update_failure_as_partial_result() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-partial-config");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        std::fs::write(&profile, "user line\n").unwrap();
        shell_install("bash".into()).unwrap();
        shell_set_shell_enabled("bash".into(), true).unwrap();
        let config_file = config.root.join("config.toml");
        let before = std::fs::read_to_string(&config_file).unwrap();
        assert!(before.contains("\"bash\""), "{before}");
        let original_permissions = std::fs::metadata(&config_file).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        std::fs::set_permissions(&config_file, permissions).unwrap();

        // The profiles are cleaned first and only the config save fails: the
        // command must report a completed-with-errors result rather than Err,
        // so the GUI leaves the review step and refreshes (F2-04).
        let outcome = uninstall_confirm(false).unwrap();
        assert_eq!(outcome.errors.len(), 1, "{:?}", outcome.errors);
        assert_eq!(outcome.errors[0].code, "config_update_failed");
        assert_eq!(
            outcome.errors[0].path.as_deref(),
            Some(config_file.to_string_lossy().as_ref())
        );
        assert!(!std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(
            std::fs::read_to_string(&config_file)
                .unwrap()
                .contains("\"bash\""),
            "failed config save must leave the existing config untouched"
        );

        // Restore write permission so the temp directory can be removed.
        std::fs::set_permissions(&config_file, original_permissions).unwrap();
    }

    #[test]
    fn uninstall_confirm_leaves_non_utf8_config_untouched_best_effort() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("uninstall-non-utf8-config");
        // Without a readable config the legacy config-root fallback profile is
        // still resolved and cleaned.
        let profile = config.root.join(".bashrc");
        let marked = format!(
            "user line\n{}\n# managed\n{}\n",
            aliasmgr_core::shells::common::START_MARKER,
            aliasmgr_core::shells::common::END_MARKER
        );
        std::fs::write(&profile, marked).unwrap();
        let config_file = config.root.join("config.toml");
        let bytes = vec![0xFFu8, 0xFE];
        std::fs::write(&config_file, &bytes).unwrap();

        // Invalid UTF-8 is malformed configuration, not an unreadable-config
        // partial failure: profiles are still cleaned best-effort and the file
        // is left byte-for-byte untouched (F2-04 review).
        let outcome = uninstall_confirm(false).unwrap();
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "user line\n");
        assert_eq!(std::fs::read(&config_file).unwrap(), bytes);
    }

    #[test]
    fn generated_preview_distinguishes_missing_unreadable_and_valid_files() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-errors");

        let missing = generated_preview("bash".into()).unwrap_err();
        assert_eq!(missing, "generated_missing:bash");

        let generated = config.root.join("generated/bash.sh");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();
        assert_eq!(
            generated_preview("bash".into()).unwrap_err(),
            "generated_unreadable:bash"
        );

        std::fs::write(&generated, "alias gs='git status'\n").unwrap();
        assert_eq!(
            generated_preview("bash".into()).unwrap(),
            "alias gs='git status'\n"
        );

        // Unsupported shells are rejected before touching the filesystem.
        assert_eq!(
            generated_preview("fish".into()).unwrap_err(),
            "generated_unsupported_shell"
        );
        assert!(generated_preview("nope".into()).is_err());
        assert!(generated_preview(String::new()).is_err());
    }

    #[test]
    fn generated_preview_masks_sensitive_environment_values_without_touching_the_file() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-sensitive-env");
        let generated = config.root.join("generated");
        std::fs::create_dir_all(&generated).unwrap();
        let marker = "X05_MARKER_GENERATED_PREVIEW";

        let bash_file = generated.join("bash.sh");
        let bash_content = format!(
            "# Alias Manager
# revision: 2
demo() {{ ( command env 'API_KEY={marker}' 'FOO=bar' 'db_password={marker}' 'cmd' \"$@\" ); }}
# file_checksum: abc
"
        );
        std::fs::write(&bash_file, &bash_content).unwrap();
        let bash_preview = generated_preview("bash".into()).unwrap();
        assert!(!bash_preview.contains(marker), "{bash_preview}");
        assert!(bash_preview.contains("'API_KEY=***'"), "{bash_preview}");
        assert!(bash_preview.contains("'db_password=***'"), "{bash_preview}");
        assert!(bash_preview.contains("'FOO=bar'"), "{bash_preview}");
        assert!(
            bash_preview.contains("# file_checksum: abc"),
            "{bash_preview}"
        );
        assert_eq!(
            std::fs::read_to_string(&bash_file).unwrap(),
            bash_content,
            "preview masking must not rewrite the generated file"
        );

        let ps_file = generated.join("powershell7.ps1");
        let ps_content = format!(
            "# Alias Manager
# revision: 2
function global:demo {{
    try {{
        [Environment]::SetEnvironmentVariable('TOKEN', '{marker}')
        [Environment]::SetEnvironmentVariable('FOO', 'bar')
        [Environment]::SetEnvironmentVariable('TOKEN', $__aliasmgr_environment['TOKEN'])
    }}
}}
"
        );
        std::fs::write(&ps_file, &ps_content).unwrap();
        let ps_preview = generated_preview("powershell7".into()).unwrap();
        assert!(!ps_preview.contains(marker), "{ps_preview}");
        assert!(
            ps_preview.contains("[Environment]::SetEnvironmentVariable('TOKEN', '***')"),
            "{ps_preview}"
        );
        assert!(
            ps_preview.contains("[Environment]::SetEnvironmentVariable('FOO', 'bar')"),
            "{ps_preview}"
        );
        assert!(
            ps_preview.contains(
                "[Environment]::SetEnvironmentVariable('TOKEN', $__aliasmgr_environment['TOKEN'])"
            ),
            "{ps_preview}"
        );
        assert_eq!(std::fs::read_to_string(&ps_file).unwrap(), ps_content);
    }

    #[test]
    fn generated_preview_handles_equals_keys_and_equals_executables_using_db_keys() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-equals");
        let generated = config.root.join("generated");
        std::fs::create_dir_all(&generated).unwrap();
        let marker = "X05_MARKER_EQUALS_PREVIEW";
        let mut alias = AliasRecord {
            name: "demo".into(),
            executable: "C:/tools/a=b/cmd".into(),
            fixed_args: vec!["PASSWORD=literal-arg".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("FOO=TOKEN".into(), marker.into());
        alias.environment.insert("NORMAL".into(), "ok".into());
        alias.environment.insert("PASSWORD".into(), marker.into());
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database.insert_alias(&alias).unwrap();
        drop(database);

        let bash_file = generated.join("bash.sh");
        std::fs::write(
            &bash_file,
            format!(
                "# Alias Manager
demo() {{ ( command env 'FOO=TOKEN={marker}' 'NORMAL=ok' 'PASSWORD={marker}' 'C:/tools/a=b/cmd' 'PASSWORD=literal-arg' ); }}
"
            ),
        )
        .unwrap();

        let preview = generated_preview("bash".into()).unwrap();
        assert!(!preview.contains(marker), "{preview}");
        assert!(preview.contains("'FOO=TOKEN=***'"), "{preview}");
        assert!(preview.contains("'PASSWORD=***'"), "{preview}");
        assert!(preview.contains("'NORMAL=ok'"), "{preview}");
        assert!(preview.contains("'C:/tools/a=b/cmd'"), "{preview}");
        assert!(
            preview.contains("'PASSWORD=literal-arg'"),
            "a fixed argument after an executable path containing '=' stays untouched: {preview}"
        );
    }

    #[test]
    fn generated_preview_masks_stale_generated_env_after_db_key_removed() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-stale-env");
        let generated = config.root.join("generated");
        std::fs::create_dir_all(&generated).unwrap();
        let marker = "X05_MARKER_STALE_ENV";
        // The database only knows PASSWORD now; the old file still has FOO.
        let mut alias = AliasRecord {
            name: "demo".into(),
            executable: "C:/tools/token-cli/a=b/app.exe".into(),
            fixed_args: vec!["PASSWORD=literal-arg".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("PASSWORD".into(), marker.into());
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database.insert_alias(&alias).unwrap();
        drop(database);

        std::fs::write(
            generated.join("bash.sh"),
            format!(
                "# Alias Manager
demo() {{ ( command env 'FOO=bar' 'PASSWORD={marker}' 'C:/tools/token-cli/a=b/app.exe' 'PASSWORD=literal-arg' ); }}
"
            ),
        )
        .unwrap();

        let preview = generated_preview("bash".into()).unwrap();
        assert!(!preview.contains(marker), "{preview}");
        assert!(preview.contains("'FOO=bar'"), "{preview}");
        assert!(preview.contains("'PASSWORD=***'"), "{preview}");
        assert!(
            preview.contains("'C:/tools/token-cli/a=b/app.exe'"),
            "executable with sensitive name and '=' stays intact: {preview}"
        );
        assert!(
            preview.contains("'PASSWORD=literal-arg'"),
            "fixed argument after the executable boundary stays intact: {preview}"
        );
        assert!(!preview.contains("'=***'"), "{preview}");
    }

    #[test]
    fn generated_preview_preserves_sensitive_named_executables() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-sensitive-name");
        let generated = config.root.join("generated");
        std::fs::create_dir_all(&generated).unwrap();
        let executable = "C:/tools/token-cli/bin/app.exe";
        let mut alias = AliasRecord {
            name: "demo".into(),
            executable: executable.into(),
            fixed_args: vec!["PASSWORD=literal-arg".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("FOO".into(), "bar".into());
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        database.insert_alias(&alias).unwrap();
        drop(database);

        std::fs::write(
            generated.join("bash.sh"),
            format!(
                "# Alias Manager
demo() {{ ( command env 'FOO=bar' '{executable}' 'PASSWORD=literal-arg' ); }}
"
            ),
        )
        .unwrap();

        let preview = generated_preview("bash".into()).unwrap();
        assert!(preview.contains(&format!("'{executable}'")), "{preview}");
        assert!(preview.contains("'FOO=bar'"), "{preview}");
        assert!(preview.contains("'PASSWORD=literal-arg'"), "{preview}");
        assert!(!preview.contains("'=***'"), "{preview}");
    }

    #[test]
    fn generated_preview_reports_non_permission_read_errors_as_a_code() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("preview-directory");
        // A directory at the generated path cannot be read as a file.
        std::fs::create_dir_all(config.root.join("generated/bash.sh")).unwrap();
        let error = generated_preview("bash".into()).unwrap_err();
        assert!(
            error.starts_with("generated_read_error:")
                || error.starts_with("generated_permission:"),
            "{error}"
        );
        assert!(
            !error.contains("os error"),
            "raw OS text must not leak: {error}"
        );
    }

    #[test]
    fn reload_command_uses_source_or_dot_source() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _config = TempConfig::new("reload-command");

        assert!(reload_command("bash".into())
            .unwrap()
            .starts_with("source '"));
        assert!(reload_command("zsh".into())
            .unwrap()
            .starts_with("source '"));
        assert!(reload_command("powershell5".into())
            .unwrap()
            .starts_with(". '"));
        assert!(reload_command("powershell7".into())
            .unwrap()
            .starts_with(". '"));
        assert!(reload_command("nope".into()).is_err());
        assert!(reload_command(String::new()).is_err());
    }

    #[test]
    fn shell_install_writes_the_loader_and_is_idempotent() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("shell-install");
        configure_powershell_profiles(&config.root);
        let profile = config.root.join("bashrc");
        std::fs::write(&profile, "user content\n").unwrap();

        let first = shell_install("bash".into()).unwrap();
        assert!(first.changed);
        assert!(first.installed);
        assert_eq!(first.target, profile.to_string_lossy());
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(content.contains("user content"));
        assert!(content.contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(content.contains(
            &AppPaths {
                root: config.root.clone()
            }
            .generated_path("bash")
            .to_string_lossy()
            .into_owned()
        ));

        let second = shell_install("bash".into()).unwrap();
        assert!(!second.changed, "re-install must be idempotent");
    }

    #[test]
    fn shell_install_rolls_back_profile_and_rotated_backups_on_write_failure() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("shell-install-rollback");
        configure_powershell_profiles(&config.root);
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut app_config = paths.load_config().unwrap();
        app_config.backups.rc_keep = 1;
        app_config.save(&paths).unwrap();
        let profile = config.root.join("bashrc");
        let original = "user content
";
        std::fs::write(&profile, original).unwrap();
        let backup_dir = config.root.join("backups/rc");
        std::fs::create_dir_all(&backup_dir).unwrap();
        let old_backup = backup_dir.join("rc-old.bak");
        std::fs::write(
            &old_backup,
            b"older backup
",
        )
        .unwrap();

        // A read-only profile accepts the backup copy, then fails the write;
        // rotation has already pruned the old backup by that point.
        let original_permissions = std::fs::metadata(&profile).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        std::fs::set_permissions(&profile, permissions).unwrap();

        let error = shell_install("bash".into()).unwrap_err();
        assert!(error.starts_with("loader_"), "unexpected error: {error}");

        assert_eq!(std::fs::read_to_string(&profile).unwrap(), original);
        let mut entries: Vec<_> = std::fs::read_dir(&backup_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec![std::ffi::OsString::from("rc-old.bak")],
            "the fresh backup must be removed and the rotated old backup restored"
        );
        assert_eq!(
            std::fs::read(&old_backup).unwrap(),
            b"older backup
"
        );

        std::fs::set_permissions(&profile, original_permissions).unwrap();
        let installed = shell_install("bash".into()).unwrap();
        assert!(installed.changed && installed.installed);
    }

    #[test]
    fn shell_install_reports_failures() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("shell-install-error");
        configure_powershell_profiles(&config.root);
        let directory = config.root.join("profile-dir");
        std::fs::create_dir_all(&directory).unwrap();
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut app_config = paths.load_config().unwrap();
        app_config.shells.bash_rc_path = Some(directory);
        app_config.save(&paths).unwrap();

        let bash_error = shell_install("bash".into()).unwrap_err();
        assert!(
            bash_error.starts_with("loader_"),
            "expected a stable loader code, got {bash_error}"
        );
        assert!(!bash_error.contains("os error"));
        assert_eq!(
            shell_install("fish".into()).unwrap_err(),
            "loader_unsupported"
        );
    }

    // ── R2.0 GUI shell setup, startup, preflight and auto-sync ─────

    /// Marks a fake shell executable runnable on Unix (detection checks the
    /// execute bits there; Windows only checks file presence).
    fn mark_executable(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let _ = path;
        }
    }

    fn fake_shell(root: &Path, name: &str) -> PathBuf {
        let path = root.join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        });
        std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&path);
        path
    }

    /// A configuration whose profile paths all live under the isolated config
    /// root and whose executables point at missing files, so detection is
    /// deterministic and never probes the developer's real shells.
    fn shell_config(root: &Path) -> aliasmgr_core::config::AppConfig {
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.shells.powershell5_profile_path = Some(root.join("ps5-profile.ps1"));
        config.shells.powershell7_profile_path = Some(root.join("ps7-profile.ps1"));
        for shell in ["bash", "zsh", "powershell5", "powershell7"] {
            config
                .shells
                .executables
                .insert(shell.into(), root.join(format!("missing-{shell}")));
        }
        config
    }

    fn save_shell_config(paths: &AppPaths, config: &aliasmgr_core::config::AppConfig) {
        config.save(paths).unwrap();
    }

    fn enabled_state(paths: &AppPaths) -> Vec<String> {
        paths.load_config().unwrap().shells.enabled
    }

    #[test]
    fn shell_status_lists_all_four_shells_and_tracks_detection_and_loader() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-status");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        save_shell_config(&paths, &shell_config(&temp.root));

        let statuses = shell_status().unwrap();
        assert_eq!(
            statuses
                .iter()
                .map(|status| status.shell.as_str())
                .collect::<Vec<_>>(),
            vec!["bash", "zsh", "powershell5", "powershell7"]
        );
        assert!(statuses.iter().all(|status| !status.detected));
        assert!(statuses.iter().all(|status| !status.enabled));
        assert!(statuses.iter().all(|status| status.action == "needs_path"));
        assert!(statuses
            .iter()
            .all(|status| status.loader_status == "missing"));

        // Persisting a manual executable makes the shell detected without
        // enabling it, and enabling changes only the intent.
        let mut config = paths.load_config().unwrap();
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        let statuses = shell_set_enabled(vec!["bash".into()]).unwrap();
        let bash = statuses
            .iter()
            .find(|status| status.shell == "bash")
            .unwrap();
        assert!(bash.detected);
        assert!(bash.enabled);
        assert_eq!(bash.action, "install_loader");
        assert_eq!(bash.loader_status, "missing");
        assert_eq!(bash.source, "manual");
        let expected_target = temp.root.join("bashrc").to_string_lossy().into_owned();
        assert_eq!(
            bash.loader_target.as_deref(),
            Some(expected_target.as_str())
        );

        // A confirmed setup installs the loader; a rescan reflects it.
        let outcome = shell_setup_apply("bash".into(), None, None).unwrap();
        assert!(outcome.loader_installed);
        let statuses = shell_status().unwrap();
        let bash = statuses
            .iter()
            .find(|status| status.shell == "bash")
            .unwrap();
        assert_eq!(bash.loader_status, "installed");
        assert_eq!(bash.action, "enable");
        assert!(temp.root.join("bashrc").exists());
    }

    #[test]
    fn shell_set_enabled_persists_canonical_values_and_rejects_unsupported() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-enable");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config.backups.rc_keep = 3;
        save_shell_config(&paths, &config);

        let statuses =
            shell_set_enabled(vec!["powershell7".into(), "bash".into(), "bash".into()]).unwrap();
        assert_eq!(enabled_state(&paths), vec!["bash", "powershell7"]);
        assert!(
            statuses
                .iter()
                .find(|status| status.shell == "bash")
                .unwrap()
                .enabled
        );
        assert!(!paths.load_config().unwrap().shells.enabled.is_empty());
        assert_eq!(paths.load_config().unwrap().backups.rc_keep, 3);

        let statuses = shell_set_enabled(vec!["zsh".into()]).unwrap();
        assert_eq!(enabled_state(&paths), vec!["zsh"]);
        assert!(
            !statuses
                .iter()
                .find(|status| status.shell == "bash")
                .unwrap()
                .enabled
        );

        let cleared = shell_set_enabled(Vec::new()).unwrap();
        assert!(enabled_state(&paths).is_empty());
        assert!(cleared.iter().all(|status| !status.enabled));

        let error = shell_set_enabled(vec!["fish".into()]).unwrap_err();
        assert!(error.contains("unsupported"), "{error}");
        assert!(enabled_state(&paths).is_empty());
    }

    #[test]
    fn shell_setup_plan_previews_target_and_block_without_writing() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-plan");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        let config_before = std::fs::read_to_string(paths.config_file()).unwrap();

        let plan = shell_setup_plan("bash".into(), None, None).unwrap();
        assert!(plan.detected);
        assert!(!plan.enabled);
        assert_eq!(plan.action, "install_loader");
        assert_eq!(plan.loader_status, "missing");
        let expected_target = temp.root.join("bashrc").to_string_lossy().into_owned();
        assert_eq!(
            plan.preview_target.as_deref(),
            Some(expected_target.as_str())
        );
        assert!(plan
            .loader_block
            .as_deref()
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(!temp.root.join("bashrc").exists(), "plan must not write");
        assert_eq!(
            std::fs::read_to_string(paths.config_file()).unwrap(),
            config_before
        );

        // Unsaved executable/profile overrides are previewed without persistence.
        let custom_profile = temp.root.join("custom-rc");
        let plan = shell_setup_plan(
            "zsh".into(),
            Some(fake_shell(&temp.root, "zsh").to_string_lossy().into_owned()),
            Some(custom_profile.to_string_lossy().into_owned()),
        )
        .unwrap();
        assert!(plan.detected);
        assert_eq!(plan.action, "install_loader");
        let expected_custom = custom_profile.to_string_lossy().into_owned();
        assert_eq!(
            plan.preview_target.as_deref(),
            Some(expected_custom.as_str())
        );
        assert!(!custom_profile.exists());
        let saved = paths.load_config().unwrap();
        assert!(saved
            .shells
            .executables
            .get("zsh")
            .unwrap()
            .ends_with("missing-zsh"));
        assert!(!saved.shells.enabled.contains(&"zsh".to_string()));
    }

    #[test]
    fn shell_setup_apply_enables_installs_loader_syncs_and_reports_reload() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-apply");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        let database = Database::open(temp.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let outcome = shell_setup_apply("bash".into(), None, None).unwrap();
        assert!(outcome.enabled);
        assert!(outcome.loader_changed);
        assert!(outcome.loader_installed);
        assert!(outcome.loader_error.is_none());
        assert!(outcome.sync_error.is_none());
        assert_eq!(enabled_state(&paths), vec!["bash"]);

        let profile = temp.root.join("bashrc");
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(content.contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(content.contains("bash.sh"));
        let generated = std::fs::read_to_string(temp.root.join("generated/bash.sh")).unwrap();
        assert!(generated.contains("gs"), "{generated}");

        let run = outcome.sync.expect("apply syncs the shell");
        assert!(!run.failed);
        assert_eq!(run.results.len(), 1);
        assert_eq!(run.results[0].shell, "bash");
        assert_eq!(run.results[0].status, "ok");
        let reload = outcome.reload_command.unwrap();
        assert!(reload.starts_with("source "));
        assert!(reload.contains("bash.sh"));

        // Re-applying is idempotent: the loader block is not rewritten.
        let second = shell_setup_apply("bash".into(), None, None).unwrap();
        assert!(!second.loader_changed);
        assert!(second.loader_installed);
    }

    #[test]
    fn shell_setup_apply_persists_manual_paths_for_a_not_detected_shell() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-manual");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        save_shell_config(&paths, &shell_config(&temp.root));
        let executable = fake_shell(&temp.root, "zsh");
        let profile = temp.root.join("manual-zshrc");

        let outcome = shell_setup_apply(
            "zsh".into(),
            Some(executable.to_string_lossy().into_owned()),
            Some(profile.to_string_lossy().into_owned()),
        )
        .unwrap();
        assert!(outcome.loader_installed);
        assert!(profile.exists());
        let saved = paths.load_config().unwrap();
        assert_eq!(
            saved.shells.executables.get("zsh").cloned(),
            Some(executable)
        );
        assert_eq!(saved.shells.zsh_rc_path, Some(profile));
        assert_eq!(saved.shells.enabled, vec!["zsh"]);
    }

    #[test]
    fn shell_setup_apply_reports_stable_setup_errors() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-setup-errors");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        save_shell_config(&paths, &shell_config(&temp.root));

        let missing = shell_setup_apply("bash".into(), None, None).unwrap_err();
        assert!(missing.starts_with("setup_not_ready:"), "{missing}");
        assert!(missing.contains("not found"));
        assert!(enabled_state(&paths).is_empty());

        let relative = shell_setup_apply(
            "bash".into(),
            Some(
                fake_shell(&temp.root, "bash")
                    .to_string_lossy()
                    .into_owned(),
            ),
            Some("relative/.bashrc".into()),
        )
        .unwrap_err();
        assert!(relative.starts_with("setup_config:"), "{relative}");
        assert!(relative.contains("must be absolute"));
        assert!(enabled_state(&paths).is_empty());
    }

    #[test]
    fn shell_setup_plan_marks_wsl_bash_and_apply_refuses_to_write_a_windows_profile() {
        if !cfg!(windows) {
            return;
        }
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-wsl");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        // A fake SystemRoot makes this test run even when the host has no
        // real System32\bash.exe.
        let system_root = temp.root.join("FakeSystemRoot");
        let launcher = fake_wsl_launcher(&system_root);
        let _env = EnvGuard::set("SystemRoot", &system_root);
        let mut config = shell_config(&temp.root);
        config.shells.executables.insert("bash".into(), launcher);
        save_shell_config(&paths, &config);

        let plan = shell_setup_plan("bash".into(), None, None).unwrap();
        assert!(plan.wsl, "fake System32 launcher must be detected as WSL");
        assert!(plan.detected);
        assert_eq!(plan.action, "wsl_manual");
        assert!(!temp.root.join("bashrc").exists());

        let error = shell_setup_apply("bash".into(), None, None).unwrap_err();
        assert!(error.starts_with("setup_not_ready:"), "{error}");
        assert!(error.contains("WSL"));
        assert!(enabled_state(&paths).is_empty());
        assert!(!temp.root.join("bashrc").exists());
    }

    #[test]
    fn shell_setup_skip_persists_an_empty_config_and_is_shown_once() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-skip");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        assert!(!paths.config_file().exists());
        let before = shell_startup_state().unwrap();
        assert!(before.first_run);
        assert!(before.auto_sync, "auto_sync defaults to true");
        assert_eq!(before.shells.len(), 4);
        assert!(before.invalid_enabled.is_empty());

        shell_setup_skip().unwrap();
        assert!(paths.config_file().exists());
        assert!(enabled_state(&paths).is_empty());

        let after = shell_startup_state().unwrap();
        assert!(!after.first_run, "skip must not show the full wizard again");
        assert!(after.invalid_enabled.is_empty());
    }

    #[test]
    fn shell_startup_state_reports_invalid_enabled_and_newly_detected_shells() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-startup");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        config
            .shells
            .executables
            .insert("zsh".into(), fake_shell(&temp.root, "zsh"));
        config.shells.enabled = vec!["bash".into()];
        save_shell_config(&paths, &config);

        let state = shell_startup_state().unwrap();
        assert!(!state.first_run);
        assert!(state.auto_sync);
        assert_eq!(state.invalid_enabled, vec!["bash"]);
        assert_eq!(state.newly_detected, vec!["zsh"]);
        let bash = state
            .shells
            .iter()
            .find(|status| status.shell == "bash")
            .unwrap();
        assert!(bash.enabled);
        assert_eq!(bash.loader_status, "missing");

        // A confirmed setup clears the invalid banner and keeps zsh available
        // as an optional (not forced) enable prompt.
        shell_setup_apply("bash".into(), None, None).unwrap();
        let state = shell_startup_state().unwrap();
        assert!(state.invalid_enabled.is_empty());
        assert_eq!(state.newly_detected, vec!["zsh"]);

        // An enabled shell whose executable disappears is also flagged even if
        // an old loader block remains (uninstalled shell / stale integration).
        let mut uninstalled = paths.load_config().unwrap();
        uninstalled
            .shells
            .executables
            .insert("bash".into(), temp.root.join("gone-bash"));
        save_shell_config(&paths, &uninstalled);
        let state = shell_startup_state().unwrap();
        assert_eq!(state.invalid_enabled, vec!["bash"]);
    }

    #[test]
    fn preflight_blocks_saving_until_the_target_shell_is_enabled_and_loaded() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("preflight");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);

        let mut dto = preview_dto();
        dto.shells = vec!["bash".into()];
        let blocked = create_alias(dto.clone()).unwrap();
        assert!(!blocked.saved);
        assert!(blocked.alias.is_none());
        assert!(!blocked.preflight.ok);
        assert_eq!(blocked.preflight.problems[0].code, "shell_disabled");
        assert_eq!(blocked.preflight.problems[0].shell, "bash");
        assert!(!temp.root.join("aliases.db").exists());

        // Enabled but without a loader block still blocks the save.
        shell_set_enabled(vec!["bash".into()]).unwrap();
        let blocked = create_alias(dto.clone()).unwrap();
        assert!(!blocked.saved);
        assert_eq!(blocked.preflight.problems[0].code, "loader_missing");
        assert!(!temp.root.join("aliases.db").exists());

        // Confirmed integration makes the same draft save and auto-sync.
        shell_setup_apply("bash".into(), None, None).unwrap();
        let saved = create_alias(dto).unwrap();
        assert!(saved.saved, "{:?}", saved.preflight.problems);
        assert!(saved.preflight.ok);
        assert!(saved.auto_sync.attempted);
        assert_eq!(
            saved.auto_sync.run.as_ref().unwrap().results[0].shell,
            "bash"
        );
        assert!(temp.root.join("generated/bash.sh").exists());
    }

    #[test]
    fn update_alias_preflight_is_strict_and_keeps_the_stored_revision_guard() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("preflight-update");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        config
            .shells
            .executables
            .insert("zsh".into(), fake_shell(&temp.root, "zsh"));
        save_shell_config(&paths, &config);
        shell_set_enabled(vec!["bash".into()]).unwrap();
        shell_setup_apply("bash".into(), None, None).unwrap();

        let mut dto = preview_dto();
        dto.shells = vec!["bash".into()];
        let saved = create_alias(dto.clone()).unwrap();
        assert!(saved.saved);
        let stored = saved.alias.unwrap();

        // Switching to a shell that is not enabled is refused and saves nothing.
        let mut edited = stored.clone();
        edited.shells = vec!["zsh".into()];
        let blocked = update_alias(edited.clone()).unwrap();
        assert!(!blocked.saved);
        assert_eq!(blocked.preflight.problems[0].code, "shell_disabled");

        // Enable the new shell but leave the loader invalid: still refused.
        shell_set_enabled(vec!["bash".into(), "zsh".into()]).unwrap();
        let blocked = update_alias(edited).unwrap();
        assert!(!blocked.saved);
        assert_eq!(blocked.preflight.problems[0].shell, "zsh");
        assert_eq!(blocked.preflight.problems[0].code, "loader_missing");

        // A stale revision is rejected after the preflight passes, so a
        // concurrent CLI/GUI write is never silently overwritten.
        shell_setup_apply("zsh".into(), None, None).unwrap();
        let mut stale = stored.clone();
        stale.shells = vec!["bash".into(), "zsh".into()];
        stale.revision = stored.revision + 99;
        assert!(update_alias(stale).is_err());
    }

    #[test]
    fn auto_sync_can_be_disabled_and_reports_the_reason() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("auto-sync-off");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        config.runtime.auto_sync = false;
        save_shell_config(&paths, &config);
        shell_set_enabled(vec!["bash".into()]).unwrap();
        shell_setup_apply("bash".into(), None, None).unwrap();

        let mut dto = preview_dto();
        dto.shells = vec!["bash".into()];
        let saved = create_alias(dto).unwrap();
        assert!(saved.saved);
        assert!(!saved.auto_sync.attempted);
        assert_eq!(saved.auto_sync.skipped_reason.as_deref(), Some("disabled"));
        assert!(saved.auto_sync.run.is_none());
        assert!(saved.auto_sync.error.is_none());
    }

    #[test]
    fn update_alias_auto_syncs_the_old_union_new_shells_and_retires_removed_shells() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("auto-sync-update");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        config
            .shells
            .executables
            .insert("zsh".into(), fake_shell(&temp.root, "zsh"));
        save_shell_config(&paths, &config);
        shell_set_enabled(vec!["bash".into()]).unwrap();
        shell_setup_apply("bash".into(), None, None).unwrap();

        let mut dto = preview_dto();
        dto.name = "moves".into();
        dto.shells = vec!["bash".into()];
        let saved = create_alias(dto).unwrap();
        assert!(saved.saved);
        let mut moved = saved.alias.unwrap();
        moved.shells = vec!["zsh".into()];

        // The zsh loader must be valid before the update can pass preflight.
        shell_set_enabled(vec!["bash".into(), "zsh".into()]).unwrap();
        shell_setup_apply("zsh".into(), None, None).unwrap();

        let result = update_alias(moved).unwrap();
        assert!(result.saved, "{:?}", result.preflight.problems);
        let run = result.auto_sync.run.expect("auto-sync runs");
        let shells: Vec<_> = run.results.iter().map(|r| r.shell.as_str()).collect();
        assert!(shells.contains(&"bash"), "old shell must sync: {shells:?}");
        assert!(shells.contains(&"zsh"), "new shell must sync: {shells:?}");
        assert!(run.results.iter().all(|r| r.status == "ok"));

        let database = Database::open(temp.root.join("aliases.db")).unwrap();
        assert!(database
            .managed_name_set(&ShellKind::Bash)
            .unwrap()
            .retired
            .contains(&"moves".to_string()));
        let bash_generated = std::fs::read_to_string(temp.root.join("generated/bash.sh")).unwrap();
        assert!(
            !bash_generated.contains("function moves"),
            "{bash_generated}"
        );
        let zsh_generated = std::fs::read_to_string(temp.root.join("generated/zsh.sh")).unwrap();
        assert!(zsh_generated.contains("moves"), "{zsh_generated}");
    }

    #[test]
    fn auto_sync_failures_are_reported_instead_of_swallowed() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("auto-sync-failure");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        shell_set_enabled(vec!["bash".into()]).unwrap();
        shell_setup_apply("bash".into(), None, None).unwrap();

        // Make the generated directory unwritable by placing a file there.
        std::fs::remove_dir_all(temp.root.join("generated")).unwrap();
        std::fs::write(temp.root.join("generated"), "not a directory").unwrap();

        let mut dto = preview_dto();
        dto.shells = vec!["bash".into()];
        let saved = create_alias(dto).unwrap();
        assert!(saved.saved, "the database write still succeeds");
        assert!(saved.auto_sync.attempted);
        assert!(saved.auto_sync.error.is_none());
        let run = saved
            .auto_sync
            .run
            .expect("per-shell failures are collected");
        assert!(run.failed);
        assert_eq!(run.results.len(), 1);
        assert_eq!(run.results[0].status, "failed");
        assert!(run.results[0]
            .error_code
            .as_deref()
            .unwrap_or_default()
            .starts_with("sync_"));

        // An orchestration failure (unreadable database) is a stable error.
        std::fs::write(temp.root.join("aliases.db"), b"not a database").unwrap();
        let failed = auto_sync_after_write(&paths, &[ShellKind::Bash]);
        assert!(failed.attempted);
        assert!(failed.run.is_none());
        assert!(failed.error.is_some());
        assert_eq!(failed.error_code.as_deref(), Some("sync_database"));
    }

    #[test]
    fn import_preview_does_not_sync_and_confirm_syncs_once() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("import-auto-sync");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        shell_set_enabled(vec!["bash".into()]).unwrap();
        shell_setup_apply("bash".into(), None, None).unwrap();
        std::fs::remove_dir_all(temp.root.join("generated")).unwrap();

        let content = export_content(&[AliasRecord {
            name: "imported".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        }]);
        let preview = import_preview_content(content.clone(), "import.json".into()).unwrap();
        assert_eq!(preview.imported, vec!["imported"]);
        assert!(!preview.auto_sync.attempted);
        assert_eq!(preview.auto_sync.skipped_reason.as_deref(), Some("preview"));
        assert!(!temp.root.join("generated").exists());

        let confirmed = import_confirm_content(content, "import.json".into()).unwrap();
        assert_eq!(confirmed.imported, vec!["imported"]);
        assert!(confirmed.auto_sync.attempted);
        let run = confirmed.auto_sync.run.expect("confirm syncs once");
        assert_eq!(run.results.len(), 1);
        assert_eq!(run.results[0].shell, "bash");
        assert!(!run.failed);
        let generated = std::fs::read_to_string(temp.root.join("generated/bash.sh")).unwrap();
        assert!(generated.contains("imported"), "{generated}");
    }

    #[test]
    fn per_shell_toggle_preserves_external_enables_and_suppresses_the_prompt() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("per-shell-toggle");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        let bash_executable = fake_shell(&temp.root, "bash");
        config
            .shells
            .executables
            .insert("bash".into(), bash_executable.clone());
        config
            .shells
            .executables
            .insert("zsh".into(), fake_shell(&temp.root, "zsh"));
        // Another entry point enabled zsh before the GUI action.
        config.shells.enabled = vec!["zsh".into()];
        save_shell_config(&paths, &config);

        let statuses = shell_set_shell_enabled("bash".into(), true).unwrap();
        assert_eq!(enabled_state(&paths), vec!["bash", "zsh"]);
        assert!(
            statuses
                .iter()
                .find(|status| status.shell == "bash")
                .unwrap()
                .enabled
        );

        let statuses = shell_set_shell_enabled("bash".into(), false).unwrap();
        assert_eq!(enabled_state(&paths), vec!["zsh"]);
        assert!(
            !statuses
                .iter()
                .find(|status| status.shell == "bash")
                .unwrap()
                .enabled
        );
        let saved = paths.load_config().unwrap();
        assert_eq!(
            saved.shells.seen.get("bash").map(String::as_str),
            Some(bash_executable.to_string_lossy().as_ref())
        );
        // Disabling must not immediately re-offer the same shell as "new".
        let state = shell_startup_state().unwrap();
        assert!(!state.newly_detected.contains(&"bash".to_string()));

        // Reinstalling at a different executable prompts once again.
        let replacement = temp.root.join("bash-reinstalled");
        std::fs::write(&replacement, b"#!/bin/sh\nexit 0\n").unwrap();
        mark_executable(&replacement);
        let mut changed = paths.load_config().unwrap();
        changed
            .shells
            .executables
            .insert("bash".into(), replacement);
        save_shell_config(&paths, &changed);
        let state = shell_startup_state().unwrap();
        assert!(state.newly_detected.contains(&"bash".to_string()));
    }

    #[test]
    fn dismissing_a_detected_shell_persists_and_hides_the_prompt() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("dismiss-detected");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("zsh".into(), fake_shell(&temp.root, "zsh"));
        save_shell_config(&paths, &config);

        let before = shell_startup_state().unwrap();
        assert_eq!(before.newly_detected, vec!["zsh"]);
        shell_dismiss_detected(vec!["zsh".into()]).unwrap();
        let after = shell_startup_state().unwrap();
        assert!(after.newly_detected.is_empty());
        // The snapshot lives in shared config, so a later process/scan sees it.
        let saved = paths.load_config().unwrap();
        assert!(saved.shells.seen.contains_key("zsh"));
        assert!(shell_startup_state().unwrap().newly_detected.is_empty());
    }

    #[test]
    fn setup_apply_clears_a_profile_override_with_the_clear_sentinel() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("clear-override");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        let executable = fake_shell(&temp.root, "bash");
        config
            .shells
            .executables
            .insert("bash".into(), executable.clone());
        save_shell_config(&paths, &config);

        // The default-profile hint is computed from the effective config, so
        // clearing the override previews the home RC immediately.
        let default_rc = aliasmgr_core::config::home_dir().unwrap().join(".bashrc");
        let preview = shell_setup_plan(
            "bash".into(),
            Some(executable.to_string_lossy().into_owned()),
            Some(aliasmgr_core::shell_setup::CLEAR_OVERRIDE.into()),
        )
        .unwrap();
        assert_eq!(
            preview.default_profile.as_deref(),
            Some(default_rc.to_string_lossy().as_ref())
        );
        assert_eq!(preview.preview_target, preview.default_profile);

        let outcome = shell_setup_apply(
            "bash".into(),
            Some(executable.to_string_lossy().into_owned()),
            Some(aliasmgr_core::shell_setup::CLEAR_OVERRIDE.into()),
        )
        .unwrap();
        assert!(outcome.loader_installed);
        let saved = paths.load_config().unwrap();
        assert_eq!(saved.shells.bash_rc_path, None);
        assert_eq!(saved.shells.executables.get("bash"), Some(&executable));
        // The loader was written to the isolated home's default RC, not the
        // previously configured override path.
        assert!(default_rc.exists(), "{}", default_rc.display());
        assert!(std::fs::read_to_string(&default_rc)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));

        // Previewing with the executable sentinel does not error or write.
        let plan = shell_setup_plan(
            "bash".into(),
            Some(aliasmgr_core::shell_setup::CLEAR_OVERRIDE.into()),
            None,
        )
        .unwrap();
        assert!(!plan.loader_block.as_deref().unwrap_or_default().is_empty());
    }

    #[test]
    fn override_scan_paths_uses_home_rc_and_keeps_the_legacy_config_root_fallback() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("override-home-rc");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let config = aliasmgr_core::config::AppConfig::default();

        let bash_paths = override_scan_paths(&config, &paths, &ShellKind::Bash);
        let home = aliasmgr_core::config::home_dir().expect("isolated home");
        assert_eq!(bash_paths[0], home.join(".bashrc"));
        assert!(bash_paths.contains(&temp.root.join(".bashrc")));
        let zsh_paths = override_scan_paths(&config, &paths, &ShellKind::Zsh);
        assert_eq!(zsh_paths[0], home.join(".zshrc"));
        assert!(zsh_paths.contains(&temp.root.join(".zshrc")));

        // A configured path stays first, matching install resolution.
        let mut configured = config.clone();
        configured.shells.bash_rc_path = Some(temp.root.join("custom-bashrc"));
        assert_eq!(
            override_scan_paths(&configured, &paths, &ShellKind::Bash)[0],
            temp.root.join("custom-bashrc")
        );

        // End to end: the default home RC is scanned even without configuration.
        std::fs::write(home.join(".bashrc"), "alias homealias='git status'\n").unwrap();
        std::fs::write(temp.root.join(".zshrc"), "alias legacyalias='git log'\n").unwrap();
        let database = Database::open(temp.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "homealias".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "legacyalias".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let overrides = scan_overrides().unwrap();
        assert!(
            overrides
                .iter()
                .any(|entry| entry["name"] == "homealias" && entry["shell"] == "bash"),
            "home RC must be scanned: {overrides:?}"
        );
        assert!(
            overrides
                .iter()
                .any(|entry| entry["name"] == "legacyalias" && entry["shell"] == "zsh"),
            "legacy config-root RC must remain a fallback: {overrides:?}"
        );
    }

    // ── R2.2 per-shell loader actions (plan preview + confirmed apply) ──

    #[test]
    fn shell_loader_plan_and_apply_install_repair_show_impact_and_preserve_data() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("loader-install");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config.backups.rc_keep = 3;
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        let profile = temp.root.join("bashrc");
        std::fs::write(&profile, "user content\n").unwrap();
        let executable = temp
            .root
            .join(if cfg!(windows) { "bash.exe" } else { "bash" });
        let target_before = std::fs::read(&executable).unwrap();
        let database = Database::open(temp.root.join("aliases.db")).unwrap();
        database
            .insert_alias(&AliasRecord {
                name: "gs".into(),
                executable: "git".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(database);
        let generated = paths.generated_path("bash");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, "sentinel generated\n").unwrap();
        let config_before = std::fs::read(paths.config_file()).unwrap();

        // Plan is read-only and exposes the full impact.
        let plan = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(plan.shell, "bash");
        assert_eq!(plan.action, "install_repair");
        assert_eq!(
            plan.target.as_deref(),
            Some(profile.to_string_lossy().as_ref())
        );
        assert_eq!(plan.current, "missing");
        assert_eq!(plan.block_change, "write");
        assert_eq!(plan.enabled_change, Some(true));
        assert!(!plan.enabled);
        assert!(plan.detected);
        assert!(!plan.wsl);
        assert!(plan.shared_with.is_empty());
        assert!(plan.blocked.is_none());
        assert!(plan
            .block
            .as_deref()
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(plan.current_block.is_none());
        let backup_dir = temp.root.join("backups").join("rc");
        assert_eq!(
            plan.backup_dir.as_deref(),
            Some(backup_dir.to_string_lossy().as_ref())
        );
        assert_eq!(plan.backup_keep, 3);
        assert!(plan.backup_will_create);
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "user content\n");
        assert_eq!(std::fs::read(paths.config_file()).unwrap(), config_before);
        assert_eq!(
            std::fs::read_dir(&backup_dir)
                .map(|entries| entries.count())
                .unwrap_or(0),
            0
        );

        // Confirmed apply installs the block, enables, backs up, and leaves
        // the database, generated file and user target untouched.
        let outcome = shell_loader_apply("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(outcome.shell, "bash");
        assert_eq!(outcome.action, "install_repair");
        assert_eq!(outcome.target, profile.to_string_lossy());
        assert!(outcome.loader_changed);
        assert!(outcome.loader_installed);
        assert!(outcome.enabled);
        assert!(outcome.enabled_changed);
        assert!(outcome.backup_created);
        assert_eq!(
            outcome.backup_dir.as_deref(),
            Some(backup_dir.to_string_lossy().as_ref())
        );
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(content.starts_with("user content\n"));
        assert!(content.contains(aliasmgr_core::shells::common::START_MARKER));
        assert_eq!(enabled_state(&paths), vec!["bash"]);
        assert_eq!(std::fs::read_dir(&backup_dir).unwrap().count(), 1);
        let database = Database::open_read_only(temp.root.join("aliases.db")).unwrap();
        assert_eq!(database.list_aliases().unwrap().len(), 1);
        assert_eq!(
            std::fs::read_to_string(&generated).unwrap(),
            "sentinel generated\n"
        );
        assert_eq!(std::fs::read(&executable).unwrap(), target_before);

        // Valid block and enabled intent: repair is a no-op and idempotent.
        let plan = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(plan.current, "valid");
        assert_eq!(plan.block_change, "none");
        assert_eq!(plan.enabled_change, None);
        assert!(!plan.backup_will_create);
        assert!(plan.current_block.is_some());
        let second = shell_loader_apply("bash".into(), "install_repair".into()).unwrap();
        assert!(!second.loader_changed);
        assert!(second.loader_installed);
        assert!(second.enabled);
        assert!(!second.enabled_changed);
        assert!(!second.backup_created);
        assert!(second.backup_dir.is_none());
        assert_eq!(std::fs::read_dir(&backup_dir).unwrap().count(), 1);
    }

    #[test]
    fn shell_loader_plan_classifies_stale_other_root_shared_unsafe_unreadable_and_config() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("loader-states");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        save_shell_config(&paths, &config);
        let profile = temp.root.join("bashrc");

        // Missing block: plan previews the expected block without writing.
        let missing = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(missing.current, "missing");
        assert!(missing.current_block.is_none());
        assert!(!profile.exists());

        // Relocated block -> stale / replace.
        let expected = missing.block.clone().unwrap();
        std::fs::write(&profile, format!("before\n{expected}after\n")).unwrap();
        let stale = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(stale.current, "stale");
        assert_eq!(stale.block_change, "replace");
        assert!(stale.current_block.is_some());
        assert!(stale.backup_will_create);
        assert!(stale.blocked.is_none());

        // Block written by another config root -> other_config_root / replace.
        let other_root = temp.root.join("other-root");
        std::fs::create_dir_all(&other_root).unwrap();
        let other_paths = AppPaths {
            root: other_root.clone(),
        };
        let mut other_config = aliasmgr_core::config::AppConfig::default();
        other_config.shells.bash_rc_path = Some(profile.clone());
        other_config.save(&other_paths).unwrap();
        aliasmgr_core::integration::install_loader(&other_paths, "bash").unwrap();
        let other = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(other.current, "other_config_root");
        assert_eq!(other.block_change, "replace");
        assert!(other
            .current_block
            .as_deref()
            .is_some_and(|block| block.contains(
                &other_paths
                    .generated_path("bash")
                    .to_string_lossy()
                    .into_owned()
            )));

        // Shared profile: caveat list, still applicable.
        let mut shared_config = shell_config(&temp.root);
        shared_config.shells.zsh_rc_path = Some(profile.clone());
        save_shell_config(&paths, &shared_config);
        let shared = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(shared.shared_with, vec!["zsh".to_string()]);
        assert!(shared.blocked.is_none());
        let shared_zsh = shell_loader_plan("zsh".into(), "install_repair".into()).unwrap();
        assert_eq!(shared_zsh.shared_with, vec!["bash".to_string()]);

        // Unsafe markers block both actions with no change prediction.
        std::fs::write(
            &profile,
            format!("user\n{}\n", aliasmgr_core::shells::common::START_MARKER),
        )
        .unwrap();
        for action in ["install_repair", "uninstall"] {
            let plan = shell_loader_plan("bash".into(), action.into()).unwrap();
            assert_eq!(plan.current, "unsafe", "{action}");
            assert_eq!(plan.block_change, "none");
            assert_eq!(plan.enabled_change, None);
            assert_eq!(
                plan.blocked.as_ref().map(|blocker| blocker.code.as_str()),
                Some("loader_unsafe")
            );
        }

        // Invalid UTF-8 profile -> unreadable.
        std::fs::write(&profile, [0xFFu8, 0xFE, 0x00]).unwrap();
        let unreadable = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(unreadable.current, "unreadable");
        assert_eq!(
            unreadable
                .blocked
                .as_ref()
                .map(|blocker| blocker.code.as_str()),
            Some("loader_unreadable")
        );

        // Invalid profile override -> error / loader_config.
        let mut bad_config = shell_config(&temp.root);
        bad_config.shells.bash_rc_path = Some(PathBuf::from("relative/.bashrc"));
        save_shell_config(&paths, &bad_config);
        let bad = shell_loader_plan("bash".into(), "install_repair".into()).unwrap();
        assert_eq!(bad.current, "error");
        assert_eq!(
            bad.blocked.as_ref().map(|blocker| blocker.code.as_str()),
            Some("loader_config")
        );
        assert!(bad.target.is_none());
        assert_eq!(bad.block_change, "none");
        assert!(!bad.backup_will_create);
    }

    #[test]
    fn shell_loader_apply_uninstall_removes_block_disables_and_failure_keeps_intent() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("loader-uninstall");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        let mut config = shell_config(&temp.root);
        config
            .shells
            .executables
            .insert("bash".into(), fake_shell(&temp.root, "bash"));
        config.shells.enabled = vec!["bash".into(), "zsh".into()];
        save_shell_config(&paths, &config);
        let profile = temp.root.join("bashrc");
        std::fs::write(&profile, "keep me\n").unwrap();
        shell_loader_apply("bash".into(), "install_repair".into()).unwrap();
        let installed = std::fs::read_to_string(&profile).unwrap();
        let backup_dir = temp.root.join("backups").join("rc");
        let backups_before = std::fs::read_dir(&backup_dir).unwrap().count();

        let plan = shell_loader_plan("bash".into(), "uninstall".into()).unwrap();
        assert_eq!(plan.action, "uninstall");
        assert_eq!(plan.current, "valid");
        assert_eq!(plan.block_change, "remove");
        assert_eq!(plan.enabled_change, Some(false));
        assert!(plan.block.is_none());
        assert!(plan.current_block.is_some());
        assert!(plan.backup_will_create);
        assert!(plan.blocked.is_none());
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), installed);

        let outcome = shell_loader_apply("bash".into(), "uninstall".into()).unwrap();
        assert!(outcome.loader_changed);
        assert!(!outcome.loader_installed);
        assert!(!outcome.enabled);
        assert!(outcome.enabled_changed);
        assert!(outcome.backup_created);
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "keep me\n");
        assert_eq!(enabled_state(&paths), vec!["zsh"]);
        assert_eq!(
            std::fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );

        // Idempotent second uninstall: no write, no backup, no intent change.
        let second = shell_loader_apply("bash".into(), "uninstall".into()).unwrap();
        assert!(!second.loader_changed);
        assert!(!second.enabled);
        assert!(!second.enabled_changed);
        assert!(!second.backup_created);
        assert_eq!(
            std::fs::read_dir(&backup_dir).unwrap().count(),
            backups_before + 1
        );

        // Unsafe markers: plan blocked; apply reports loader_unsafe and keeps
        // the shell's enabled intent unchanged.
        let malformed = format!("user\n{}\n", aliasmgr_core::shells::common::START_MARKER);
        std::fs::write(&profile, &malformed).unwrap();
        let mut config = paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&paths).unwrap();
        let plan = shell_loader_plan("bash".into(), "uninstall".into()).unwrap();
        assert_eq!(plan.current, "unsafe");
        assert!(plan.blocked.is_some());
        assert_eq!(
            shell_loader_apply("bash".into(), "uninstall".into()).unwrap_err(),
            "loader_unsafe"
        );
        assert_eq!(enabled_state(&paths), vec!["bash"]);
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), malformed);
    }

    #[test]
    fn shell_loader_actions_refuse_wsl_and_bad_arguments() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("loader-wsl");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        save_shell_config(&paths, &shell_config(&temp.root));

        assert!(shell_loader_plan("bash".into(), "delete".into())
            .unwrap_err()
            .contains("unsupported loader action"));
        assert!(shell_loader_plan("bash".into(), "install".into())
            .unwrap_err()
            .contains("unsupported loader action"));
        assert!(shell_loader_apply("bash".into(), "remove".into())
            .unwrap_err()
            .contains("unsupported loader action"));
        assert_eq!(
            shell_loader_plan("fish".into(), "install_repair".into()).unwrap_err(),
            "loader_config",
            "unsupported but parseable shells are rejected by core"
        );
        assert_eq!(
            shell_loader_apply("fish".into(), "uninstall".into()).unwrap_err(),
            "loader_config"
        );
        assert!(shell_loader_apply("nope".into(), "uninstall".into())
            .unwrap_err()
            .contains("unknown shell"));

        #[cfg(windows)]
        {
            let system_root = temp.root.join("FakeSystemRoot");
            let launcher = fake_wsl_launcher(&system_root);
            let _env = EnvGuard::set("SystemRoot", &system_root);
            let mut config = shell_config(&temp.root);
            config.shells.executables.insert("bash".into(), launcher);
            save_shell_config(&paths, &config);
            for action in ["install_repair", "uninstall"] {
                let plan = shell_loader_plan("bash".into(), action.into()).unwrap();
                assert!(plan.wsl, "{action}");
                assert_eq!(
                    plan.blocked.as_ref().map(|blocker| blocker.code.as_str()),
                    Some("wsl_manual"),
                    "{action}"
                );
                assert_eq!(plan.block_change, "none");
                assert_eq!(plan.enabled_change, None);
                assert_eq!(
                    shell_loader_apply("bash".into(), action.into()).unwrap_err(),
                    "loader_not_ready"
                );
            }
            assert!(!temp.root.join("bashrc").exists());
            assert!(enabled_state(&paths).is_empty());
        }
    }

    fn picked_import_temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-picked-import-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn picked_import_file_reads_utf8_json_and_toml_with_extension_checks() {
        let root = picked_import_temp_root("read");
        let json = root.join("aliases.json");
        let json_content = "{\"format_version\":1,\"aliases\":[{\"name\":\"你好\"}]}";
        std::fs::write(&json, json_content).unwrap();
        let picked = read_picked_import_file(&json).unwrap();
        assert_eq!(picked.name, "aliases.json");
        assert_eq!(picked.content, json_content);

        let toml = root.join("EXPORT.TOML");
        std::fs::write(&toml, "format_version = 1\n").unwrap();
        let picked = read_picked_import_file(&toml).unwrap();
        assert_eq!(picked.name, "EXPORT.TOML");
        assert_eq!(picked.content, "format_version = 1\n");

        let empty = root.join("empty.json");
        std::fs::write(&empty, "").unwrap();
        let picked = read_picked_import_file(&empty).unwrap();
        assert_eq!(picked.content, "");
        assert_eq!(
            MAX_IMPORT_FILE_BYTES,
            16 * 1024 * 1024,
            "the documented import size limit stays 16 MiB"
        );

        let text = root.join("notes.txt");
        std::fs::write(&text, "not an import").unwrap();
        assert_eq!(
            read_picked_import_file(&text).unwrap_err(),
            "import_invalid_file:notes.txt"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn picked_import_file_enforces_size_utf8_and_regular_file_bounds() {
        let root = picked_import_temp_root("bounds");
        let boundary = root.join("boundary.json");
        std::fs::write(&boundary, b"abcd").unwrap();
        assert_eq!(
            read_picked_import_file_with_limit(&boundary, 4)
                .unwrap()
                .content,
            "abcd"
        );
        let too_large = root.join("big.json");
        std::fs::write(&too_large, b"abcde").unwrap();
        assert_eq!(
            read_picked_import_file_with_limit(&too_large, 4).unwrap_err(),
            "import_too_large:big.json"
        );

        let bad_utf8 = root.join("bad.json");
        std::fs::write(&bad_utf8, [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();
        let error = read_picked_import_file(&bad_utf8).unwrap_err();
        assert!(error.starts_with("import_unreadable:bad.json"), "{error}");
        assert!(error.contains("UTF-8"), "{error}");

        let missing = root.join("missing.json");
        let error = read_picked_import_file(&missing).unwrap_err();
        assert!(
            error.starts_with("import_unreadable:missing.json"),
            "{error}"
        );
        assert!(!error.is_empty());

        let directory = root.join("dir.json");
        std::fs::create_dir_all(&directory).unwrap();
        let error = read_picked_import_file(&directory).unwrap_err();
        assert!(error.starts_with("import_unreadable:dir.json"), "{error}");
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn sync_aliases_reports_a_missing_target_with_its_path() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("sync-target-missing");
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        let missing = if cfg!(windows) {
            r"C:\definitely-missing\app.exe"
        } else {
            "/definitely-missing/app"
        };
        database
            .insert_alias(&AliasRecord {
                name: "gone".into(),
                executable: missing.into(),
                shells: vec![ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        drop(database);

        let run = sync_aliases().unwrap();
        assert!(run.failed);
        let zsh = run
            .results
            .iter()
            .find(|result| result.shell == "zsh")
            .unwrap();
        assert_eq!(zsh.status, "failed");
        assert_eq!(zsh.error_code.as_deref(), Some("sync_target_missing"));
        assert!(zsh
            .error
            .as_deref()
            .unwrap_or("")
            .contains("target is missing"));
        assert!(zsh.error.as_deref().unwrap_or("").contains(missing));
    }

    #[test]
    fn alias_working_directory_policy_matches_allow_relative_paths() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("cwd-policy");
        configure_powershell_profiles(&config.root);

        let mut dto = preview_dto();
        dto.working_directory = Some("relative/dir".into());
        let error = preview_alias(dto.clone()).unwrap_err();
        assert!(
            error.contains("working directory must be an absolute path"),
            "{error}"
        );
        assert!(error.contains("allow_relative_paths"), "{error}");

        let mut spaced_relative = dto.clone();
        spaced_relative.working_directory = Some("  relative/dir  ".into());
        assert!(
            preview_alias(spaced_relative).is_err(),
            "surrounding whitespace must not mask a relative path"
        );

        let mut absolute = dto.clone();
        let absolute_path = config.root.join("work").to_string_lossy().into_owned();
        absolute.working_directory = Some(format!("  {absolute_path}  "));
        assert!(
            preview_alias(absolute).is_ok(),
            "absolute paths with surrounding whitespace are normalized"
        );
        let mut tilde = dto.clone();
        tilde.working_directory = Some("  ~/project  ".into());
        assert!(
            preview_alias(tilde).is_ok(),
            "a leading ~ expands to the home directory under the isolated environment"
        );
        let mut user_tilde = dto.clone();
        user_tilde.working_directory = Some("~other/project".into());
        assert!(
            preview_alias(user_tilde).is_err(),
            "~user is never expanded and must be rejected even when relative paths are enabled"
        );

        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut saved = paths.load_config().unwrap();
        saved.runtime.allow_relative_paths = true;
        saved.save(&paths).unwrap();
        assert!(
            preview_alias(dto).is_ok(),
            "allow_relative_paths=true must permit a relative working directory in the GUI"
        );
    }

    #[test]
    fn gui_import_relative_working_directory_follows_allow_relative_paths() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("import-cwd-policy");
        configure_powershell_profiles(&config.root);
        let absolute = if cfg!(windows) {
            r"C:\import-work"
        } else {
            "/tmp/import-work"
        };
        let file = config.root.join("import.json");
        transfer::export_json(
            &file,
            &[
                AliasRecord {
                    name: "imp-rel".into(),
                    executable: "git".into(),
                    shells: vec![ShellKind::Bash],
                    working_directory: Some("relative/imported".into()),
                    ..Default::default()
                },
                AliasRecord {
                    name: "imp-abs".into(),
                    executable: "git".into(),
                    shells: vec![ShellKind::Bash],
                    working_directory: Some(format!("  {absolute}  ")),
                    ..Default::default()
                },
                AliasRecord {
                    name: "imp-tilde".into(),
                    executable: "git".into(),
                    shells: vec![ShellKind::Bash],
                    working_directory: Some("  ~/project  ".into()),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        let content = std::fs::read_to_string(&file).unwrap();

        // Default policy: relative working directory skipped with a warning;
        // absolute whitespace is trimmed and ~ is expanded before storage.
        let preview = import_preview_content(content.clone(), "import.json".into()).unwrap();
        assert_eq!(
            preview.imported,
            vec!["imp-abs".to_string(), "imp-tilde".to_string()]
        );
        assert_eq!(preview.skipped, vec!["imp-rel".to_string()]);
        assert!(
            preview.warnings.iter().any(|warning| warning
                == "relative working directory requires allow_relative_paths: imp-rel"),
            "{:?}",
            preview.warnings
        );

        let confirmed = import_confirm_content(content.clone(), "import.json".into()).unwrap();
        assert_eq!(
            confirmed.imported,
            vec!["imp-abs".to_string(), "imp-tilde".to_string()]
        );
        assert_eq!(confirmed.skipped, vec!["imp-rel".to_string()]);
        let database = Database::open_read_only(config.root.join("aliases.db")).unwrap();
        let aliases = database.list_aliases().unwrap();
        let imported = |name: &str| {
            aliases
                .iter()
                .find(|alias| alias.name == name)
                .unwrap_or_else(|| panic!("missing imported alias {name}"))
                .clone()
        };
        assert_eq!(
            imported("imp-abs").working_directory.as_deref(),
            Some(absolute)
        );
        let expected_tilde = config.home.join("project").to_string_lossy().into_owned();
        assert_eq!(
            imported("imp-tilde").working_directory.as_deref(),
            Some(expected_tilde.as_str())
        );
        assert!(!aliases.iter().any(|alias| alias.name == "imp-rel"));
        drop(database);

        // Opting in imports the relative working directory (trimmed).
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut saved = paths.load_config().unwrap();
        saved.runtime.allow_relative_paths = true;
        saved.save(&paths).unwrap();
        let confirmed = import_confirm_content(content, "import.json".into()).unwrap();
        assert!(
            confirmed.imported.contains(&"imp-rel".to_string()),
            "{confirmed:?}"
        );
        let database = Database::open_read_only(config.root.join("aliases.db")).unwrap();
        let stored = database.get_alias_by_name("imp-rel").unwrap().unwrap();
        assert_eq!(
            stored.working_directory.as_deref(),
            Some("relative/imported")
        );
    }

    #[test]
    fn shell_setup_overrides_report_specific_missing_path_errors() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = TempConfig::new("shell-override-errors");
        let paths = AppPaths {
            root: temp.root.clone(),
        };
        save_shell_config(&paths, &shell_config(&temp.root));

        let missing_executable = temp.root.join("no-such-bash");
        let error = shell_setup_plan(
            "bash".into(),
            Some(missing_executable.to_string_lossy().into_owned()),
            None,
        )
        .unwrap_err();
        assert!(error.starts_with("setup_executable_missing:"), "{error}");
        assert!(error.contains("no-such-bash"), "{error}");
        let apply_error = shell_setup_apply(
            "bash".into(),
            Some(missing_executable.to_string_lossy().into_owned()),
            None,
        )
        .unwrap_err();
        assert!(
            apply_error.starts_with("setup_executable_missing:"),
            "{apply_error}"
        );

        let missing_profile = temp.root.join("missing-dir").join("bashrc");
        let error = shell_setup_plan(
            "bash".into(),
            None,
            Some(missing_profile.to_string_lossy().into_owned()),
        )
        .unwrap_err();
        assert!(error.starts_with("setup_profile_missing:"), "{error}");
        let apply_error = shell_setup_apply(
            "bash".into(),
            None,
            Some(missing_profile.to_string_lossy().into_owned()),
        )
        .unwrap_err();
        assert!(
            apply_error.starts_with("setup_profile_missing:"),
            "{apply_error}"
        );

        let relative =
            shell_setup_plan("bash".into(), None, Some("relative/.bashrc".into())).unwrap_err();
        assert!(relative.starts_with("setup_config:"), "{relative}");
        assert!(relative.contains("must be absolute"), "{relative}");

        // Existing executable and a profile with an existing parent directory
        // are still accepted (a new profile file may be created).
        let executable = fake_shell(&temp.root, "bash-real");
        let new_profile = temp.root.join("new-bashrc");
        let plan = shell_setup_plan(
            "bash".into(),
            Some(executable.to_string_lossy().into_owned()),
            Some(new_profile.to_string_lossy().into_owned()),
        )
        .unwrap();
        assert_eq!(
            plan.preview_target.as_deref(),
            Some(new_profile.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn set_alias_enabled_toggles_legacy_relative_working_directory() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("toggle-legacy-cwd");
        configure_powershell_profiles(&config.root);
        let database = Database::open(config.root.join("aliases.db")).unwrap();
        let legacy = AliasRecord {
            name: "legacy-rel".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            working_directory: Some("relative/dir".into()),
            revision: 1,
            ..Default::default()
        };
        database.insert_alias(&legacy).unwrap();
        let id = legacy.id.to_string();
        drop(database);

        // Enable/disable only flips the flag, matching CLI enable/disable and
        // the TUI toggle: the legacy relative working directory is not
        // revalidated and the record stays manageable.
        let disabled = set_alias_enabled(id.clone(), false).unwrap();
        assert!(disabled.saved);
        let disabled_alias = disabled.alias.expect("alias returned");
        assert!(!disabled_alias.enabled);
        assert_eq!(
            disabled_alias.working_directory.as_deref(),
            Some("relative/dir")
        );
        assert!(
            disabled_alias.revision > legacy.revision,
            "toggle bumps the revision like other writes"
        );

        let enabled = set_alias_enabled(id.clone(), true).unwrap();
        let enabled_alias = enabled.alias.expect("alias returned");
        assert!(enabled_alias.enabled);
        assert_eq!(
            enabled_alias.working_directory.as_deref(),
            Some("relative/dir")
        );

        // A full edit/save still enforces the working-directory policy.
        let error = update_alias(enabled_alias.clone()).unwrap_err();
        assert!(
            error.contains("working directory must be an absolute path"),
            "{error}"
        );

        let missing = set_alias_enabled(uuid::Uuid::new_v4().to_string(), true).unwrap_err();
        assert!(missing.starts_with("alias not found:"), "{missing}");
    }

    #[test]
    fn launcher_status_polling_matches_platform_expectations() {
        #[cfg(windows)]
        {
            // explorer.exe opens the folder and commonly exits with status 1;
            // Windows must treat spawn success as success.
            let mut child = std::process::Command::new("cmd")
                .args(["/C", "exit", "1"])
                .spawn()
                .unwrap();
            assert!(
                check_launcher_status(&mut child).is_ok(),
                "Windows launcher exit codes are not failures"
            );
            let _ = child.wait();
        }
        #[cfg(unix)]
        {
            let mut failing = std::process::Command::new("sh")
                .args(["-c", "exit 3"])
                .spawn()
                .unwrap();
            let status = check_launcher_status(&mut failing).unwrap_err();
            assert!(!status.success());
            let _ = failing.wait();

            let mut ok = std::process::Command::new("sh")
                .args(["-c", "exit 0"])
                .spawn()
                .unwrap();
            assert!(check_launcher_status(&mut ok).is_ok());
            let _ = ok.wait();
        }
    }

    #[test]
    fn open_config_dir_reports_a_readable_error_with_the_path() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-gui-open-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let error = open_config_dir_at(&root).unwrap_err();
        assert!(error.starts_with("open_config_dir_failed: "), "{error}");
        assert!(
            error.contains(&root.to_string_lossy().into_owned()),
            "the error must carry the path the user can open manually: {error}"
        );
        assert!(error.contains("does not exist"), "{error}");
    }

    #[test]
    fn export_records_to_path_writes_json_or_toml_without_sensitive_values() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-gui-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut alias = AliasRecord {
            name: "deploy".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias
            .environment
            .insert("API_TOKEN".into(), "super-secret".into());
        alias.environment.insert("MODE".into(), "fast".into());
        let aliases = vec![alias];

        let json_path = root.join("aliases-export.json");
        export_records_to_path(&json_path, &aliases).unwrap();
        let json_text = std::fs::read_to_string(&json_path).unwrap();
        assert!(json_text.contains("\"deploy\""));
        assert!(json_text.contains("MODE"));
        assert!(
            !json_text.contains("super-secret"),
            "secrets must be omitted"
        );
        assert!(!json_text.contains("API_TOKEN"));
        let parsed: serde_json::Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(
            parsed["format_version"],
            aliasmgr_core::transfer::FORMAT_VERSION
        );
        assert_eq!(
            parsed["aliases"].as_array().map(|items| items.len()),
            Some(1)
        );

        let toml_path = root.join("aliases-export.toml");
        export_records_to_path(&toml_path, &aliases).unwrap();
        let toml_text = std::fs::read_to_string(&toml_path).unwrap();
        assert!(toml_text.contains("deploy"));
        assert!(!toml_text.contains("super-secret"));
        assert!(!toml_text.contains("API_TOKEN"));

        // A path without an extension defaults to JSON.
        let bare = root.join("aliases-export");
        export_records_to_path(&bare, &aliases).unwrap();
        assert!(bare.with_extension("json").exists());

        // An empty database exports an empty but valid file.
        let empty = root.join("empty.json");
        export_records_to_path(&empty, &[]).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&empty).unwrap()).unwrap();
        assert_eq!(
            parsed["aliases"].as_array().map(|items| items.len()),
            Some(0)
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doctor_reports_a_finding_for_an_enabled_shell_without_a_loader() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = TempConfig::new("doctor-enabled-shell");
        let paths = AppPaths {
            root: config.root.clone(),
        };
        let mut shell_config = aliasmgr_core::config::AppConfig::default();
        shell_config.shells.enabled = vec!["bash".into()];
        shell_config.shells.bash_rc_path = Some(config.root.join("bashrc"));
        shell_config.save(&paths).unwrap();

        let findings = doctor_status().unwrap();
        assert!(
            findings
                .iter()
                .any(|finding| finding.code == "loader_missing" && finding.shell.as_deref() == Some("bash")),
            "an enabled shell with a missing loader must never yield an empty Doctor while the banner warns: {findings:?}"
        );
    }
}
