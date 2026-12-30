//! Alias draft and the editing state machine.
//!
//! The draft is a UI-side projection only. Validation, checksums, tombstones
//! and persistence all stay in `aliasmgr-core`; [`AliasDraft::to_record`] builds
//! an `AliasRecord` and calls the same `validate_alias` the CLI and GUI use.

use crate::{
    i18n::{Key, Language},
    input::{is_actionable, is_ctrl, TextInput},
    tr,
};
use aliasmgr_core::{
    error::AliasError,
    executor::render_argv,
    model::{
        normalize_restriction, record_checksum, AliasRecord, PathMode, PathRestriction,
        RestrictionMode, ShellKind, TargetType,
    },
    validation::validate_alias,
};
use crossterm::event::{KeyCode, KeyEvent};
use std::collections::BTreeMap;

/// The four Shells the interactive front end manages. Records imported with
/// `fish`/`posix_sh` keep those shells as extra rows in the editor.
pub fn shell_choices() -> Vec<ShellKind> {
    vec![
        ShellKind::Bash,
        ShellKind::Zsh,
        ShellKind::PowerShell5,
        ShellKind::PowerShell7,
    ]
}

pub fn target_type_choices() -> Vec<TargetType> {
    vec![
        TargetType::NativeExecutable,
        TargetType::PythonScript,
        TargetType::PowerShellScript,
        TargetType::Batch,
        TargetType::ShellScript,
        TargetType::JavaJar,
        TargetType::Cmdlet,
        TargetType::ChangeDirectory,
    ]
}

#[allow(dead_code)]
pub fn target_type_label(target: &TargetType) -> &'static str {
    target_type_label_in(Language::En, target)
}

/// The runtime semantics that matter when choosing a target type. Only `batch`
/// adds validation and `change_directory` changes the command; the remaining
/// types are classification metadata and still run `executable` directly.
#[allow(dead_code)]
pub fn target_type_semantics(target: &TargetType) -> &'static str {
    target_type_semantics_in(Language::En, target)
}

/// Localized target-type label. English keeps the stable identifiers used by
/// existing documents/tests; Chinese shows the human-readable name.
pub fn target_type_label_in(language: Language, target: &TargetType) -> &'static str {
    let key = match target {
        TargetType::NativeExecutable => Key::TargetTypeNativeExecutable,
        TargetType::PythonScript => Key::TargetTypePythonScript,
        TargetType::PowerShellScript => Key::TargetTypePowerShellScript,
        TargetType::Batch => Key::TargetTypeBatch,
        TargetType::ShellScript => Key::TargetTypeShellScript,
        TargetType::JavaJar => Key::TargetTypeJavaJar,
        TargetType::Cmdlet => Key::TargetTypeCmdlet,
        TargetType::ChangeDirectory => Key::TargetTypeChangeDirectory,
        TargetType::RawShellCommand => Key::TargetTypeRawShellCommand,
    };
    key.text(language)
}

pub fn target_type_semantics_in(language: Language, target: &TargetType) -> &'static str {
    let key = match target {
        TargetType::NativeExecutable => Key::SemanticsNativeExecutable,
        TargetType::PythonScript => Key::SemanticsPythonScript,
        TargetType::PowerShellScript => Key::SemanticsPowerShellScript,
        TargetType::Batch => Key::SemanticsBatch,
        TargetType::ShellScript => Key::SemanticsShellScript,
        TargetType::JavaJar => Key::SemanticsJavaJar,
        TargetType::Cmdlet => Key::SemanticsCmdlet,
        TargetType::ChangeDirectory => Key::SemanticsChangeDirectory,
        TargetType::RawShellCommand => Key::SemanticsRawShellCommand,
    };
    key.text(language)
}

pub fn shell_label(shell: &ShellKind) -> &'static str {
    shell.as_str()
}

/// Readiness of one shell as shown next to the editor's shell checkboxes. It
/// is a display projection of shared `shell_setup` state, never a save rule:
/// the strict preflight runs the same `shell_readiness_problems` check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellChoiceState {
    Enabled,
    Disabled,
    NotInstalled,
    LoaderInvalid,
    Wsl,
}

impl ShellChoiceState {
    pub fn label(self) -> &'static str {
        self.label_in(Language::En)
    }

    pub fn label_in(self, language: Language) -> &'static str {
        let key = match self {
            ShellChoiceState::Enabled => Key::ShellChoiceEnabled,
            ShellChoiceState::Disabled => Key::ShellChoiceDisabled,
            ShellChoiceState::NotInstalled => Key::ShellChoiceNotInstalled,
            ShellChoiceState::LoaderInvalid => Key::ShellChoiceLoaderInvalid,
            ShellChoiceState::Wsl => Key::ShellChoiceWsl,
        };
        key.text(language)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    TargetType,
    Executable,
    FixedArgs,
    PassArgs,
    Shells,
    Description,
    Tags,
    WorkingDirectory,
    Environment,
    PathMode,
    RestrictionMode,
    RestrictionPaths,
}

impl Field {
    pub const BASIC: [Field; 8] = [
        Field::Name,
        Field::TargetType,
        Field::Executable,
        Field::FixedArgs,
        Field::PassArgs,
        Field::Shells,
        Field::Description,
        Field::Tags,
    ];
    pub const ADVANCED: [Field; 5] = [
        Field::WorkingDirectory,
        Field::Environment,
        Field::PathMode,
        Field::RestrictionMode,
        Field::RestrictionPaths,
    ];

    pub fn label(self) -> &'static str {
        self.label_in(Language::En)
    }

    pub fn label_in(self, language: Language) -> &'static str {
        let key = match self {
            Field::Name => Key::FieldName,
            Field::TargetType => Key::FieldTargetType,
            Field::Executable => Key::FieldExecutable,
            Field::FixedArgs => Key::FieldFixedArgs,
            Field::PassArgs => Key::FieldPassArgs,
            Field::Shells => Key::FieldShells,
            Field::Description => Key::FieldDescription,
            Field::Tags => Key::FieldTags,
            Field::WorkingDirectory => Key::FieldWorkingDir,
            Field::Environment => Key::FieldEnvironment,
            Field::PathMode => Key::FieldPathMode,
            Field::RestrictionMode => Key::FieldRestriction,
            Field::RestrictionPaths => Key::FieldRestrictionPaths,
        };
        key.text(language)
    }

    pub fn is_advanced(self) -> bool {
        Self::ADVANCED.contains(&self)
    }

    pub fn is_text(self) -> bool {
        matches!(
            self,
            Field::Name | Field::Executable | Field::Description | Field::WorkingDirectory
        )
    }
}

pub fn visible_fields(advanced: bool) -> Vec<Field> {
    let mut fields = Field::BASIC.to_vec();
    if advanced {
        fields.extend(Field::ADVANCED);
    }
    fields
}

/// A validation failure with the editor field it most likely belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftError {
    pub field: Option<Field>,
    pub message: String,
}

impl DraftError {
    pub fn new(field: Option<Field>, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

fn field_for_error(error: &AliasError) -> Option<Field> {
    match error {
        AliasError::InvalidAliasName
        | AliasError::NameReserved
        | AliasError::ExactNameConflict(_)
        | AliasError::CaseFoldConflict(_)
        | AliasError::AliasConflict(_) => Some(Field::Name),
        AliasError::InvalidArgTemplate => Some(Field::FixedArgs),
        AliasError::AdvancedModeUnsupported => Some(Field::TargetType),
        AliasError::InvalidAliasRecord(message) => {
            if message.contains("executable") {
                Some(Field::Executable)
            } else if message.contains("shell") {
                Some(Field::Shells)
            } else if message.contains("restriction") {
                Some(Field::RestrictionPaths)
            } else if message.contains("working directory") {
                Some(Field::WorkingDirectory)
            } else {
                None
            }
        }
        _ => None,
    }
}

impl From<AliasError> for DraftError {
    fn from(error: AliasError) -> Self {
        Self {
            field: field_for_error(&error),
            message: error.to_string(),
        }
    }
}

/// Everything the editor can change. Derived equality drives the dirty check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasDraft {
    pub name: String,
    pub description: String,
    pub target_type: TargetType,
    pub executable: String,
    pub fixed_args: Vec<String>,
    pub pass_args: bool,
    pub working_directory: String,
    pub environment: Vec<(String, String)>,
    pub shells: Vec<ShellKind>,
    pub tags: Vec<String>,
    pub path_mode: PathMode,
    pub restriction_mode: Option<RestrictionMode>,
    pub restriction_paths: Vec<String>,
    pub enabled: bool,
}

impl Default for AliasDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            target_type: TargetType::NativeExecutable,
            executable: String::new(),
            fixed_args: Vec::new(),
            pass_args: true,
            working_directory: String::new(),
            environment: Vec::new(),
            shells: vec![ShellKind::Bash],
            tags: Vec::new(),
            path_mode: PathMode::Absolute,
            restriction_mode: None,
            restriction_paths: Vec::new(),
            enabled: true,
        }
    }
}

impl AliasDraft {
    pub fn from_record(record: &AliasRecord) -> Self {
        Self {
            name: record.name.clone(),
            description: record.description.clone(),
            target_type: record.target_type.clone(),
            executable: record.executable.clone(),
            fixed_args: record.fixed_args.clone(),
            pass_args: record.pass_args,
            working_directory: record.working_directory.clone().unwrap_or_default(),
            environment: record
                .environment
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            shells: record.shells.clone(),
            tags: record.tags.clone(),
            path_mode: record.path_mode.clone(),
            restriction_mode: record.restriction.as_ref().map(|value| value.mode),
            restriction_paths: record
                .restriction
                .as_ref()
                .map(|value| value.paths.clone())
                .unwrap_or_default(),
            enabled: record.enabled,
        }
    }

    /// Builds a validated `AliasRecord`. `base` supplies the identity and
    /// immutable metadata (id, created_at, path origin, advanced mode).
    pub fn to_record(&self, base: &AliasRecord) -> Result<AliasRecord, DraftError> {
        self.to_record_in(Language::En, base)
    }

    pub fn to_record_in(
        &self,
        language: Language,
        base: &AliasRecord,
    ) -> Result<AliasRecord, DraftError> {
        self.to_record_with_policy(language, base, true)
    }

    /// Builds a validated record using the shared `runtime.allow_relative_paths`
    /// policy: a relative working directory is rejected unless the setting is on.
    pub fn to_record_with_policy(
        &self,
        language: Language,
        base: &AliasRecord,
        allow_relative_paths: bool,
    ) -> Result<AliasRecord, DraftError> {
        let mut record = self.build_record_in(language, base)?;
        validate_alias(&record).map_err(DraftError::from)?;
        aliasmgr_core::validation::normalize_alias_working_directory(
            &mut record,
            allow_relative_paths,
        )
        .map_err(DraftError::from)?;
        Ok(record)
    }

    /// Builds the record shape without whole-record validation, so the argv
    /// preview still shows argument boundaries while the user is typing a new
    /// alias name. Saving always goes through [`Self::to_record`].
    fn build_record_in(
        &self,
        language: Language,
        base: &AliasRecord,
    ) -> Result<AliasRecord, DraftError> {
        for (key, _value) in &self.environment {
            if key.is_empty() {
                return Err(DraftError::new(
                    Some(Field::Environment),
                    tr!(language, Key::DraftEnvEmpty),
                ));
            }
            if key.contains('=') {
                return Err(DraftError::new(
                    Some(Field::Environment),
                    tr!(language, Key::DraftEnvContainsEquals),
                ));
            }
        }
        let paths: Vec<String> = self
            .restriction_paths
            .iter()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .collect();
        let restriction = match (self.restriction_mode, paths.is_empty()) {
            (None, true) => None,
            (None, false) => {
                return Err(DraftError::new(
                    Some(Field::RestrictionMode),
                    tr!(language, Key::DraftChooseRestriction),
                ))
            }
            (Some(mode), _) => Some(PathRestriction { mode, paths }),
        };
        let mut environment = BTreeMap::new();
        for (key, value) in &self.environment {
            environment.insert(key.clone(), value.clone());
        }
        let tags = trimmed_unique(&self.tags);
        let shells = canonical_shells(&self.shells);
        let mut record = base.clone();
        record.name = self.name.clone();
        record.description = self.description.clone();
        record.target_type = self.target_type.clone();
        record.executable = self.executable.clone();
        record.fixed_args = self.fixed_args.clone();
        record.pass_args = self.pass_args;
        record.working_directory = if self.working_directory.trim().is_empty() {
            None
        } else {
            Some(self.working_directory.clone())
        };
        record.environment = environment;
        record.shells = shells;
        record.tags = tags;
        record.path_mode = self.path_mode.clone();
        record.restriction = restriction;
        record.enabled = self.enabled;
        normalize_restriction(&mut record.restriction);
        record.record_checksum = record_checksum(&record)
            .map_err(|error| DraftError::new(None, tr!(language, Key::DraftChecksum, error)))?;
        Ok(record)
    }

    /// The argv the alias would execute, using two placeholder user arguments
    /// so the `{{args}}` insertion point is visible. This is the same expansion
    /// the generated wrappers use; nothing is split or re-joined.
    pub fn argv_preview(&self, base: &AliasRecord) -> Result<Vec<String>, DraftError> {
        self.argv_preview_in(Language::En, base)
    }

    pub fn argv_preview_in(
        &self,
        language: Language,
        base: &AliasRecord,
    ) -> Result<Vec<String>, DraftError> {
        let record = self.build_record_in(language, base)?;
        render_argv(&record, &["<arg1>".to_string(), "<arg2>".to_string()])
            .map_err(|error| DraftError::new(field_for_error(&error), error.to_string()))
    }
}

fn trimmed_unique(values: &[String]) -> Vec<String> {
    aliasmgr_core::bulk::normalize_tags(values)
}

fn canonical_shells(selected: &[ShellKind]) -> Vec<ShellKind> {
    let mut result: Vec<ShellKind> = Vec::new();
    for shell in shell_choices() {
        if selected.contains(&shell) && !result.contains(&shell) {
            result.push(shell);
        }
    }
    // Preserve imported shells the four built-in toggles do not cover.
    for shell in selected {
        if !result.contains(shell) {
            result.push(shell.clone());
        }
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListInputStage {
    Value,
    EnvKey,
    EnvValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorOutcome {
    None,
    Dirty,
    SaveRequested,
    CancelRequested,
}

/// Editing state for one alias. `base_revision` is the revision the draft was
/// loaded from and is sent to the revision-checked update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub draft: AliasDraft,
    pub original: AliasDraft,
    pub base: AliasRecord,
    pub is_new: bool,
    pub base_revision: i64,
    pub field: Field,
    pub advanced: bool,
    pub input: TextInput,
    pub list_input: Option<TextInput>,
    pub list_input_stage: ListInputStage,
    pub cursor: usize,
    pub shell_cursor: usize,
    /// Detection/enablement labels for the four built-in shells, filled by the
    /// App when the editor opens (empty for imported-only shells).
    pub shell_choice_states: BTreeMap<ShellKind, ShellChoiceState>,
    pub error: Option<DraftError>,
    pub saving: bool,
    pub scroll: u16,
    /// Draft-checks side pane scroll/bounds (renderer-provided). In narrow
    /// layouts PageUp/PageDown scroll the side pane so validation stays at the
    /// top while argv preview and notes remain reachable below.
    pub side_scroll: u16,
    pub side_height: usize,
    pub side_max_scroll: u16,
    /// Last rendered validation/conflict status; a change re-reveals the top
    /// of Draft checks while a plain scroll keeps the user's position.
    pub side_status_key: Option<String>,
    /// Set when a save was refused because the stored revision moved on.
    pub conflict_revision: Option<i64>,
}

impl Editor {
    pub fn new(record: Option<&AliasRecord>) -> Self {
        let base = record.cloned().unwrap_or_default();
        let draft = if record.is_some() {
            AliasDraft::from_record(&base)
        } else {
            AliasDraft::default()
        };
        let input = TextInput::new(draft.name.clone());
        Self {
            original: draft.clone(),
            draft,
            base_revision: record.map(|value| value.revision).unwrap_or(0),
            is_new: record.is_none(),
            base,
            field: Field::Name,
            advanced: false,
            input,
            list_input: None,
            list_input_stage: ListInputStage::Value,
            cursor: 0,
            shell_cursor: 0,
            shell_choice_states: BTreeMap::new(),
            error: None,
            saving: false,
            scroll: 0,
            side_scroll: 0,
            side_height: 0,
            side_max_scroll: 0,
            side_status_key: None,
            conflict_revision: None,
        }
    }

    /// True when a list sub-editor holds text that has not been committed to
    /// the draft yet (Enter/Tab/Ctrl+S commits it). Compared against the
    /// current draft item for the active list input stage (environment key vs
    /// value), so a newly opened but unmodified sub-editor is not dirty.
    pub fn has_uncommitted_changes(&self) -> bool {
        match &self.list_input {
            Some(input) => input.value() != self.list_get(self.cursor),
            None => false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.original || self.has_uncommitted_changes()
    }

    pub fn title(&self) -> String {
        self.title_in(Language::En)
    }

    pub fn title_in(&self, language: Language) -> String {
        if self.is_new {
            tr!(language, Key::EditorTitleNew).to_string()
        } else {
            tr!(language, Key::EditorTitleEdit, self.base.name)
        }
    }

    pub fn shell_editor_choices(&self) -> Vec<ShellKind> {
        let mut choices = shell_choices();
        for shell in &self.draft.shells {
            if !choices.contains(shell) {
                choices.push(shell.clone());
            }
        }
        choices
    }

    pub fn env_display(&self) -> Vec<String> {
        self.env_display_in(Language::En)
    }

    pub fn env_display_in(&self, language: Language) -> Vec<String> {
        self.draft
            .environment
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}={}",
                    if key.is_empty() {
                        Key::EmptyKey.text(language)
                    } else {
                        key
                    },
                    if crate::text::is_sensitive_key(key) {
                        "***".to_string()
                    } else if value.is_empty() {
                        Key::EmptyEntry.text(language).to_string()
                    } else {
                        crate::text::one_line(value)
                    }
                )
            })
            .collect()
    }

    pub fn validate_now(&self) -> Result<AliasRecord, DraftError> {
        self.draft.to_record(&self.base)
    }

    pub fn validate_now_in(&self, language: Language) -> Result<AliasRecord, DraftError> {
        self.draft.to_record_in(language, &self.base)
    }

    fn commit_text(&mut self) {
        match self.field {
            Field::Name => self.draft.name = self.input.value().to_string(),
            Field::Executable => self.draft.executable = self.input.value().to_string(),
            Field::Description => self.draft.description = self.input.value().to_string(),
            Field::WorkingDirectory => {
                self.draft.working_directory = self.input.value().to_string()
            }
            _ => {}
        }
    }

    fn load_text(&mut self) {
        let value = match self.field {
            Field::Name => self.draft.name.clone(),
            Field::Executable => self.draft.executable.clone(),
            Field::Description => self.draft.description.clone(),
            Field::WorkingDirectory => self.draft.working_directory.clone(),
            _ => String::new(),
        };
        self.input = TextInput::new(value);
    }

    pub fn set_field(&mut self, field: Field) {
        if self.list_input.is_some() {
            self.commit_list_input(false);
        }
        self.commit_text();
        self.field = field;
        self.cursor = 0;
        self.shell_cursor = 0;
        if field.is_text() {
            self.load_text();
        }
    }

    pub fn next_field(&mut self, backwards: bool) {
        if self.list_input.is_some() {
            self.commit_list_input(false);
        }
        self.commit_text();
        let fields = visible_fields(self.advanced);
        let index = fields
            .iter()
            .position(|field| *field == self.field)
            .unwrap_or(0);
        let next = if backwards {
            (index + fields.len() - 1) % fields.len()
        } else {
            (index + 1) % fields.len()
        };
        self.set_field(fields[next]);
    }

    pub fn toggle_advanced(&mut self) {
        self.advanced = !self.advanced;
        if !self.advanced && self.field.is_advanced() {
            self.set_field(Field::Name);
        }
    }

    fn list_len(&self) -> usize {
        match self.field {
            Field::FixedArgs => self.draft.fixed_args.len(),
            Field::Tags => self.draft.tags.len(),
            Field::Environment => self.draft.environment.len(),
            Field::RestrictionPaths => self.draft.restriction_paths.len(),
            _ => 0,
        }
    }

    fn list_get(&self, index: usize) -> String {
        match self.field {
            Field::FixedArgs => self
                .draft
                .fixed_args
                .get(index)
                .cloned()
                .unwrap_or_default(),
            Field::Tags => self.draft.tags.get(index).cloned().unwrap_or_default(),
            Field::Environment => self
                .draft
                .environment
                .get(index)
                .map(|(key, value)| match self.list_input_stage {
                    ListInputStage::EnvKey => key.clone(),
                    _ => value.clone(),
                })
                .unwrap_or_default(),
            Field::RestrictionPaths => self
                .draft
                .restriction_paths
                .get(index)
                .cloned()
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn list_set(&mut self, index: usize, value: String) {
        match self.field {
            Field::FixedArgs => {
                if let Some(item) = self.draft.fixed_args.get_mut(index) {
                    *item = value;
                }
            }
            Field::Tags => {
                if let Some(item) = self.draft.tags.get_mut(index) {
                    *item = value;
                }
            }
            Field::RestrictionPaths => {
                if let Some(item) = self.draft.restriction_paths.get_mut(index) {
                    *item = value;
                }
            }
            Field::Environment => {
                if let Some((key, item)) = self.draft.environment.get_mut(index) {
                    match self.list_input_stage {
                        ListInputStage::EnvKey => *key = value,
                        _ => *item = value,
                    }
                }
            }
            _ => {}
        }
    }

    fn list_push_empty(&mut self) {
        match self.field {
            Field::FixedArgs => self.draft.fixed_args.push(String::new()),
            Field::Tags => self.draft.tags.push(String::new()),
            Field::RestrictionPaths => self.draft.restriction_paths.push(String::new()),
            Field::Environment => self.draft.environment.push((String::new(), String::new())),
            _ => {}
        }
    }

    fn list_remove(&mut self, index: usize) {
        match self.field {
            Field::FixedArgs if index < self.draft.fixed_args.len() => {
                self.draft.fixed_args.remove(index);
            }
            Field::Tags if index < self.draft.tags.len() => {
                self.draft.tags.remove(index);
            }
            Field::RestrictionPaths if index < self.draft.restriction_paths.len() => {
                self.draft.restriction_paths.remove(index);
            }
            Field::Environment if index < self.draft.environment.len() => {
                self.draft.environment.remove(index);
            }
            _ => {}
        }
    }

    fn list_swap(&mut self, left: usize, right: usize) {
        match self.field {
            Field::FixedArgs => self.draft.fixed_args.swap(left, right),
            Field::Tags => self.draft.tags.swap(left, right),
            Field::RestrictionPaths => self.draft.restriction_paths.swap(left, right),
            Field::Environment => self.draft.environment.swap(left, right),
            _ => {}
        }
    }

    fn start_list_edit(&mut self, new_entry: bool) {
        if new_entry {
            self.list_push_empty();
            self.cursor = self.list_len().saturating_sub(1);
        }
        if self.list_len() == 0 {
            return;
        }
        self.cursor = self.cursor.min(self.list_len() - 1);
        self.list_input_stage = if self.field == Field::Environment {
            if new_entry {
                ListInputStage::EnvKey
            } else {
                ListInputStage::EnvValue
            }
        } else {
            ListInputStage::Value
        };
        let value = self.list_get(self.cursor);
        self.list_input = Some(TextInput::new(value));
    }

    /// Commits the active sub-editor. When `advance_env` is true, Enter on an
    /// environment key moves on to its value; otherwise the sub-editor closes.
    fn commit_list_input(&mut self, advance_env: bool) {
        let Some(input) = self.list_input.take() else {
            return;
        };
        let value = input.value().to_string();
        self.list_set(self.cursor, value);
        if advance_env
            && self.field == Field::Environment
            && self.list_input_stage == ListInputStage::EnvKey
        {
            self.list_input_stage = ListInputStage::EnvValue;
            let value = self.list_get(self.cursor);
            self.list_input = Some(TextInput::new(value));
        }
    }

    fn cancel_list_input(&mut self) {
        self.list_input = None;
    }

    fn move_cursor(&mut self, delta: i64) {
        let len = self.list_len();
        if len == 0 {
            self.cursor = 0;
            return;
        }
        let next = self.cursor as i64 + delta;
        self.cursor = next.clamp(0, len as i64 - 1) as usize;
    }

    fn toggle_shell(&mut self) {
        let choices = self.shell_editor_choices();
        let Some(shell) = choices.get(self.shell_cursor).cloned() else {
            return;
        };
        if let Some(index) = self.draft.shells.iter().position(|item| *item == shell) {
            self.draft.shells.remove(index);
        } else {
            self.draft.shells.push(shell);
        }
    }

    fn cycle_target_type(&mut self, delta: i64) {
        let choices = target_type_choices();
        let index = choices
            .iter()
            .position(|choice| *choice == self.draft.target_type)
            .unwrap_or(0) as i64;
        let next = (index + delta).rem_euclid(choices.len() as i64) as usize;
        self.draft.target_type = choices[next].clone();
    }

    fn cycle_restriction_mode(&mut self, delta: i64) {
        let modes = [
            None,
            Some(RestrictionMode::Whitelist),
            Some(RestrictionMode::Blacklist),
        ];
        let index = modes
            .iter()
            .position(|mode| *mode == self.draft.restriction_mode)
            .unwrap_or(0) as i64;
        let next = (index + delta).rem_euclid(modes.len() as i64) as usize;
        self.draft.restriction_mode = modes[next];
    }

    /// Inserts sanitized pasted text into the active text field or list
    /// sub-editor. Returns true when text was inserted. While a background
    /// save owns the draft, paste is frozen just like key input.
    pub fn handle_paste(&mut self, text: &str) -> bool {
        if self.saving {
            return false;
        }
        if let Some(input) = self.list_input.as_mut() {
            input.insert_str(text);
            return true;
        }
        if self.field.is_text() {
            self.input.insert_str(text);
            self.commit_text();
            return true;
        }
        false
    }

    /// Handles a key while the editor is the active screen. Text fields consume
    /// every printable character, so `s`, `q`, `d`, `/` never reach globals.
    pub fn handle_key(&mut self, key: KeyEvent) -> EditorOutcome {
        if !is_actionable(&key) || self.saving {
            return EditorOutcome::None;
        }
        if is_ctrl(&key, 's') {
            // A list sub-editor keeps its text outside the draft until Enter.
            // Commit it before saving so the typed value is not silently lost.
            self.commit_list_input(false);
            self.commit_text();
            return EditorOutcome::SaveRequested;
        }
        match key.code {
            KeyCode::PageDown => {
                self.side_scroll = self
                    .side_scroll
                    .saturating_add(self.side_height.max(1) as u16)
                    .min(self.side_max_scroll);
                return EditorOutcome::Dirty;
            }
            KeyCode::PageUp => {
                self.side_scroll = self
                    .side_scroll
                    .saturating_sub(self.side_height.max(1) as u16)
                    .min(self.side_max_scroll);
                return EditorOutcome::Dirty;
            }
            _ => {}
        }
        if let Some(input) = self.list_input.as_mut() {
            match key.code {
                KeyCode::Enter => {
                    self.commit_list_input(true);
                    return EditorOutcome::Dirty;
                }
                KeyCode::Esc => {
                    self.cancel_list_input();
                    return EditorOutcome::Dirty;
                }
                KeyCode::Tab => {
                    self.commit_list_input(false);
                    self.next_field(false);
                    return EditorOutcome::Dirty;
                }
                KeyCode::BackTab => {
                    self.commit_list_input(false);
                    self.next_field(true);
                    return EditorOutcome::Dirty;
                }
                _ => {
                    let changed = input.handle_key(key);
                    return if changed {
                        EditorOutcome::Dirty
                    } else {
                        EditorOutcome::None
                    };
                }
            }
        }
        if key.code == KeyCode::F(3) {
            self.toggle_advanced();
            return EditorOutcome::Dirty;
        }
        match key.code {
            KeyCode::Tab => {
                self.next_field(false);
                return EditorOutcome::Dirty;
            }
            KeyCode::BackTab => {
                self.next_field(true);
                return EditorOutcome::Dirty;
            }
            KeyCode::Esc => return EditorOutcome::CancelRequested,
            _ => {}
        }
        if self.field.is_text() {
            if key.code == KeyCode::Enter {
                self.commit_text();
                self.next_field(false);
                return EditorOutcome::Dirty;
            }
            let changed = self.input.handle_key(key);
            if changed {
                self.commit_text();
                return EditorOutcome::Dirty;
            }
            return EditorOutcome::None;
        }
        match self.field {
            Field::TargetType => match key.code {
                KeyCode::Left => {
                    self.cycle_target_type(-1);
                    EditorOutcome::Dirty
                }
                KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => {
                    self.cycle_target_type(1);
                    EditorOutcome::Dirty
                }
                _ => EditorOutcome::None,
            },
            Field::PassArgs => match key.code {
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.draft.pass_args = !self.draft.pass_args;
                    EditorOutcome::Dirty
                }
                _ => EditorOutcome::None,
            },
            Field::PathMode => match key.code {
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => {
                    self.draft.path_mode = match &self.draft.path_mode {
                        PathMode::Absolute => PathMode::RelativeToWorkingDirectory,
                        PathMode::RelativeToWorkingDirectory => PathMode::Absolute,
                    };
                    EditorOutcome::Dirty
                }
                _ => EditorOutcome::None,
            },
            Field::RestrictionMode => match key.code {
                KeyCode::Left => {
                    self.cycle_restriction_mode(-1);
                    EditorOutcome::Dirty
                }
                KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => {
                    self.cycle_restriction_mode(1);
                    EditorOutcome::Dirty
                }
                _ => EditorOutcome::None,
            },
            Field::Shells => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.shell_cursor = self.shell_cursor.saturating_sub(1);
                    EditorOutcome::Dirty
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max = self.shell_editor_choices().len().saturating_sub(1);
                    self.shell_cursor = (self.shell_cursor + 1).min(max);
                    EditorOutcome::Dirty
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.toggle_shell();
                    EditorOutcome::Dirty
                }
                _ => EditorOutcome::None,
            },
            Field::FixedArgs | Field::Tags | Field::Environment | Field::RestrictionPaths => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.move_cursor(-1);
                        EditorOutcome::Dirty
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.move_cursor(1);
                        EditorOutcome::Dirty
                    }
                    KeyCode::Char('K') => {
                        if self.cursor > 0 {
                            self.list_swap(self.cursor, self.cursor - 1);
                            self.cursor -= 1;
                        }
                        EditorOutcome::Dirty
                    }
                    KeyCode::Char('J') => {
                        if self.cursor + 1 < self.list_len() {
                            self.list_swap(self.cursor, self.cursor + 1);
                            self.cursor += 1;
                        }
                        EditorOutcome::Dirty
                    }
                    KeyCode::Char('a') => {
                        self.start_list_edit(true);
                        EditorOutcome::Dirty
                    }
                    KeyCode::Char('d') => {
                        self.list_remove(self.cursor);
                        self.cursor = self.cursor.min(self.list_len().saturating_sub(1));
                        EditorOutcome::Dirty
                    }
                    KeyCode::Enter => {
                        self.start_list_edit(false);
                        EditorOutcome::Dirty
                    }
                    _ => EditorOutcome::None,
                }
            }
            _ => EditorOutcome::None,
        }
    }

    /// Replaces the draft with the current stored record (conflict reload).
    pub fn reload_from(&mut self, record: &AliasRecord) {
        self.base = record.clone();
        self.base_revision = record.revision;
        self.draft = AliasDraft::from_record(record);
        self.original = self.draft.clone();
        self.field = Field::Name;
        self.list_input = None;
        self.error = None;
        self.conflict_revision = None;
        self.load_text();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::is_actionable;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typing(text: &str) -> Vec<KeyEvent> {
        text.chars().map(|c| key(KeyCode::Char(c))).collect()
    }

    fn sample_record() -> AliasRecord {
        let mut environment = BTreeMap::new();
        environment.insert("TOKEN".to_string(), "hunter2".to_string());
        AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            fixed_args: vec!["status".into(), "with space".into()],
            environment,
            shells: vec![ShellKind::Bash, ShellKind::PowerShell7],
            description: "git status".into(),
            tags: vec!["git".into()],
            ..Default::default()
        }
    }

    #[test]
    fn draft_round_trips_every_editable_field() {
        let record = sample_record();
        let draft = AliasDraft::from_record(&record);
        let rebuilt = draft.to_record(&record).unwrap();
        assert_eq!(rebuilt.name, record.name);
        assert_eq!(rebuilt.fixed_args, record.fixed_args);
        assert_eq!(rebuilt.environment, record.environment);
        assert_eq!(rebuilt.shells, record.shells);
        assert_eq!(rebuilt.tags, record.tags);
        assert_eq!(rebuilt.description, record.description);
        assert_eq!(rebuilt.record_checksum, record_checksum(&rebuilt).unwrap());
    }

    #[test]
    fn structured_args_preserve_spaces_quotes_empty_and_cjk() {
        let mut editor = Editor::new(None);
        editor.set_field(Field::FixedArgs);
        editor.draft.name = "cm".into();
        editor.draft.executable = "python3".into();
        // a -> edit new empty argument
        assert_eq!(
            editor.handle_key(key(KeyCode::Char('a'))),
            EditorOutcome::Dirty
        );
        for event in typing("two words") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        editor.handle_key(key(KeyCode::Char('a')));
        for event in typing("say \"hi\"") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        editor.handle_key(key(KeyCode::Char('a')));
        for event in typing("中文 参数") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        editor.handle_key(key(KeyCode::Char('a')));
        editor.handle_key(key(KeyCode::Enter)); // commit empty string
        editor.handle_key(key(KeyCode::Char('a')));
        for event in typing("{{args}}") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(
            editor.draft.fixed_args,
            vec![
                "two words".to_string(),
                "say \"hi\"".to_string(),
                "中文 参数".to_string(),
                String::new(),
                "{{args}}".to_string()
            ]
        );
        let record = editor.draft.to_record(&editor.base).unwrap();
        assert_eq!(record.fixed_args, editor.draft.fixed_args);
        // Expansion keeps argv boundaries; the empty string remains an element.
        let argv = render_argv(&record, &["u1".into()]).unwrap();
        assert_eq!(
            argv,
            vec![
                "python3".to_string(),
                "two words".to_string(),
                "say \"hi\"".to_string(),
                "中文 参数".to_string(),
                String::new(),
                "u1".to_string()
            ]
        );
    }

    #[test]
    fn argv_preview_works_while_a_new_alias_name_is_still_empty() {
        let editor = Editor::new(None);
        let mut draft = editor.draft.clone();
        draft.executable = "python3".into();
        draft.fixed_args = vec!["script.py".into(), "two words".into()];
        assert_eq!(
            draft.argv_preview(&editor.base).unwrap(),
            vec![
                "python3".to_string(),
                "script.py".to_string(),
                "two words".to_string(),
                "<arg1>".to_string(),
                "<arg2>".to_string()
            ]
        );
        // Saving still requires the core name validation.
        assert_eq!(
            draft.to_record(&editor.base).unwrap_err().field,
            Some(Field::Name)
        );
    }

    #[test]
    fn args_can_be_reordered_and_deleted_without_rejoining() {
        let mut editor = Editor::new(Some(&sample_record()));
        editor.set_field(Field::FixedArgs);
        assert_eq!(editor.draft.fixed_args, vec!["status", "with space"]);
        editor.handle_key(key(KeyCode::Char('J')));
        assert_eq!(editor.draft.fixed_args, vec!["with space", "status"]);
        assert_eq!(editor.cursor, 1);
        editor.handle_key(key(KeyCode::Char('K')));
        assert_eq!(editor.draft.fixed_args, vec!["status", "with space"]);
        editor.handle_key(key(KeyCode::Char('d')));
        assert_eq!(editor.draft.fixed_args, vec!["with space"]);
    }

    #[test]
    fn editing_a_row_writes_only_that_argv_element() {
        let mut editor = Editor::new(Some(&sample_record()));
        editor.set_field(Field::FixedArgs);
        editor.handle_key(key(KeyCode::Char('j'))); // select "with space"
        editor.handle_key(key(KeyCode::Enter));
        for _ in 0.."with space".len() {
            editor.handle_key(key(KeyCode::Backspace));
        }
        for event in typing("--format=oneline") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(
            editor.draft.fixed_args,
            vec!["status".to_string(), "--format=oneline".to_string()]
        );
    }

    #[test]
    fn text_fields_consume_shortcut_letters_and_ctrl_s_requests_save() {
        let mut editor = Editor::new(None);
        editor.set_field(Field::Name);
        for event in typing("qsd/中文") {
            assert_ne!(
                editor.handle_key(event),
                EditorOutcome::SaveRequested,
                "letters must never trigger global actions while typing"
            );
        }
        assert_eq!(editor.input.value(), "qsd/中文");
        assert_eq!(editor.draft.name, "qsd/中文");
        let save = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(editor.handle_key(save), EditorOutcome::SaveRequested);
        assert_eq!(editor.input.value(), "qsd/中文");
    }

    #[test]
    fn ctrl_s_commits_a_pending_list_edit_before_saving() {
        let mut editor = Editor::new(Some(&sample_record()));
        editor.set_field(Field::FixedArgs);
        editor.handle_key(key(KeyCode::Enter));
        editor
            .list_input
            .as_mut()
            .unwrap()
            .set_value("committed-on-save");
        let save = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(editor.handle_key(save), EditorOutcome::SaveRequested);
        assert_eq!(
            editor.draft.fixed_args,
            vec!["committed-on-save".to_string(), "with space".to_string()]
        );
    }

    #[test]
    fn validation_errors_map_to_fields() {
        let mut editor = Editor::new(None);
        editor.draft.name = "bad name".into();
        editor.draft.executable = "git".into();
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::Name));

        editor.draft.name = "gs".into();
        editor.draft.fixed_args = vec!["{{args}}".into()];
        editor.draft.pass_args = false;
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::FixedArgs));

        editor.draft.fixed_args.clear();
        editor.draft.pass_args = true;
        editor.draft.shells.clear();
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::Shells));

        editor.draft.shells = vec![ShellKind::Bash];
        editor.draft.executable = "   ".into();
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::Executable));
    }

    #[test]
    fn restriction_requires_a_mode_and_absolute_paths() {
        let absolute = std::env::temp_dir().to_string_lossy().into_owned();
        let mut editor = Editor::new(None);
        editor.draft.name = "rmwork".into();
        editor.draft.executable = "rm".into();
        editor.draft.restriction_paths = vec![format!(" {absolute} "), String::new()];
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::RestrictionMode));

        editor.draft.restriction_mode = Some(RestrictionMode::Whitelist);
        let record = editor.validate_now().unwrap();
        let restriction = record.restriction.unwrap();
        assert_eq!(restriction.mode, RestrictionMode::Whitelist);
        assert_eq!(restriction.paths, vec![absolute.clone()]);

        editor.draft.restriction_paths = vec!["relative".into()];
        let error = editor.validate_now().unwrap_err();
        assert_eq!(error.field, Some(Field::RestrictionPaths));
    }

    #[test]
    fn dirty_state_tracks_edits_and_reload_clears_it() {
        let record = sample_record();
        let mut editor = Editor::new(Some(&record));
        assert!(!editor.is_dirty());
        editor.set_field(Field::Description);
        editor.handle_key(key(KeyCode::Char('!')));
        assert!(editor.is_dirty());
        editor.reload_from(&record);
        assert!(!editor.is_dirty());
        assert_eq!(editor.base_revision, record.revision);
    }

    #[test]
    fn tab_order_respects_advanced_toggle() {
        let mut editor = Editor::new(None);
        let mut seen = Vec::new();
        for _ in 0..Field::BASIC.len() {
            seen.push(editor.field);
            editor.handle_key(key(KeyCode::Tab));
        }
        assert_eq!(seen, Field::BASIC.to_vec());
        assert_eq!(editor.field, Field::Name);
        editor.set_field(Field::Tags);
        editor.toggle_advanced();
        editor.next_field(false);
        assert_eq!(editor.field, Field::WorkingDirectory);
    }

    #[test]
    fn target_type_cycles_all_supported_types() {
        let mut editor = Editor::new(None);
        editor.set_field(Field::TargetType);
        let mut seen = Vec::new();
        for _ in 0..target_type_choices().len() {
            seen.push(editor.draft.target_type.clone());
            editor.handle_key(key(KeyCode::Right));
        }
        assert_eq!(seen, target_type_choices());
    }

    #[test]
    fn shell_toggle_adds_and_removes_shells() {
        let mut editor = Editor::new(None);
        editor.set_field(Field::Shells);
        assert_eq!(editor.draft.shells, vec![ShellKind::Bash]);
        editor.handle_key(key(KeyCode::Down));
        editor.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(editor.draft.shells, vec![ShellKind::Bash, ShellKind::Zsh]);
        editor.handle_key(key(KeyCode::Up));
        editor.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(editor.draft.shells, vec![ShellKind::Zsh]);
    }

    #[test]
    fn environment_values_are_masked_in_the_editor_list() {
        let mut editor = Editor::new(Some(&sample_record()));
        let lines = editor.env_display();
        assert_eq!(lines, vec!["TOKEN=***".to_string()]);
        // Non-sensitive values stay visible (M-21 shared sensitivity rule).
        editor.draft.environment.push(("FOO".into(), "bar".into()));
        assert!(editor.env_display().contains(&"FOO=bar".to_string()));
        // Sensitive values are masked even when empty or with a suffixed key.
        editor
            .draft
            .environment
            .push(("PASSWORD".into(), String::new()));
        editor
            .draft
            .environment
            .push(("DB_TOKEN_FILE".into(), "suffix".into()));
        editor
            .draft
            .environment
            .push(("EMPTY_PLAIN".into(), String::new()));
        let displayed = editor.env_display();
        assert!(
            displayed.contains(&"PASSWORD=***".to_string()),
            "{displayed:?}"
        );
        assert!(
            displayed.contains(&"DB_TOKEN_FILE=***".to_string()),
            "{displayed:?}"
        );
        assert!(
            displayed
                .iter()
                .any(|line| line.starts_with("EMPTY_PLAIN=")),
            "{displayed:?}"
        );
        assert!(!lines.join("\n").contains("hunter2"));
    }

    #[test]
    fn env_value_is_only_shown_while_explicitly_editing_it() {
        let mut editor = Editor::new(Some(&sample_record()));
        editor.set_field(Field::Environment);
        assert_eq!(editor.env_display(), vec!["TOKEN=***"]);
        editor.handle_key(key(KeyCode::Enter));
        // The active value input contains the real value for the user to edit;
        // the list renderer still masks it.
        assert_eq!(editor.list_input.as_ref().unwrap().value(), "hunter2");
        assert_eq!(editor.env_display(), vec!["TOKEN=***"]);
    }

    #[test]
    fn new_environment_entry_edits_key_then_value() {
        let mut editor = Editor::new(None);
        editor.set_field(Field::Environment);
        editor.handle_key(key(KeyCode::Char('a')));
        for event in typing("MODE") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(editor.list_input_stage, ListInputStage::EnvValue);
        for event in typing("fast") {
            editor.handle_key(event);
        }
        editor.handle_key(key(KeyCode::Enter));
        assert_eq!(
            editor.draft.environment,
            vec![("MODE".to_string(), "fast".to_string())]
        );
    }

    #[test]
    fn empty_working_directory_becomes_none() {
        let mut editor = Editor::new(None);
        editor.draft.name = "gs".into();
        editor.draft.executable = "git".into();
        editor.draft.working_directory = "   ".into();
        assert!(editor.validate_now().unwrap().working_directory.is_none());
        editor.draft.working_directory = "/tmp/work".into();
        assert_eq!(
            editor.validate_now().unwrap().working_directory.as_deref(),
            Some("/tmp/work")
        );
    }

    #[test]
    fn relative_working_directory_follows_the_shared_policy() {
        // HOME/USERPROFILE are process-global and uninstall tests in this
        // binary swap them through `HomeGuard`; hold the shared TUI env lock so
        // the expected home directory cannot change mid-test.
        let _env_lock = crate::test_support::ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = aliasmgr_core::config::home_dir()
            .expect("test environment must expose a home directory");
        let mut editor = Editor::new(None);
        editor.draft.name = "gs".into();
        editor.draft.executable = "git".into();
        editor.draft.working_directory = "relative/dir".into();
        let error = editor
            .draft
            .to_record_with_policy(Language::En, &editor.base, false)
            .unwrap_err();
        assert_eq!(error.field, Some(Field::WorkingDirectory));
        assert!(error
            .message
            .contains("working directory must be an absolute path"));
        assert!(
            editor
                .draft
                .to_record_with_policy(Language::En, &editor.base, true)
                .is_ok(),
            "allow_relative_paths=true permits the draft"
        );

        let absolute = if cfg!(windows) {
            "C:\\work"
        } else {
            "/tmp/work"
        };
        editor.draft.working_directory = format!("  {absolute}  ");
        let record = editor
            .draft
            .to_record_with_policy(Language::En, &editor.base, false)
            .unwrap();
        assert_eq!(
            record.working_directory.as_deref(),
            Some(absolute),
            "whitespace is trimmed before storage"
        );
        editor.draft.working_directory = "  ~/project  ".into();
        let record = editor
            .draft
            .to_record_with_policy(Language::En, &editor.base, false)
            .unwrap();
        let expanded = record.working_directory.unwrap();
        assert!(std::path::Path::new(&expanded).is_absolute(), "{expanded}");
        // Path equality is component-wise, so this tolerates trailing
        // separators and legitimate `~` characters in home paths (8.3 short
        // names like `RUNNER~1`).
        assert_eq!(
            std::path::Path::new(&expanded),
            home.join("project").as_path(),
            "{expanded}"
        );

        editor.draft.working_directory = "  relative/dir  ".into();
        let record = editor
            .draft
            .to_record_with_policy(Language::En, &editor.base, true)
            .unwrap();
        assert_eq!(record.working_directory.as_deref(), Some("relative/dir"));
    }

    #[test]
    fn actionability_ignores_key_release() {
        let mut release = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        release.kind = crossterm::event::KeyEventKind::Release;
        assert!(!is_actionable(&release));
    }

    #[test]
    fn localized_labels_semantics_and_draft_errors_follow_language() {
        assert_eq!(Field::Name.label_in(Language::Zh), "名称");
        assert_eq!(Field::TargetType.label(), "Target type");
        assert_eq!(Field::TargetType.label_in(Language::Zh), "目标类型");
        assert_eq!(ShellChoiceState::Enabled.label_in(Language::Zh), "[已启用]");
        assert_eq!(ShellChoiceState::Enabled.label(), "[enabled]");
        assert_eq!(
            target_type_label_in(Language::Zh, &TargetType::PythonScript),
            "Python 脚本"
        );
        assert_eq!(
            target_type_label(&TargetType::PythonScript),
            "python_script"
        );
        assert_eq!(
            target_type_semantics_in(Language::Zh, &TargetType::Batch),
            "通过批处理执行器运行；会拒绝 % ! & | ^ < >"
        );

        let base = AliasRecord::default();
        let mut draft = AliasDraft::default();
        draft.environment.push((String::new(), "v".into()));
        let error = draft.to_record_in(Language::Zh, &base).unwrap_err();
        assert_eq!(error.field, Some(Field::Environment));
        assert!(
            error.message.contains("环境变量键不能为空"),
            "{}",
            error.message
        );
        let english = draft.to_record(&base).unwrap_err();
        assert!(
            english
                .message
                .contains("environment key must not be empty"),
            "{}",
            english.message
        );

        let restriction = AliasDraft {
            name: "tool".into(),
            executable: "tool".into(),
            restriction_paths: vec!["/tmp".into()],
            ..Default::default()
        };
        let error = restriction.to_record_in(Language::Zh, &base).unwrap_err();
        assert_eq!(error.field, Some(Field::RestrictionMode));
        assert!(
            error.message.contains("请为限制路径选择白名单或黑名单"),
            "{}",
            error.message
        );

        let editor = Editor::new(None);
        assert_eq!(editor.title_in(Language::Zh), "新建别名");
        assert_eq!(editor.title(), "New alias");
    }

    #[test]
    fn uncommitted_list_input_counts_as_dirty_per_stage() {
        let base = AliasRecord {
            name: "gs".into(),
            executable: "git".into(),
            fixed_args: vec!["status".into()],
            environment: [("KEY".to_string(), "VAL".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let mut editor = Editor::new(Some(&base));
        assert!(!editor.has_uncommitted_changes());
        assert!(!editor.is_dirty());

        // Fixed args: an open sub-editor matching the row is clean; changing
        // its text is dirty before Enter/Tab commits it.
        editor.set_field(Field::FixedArgs);
        editor.start_list_edit(false);
        assert!(!editor.has_uncommitted_changes());
        if let Some(input) = editor.list_input.as_mut() {
            input.set_value("status-edited");
        }
        assert!(editor.has_uncommitted_changes());
        assert!(editor.is_dirty());
        editor.commit_list_input(false);
        assert!(!editor.has_uncommitted_changes());
        assert!(editor.is_dirty(), "committed draft differs from original");
        editor.cancel_list_input();
        editor.draft.fixed_args = vec!["status".into()];
        assert!(!editor.is_dirty());

        // Environment key/value stages compare against their own field.
        editor.set_field(Field::Environment);
        editor.list_input_stage = ListInputStage::EnvKey;
        editor.cursor = 0;
        editor.list_input = Some(TextInput::new("KEY"));
        assert!(!editor.has_uncommitted_changes());
        editor.list_input = Some(TextInput::new("KEY2"));
        assert!(editor.has_uncommitted_changes());
        editor.list_input_stage = ListInputStage::EnvValue;
        editor.list_input = Some(TextInput::new("VAL"));
        assert!(!editor.has_uncommitted_changes());
        editor.list_input = Some(TextInput::new("VAL2"));
        assert!(editor.has_uncommitted_changes());
    }
}
