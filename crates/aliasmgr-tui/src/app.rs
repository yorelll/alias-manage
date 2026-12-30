//! Application state and the keybinding state machine.
//!
//! All persistence goes through `AliasService`/`Database`; the TUI never writes
//! files, profiles, or the database directly except through the shared core.

use crate::{
    data::{self, JobKind, JobResult, Jobs, Snapshot},
    i18n::{self, Key, Language},
    import_export::{
        ExportAction, ExportPhase, ExportState, ImportAction, ImportPhase, ImportState,
    },
    input::{is_actionable, is_ctrl, TextInput},
    model::{DraftError, Editor, EditorOutcome, Field, ShellChoiceState},
    settings::{SettingsField, SettingsOutcome, SettingsState},
    shell_setup_ui::{SetupApp, SetupOrigin},
    text,
    theme::Theme,
    tr,
    uninstall_ui::{UninstallAction, UninstallPhase, UninstallState},
};
use aliasmgr_core::{
    bulk::{self, BulkItemResult, BulkOutcome, BulkTarget},
    config::AppPaths,
    detection::{self, ShellInstallation},
    doctor::DoctorFinding,
    error::AliasError,
    integration,
    lock::FileLock,
    model::{AliasRecord, ShellKind, ShellStatus, SUPPORTED_SHELLS},
    search::{search, SearchField, SearchQuery, SortField},
    service::AliasService,
    shell_setup::{self, ShellReadinessProblem, ShellSetupPlan},
    storage::Database,
    sync::{self, SyncCoordinator, SyncRun},
    validation::{validate_alias_name, validate_powershell_name},
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Detail,
}

/// Viewport metrics computed by the renderer for a scrollable pane. Key
/// handling clamps against `max_scroll` and pages by `height`, so a scroll
/// screen can never run past its content into blank space.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollMetrics {
    pub height: usize,
    pub rows: usize,
    pub max_scroll: u16,
}

/// Maximum number of recent warning/error statuses kept for the message view.
pub const STATUS_HISTORY_LIMIT: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub kind: StatusKind,
    pub text: String,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            kind: StatusKind::Info,
            text: Key::Ready.text(Language::En).to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterState {
    pub input: TextInput,
    pub active: bool,
    pub field: SearchField,
    pub fuzzy: bool,
    pub tags: Vec<String>,
    pub sort: SortField,
    pub descending: bool,
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            input: TextInput::default(),
            active: false,
            field: SearchField::All,
            fuzzy: false,
            tags: Vec::new(),
            sort: SortField::Name,
            descending: false,
        }
    }
}

/// One row of the tag facet picker: the tag, how many shared aliases carry it
/// (from core `AliasService::tag_counts`) and whether it is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagFacetEntry {
    pub tag: String,
    pub count: usize,
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkOperation {
    Enable,
    Disable,
    Delete,
    AddTag,
    RemoveTag,
}

impl BulkOperation {
    pub fn label_in(self, language: Language) -> &'static str {
        let key = match self {
            BulkOperation::Enable => Key::BulkEnableTitle,
            BulkOperation::Disable => Key::BulkDisableTitle,
            BulkOperation::Delete => Key::BulkDeleteTitle,
            BulkOperation::AddTag => Key::BulkAddTagTitle,
            BulkOperation::RemoveTag => Key::BulkRemoveTagTitle,
        };
        key.text(language)
    }

    /// Reason code reported by the background auto-sync job.
    pub fn reason(self) -> &'static str {
        match self {
            BulkOperation::Enable => "bulk_enable",
            BulkOperation::Disable => "bulk_disable",
            BulkOperation::Delete => "bulk_delete",
            BulkOperation::AddTag => "bulk_add_tag",
            BulkOperation::RemoveTag => "bulk_remove_tag",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkResultState {
    pub operation: BulkOperation,
    pub results: Vec<BulkItemResult>,
    /// Localized auto-sync status suffix (started / off / busy / no changes).
    pub sync: String,
    pub scroll: u16,
}

/// Comma-separated tag input normalized through core's shared rule.
pub fn parse_tag_input(value: &str) -> Vec<String> {
    let raw = value
        .split(',')
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    bulk::normalize_tags(&raw)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    Alias,
    File,
}

impl PreviewMode {
    pub fn label(self) -> &'static str {
        self.label_in(Language::En)
    }

    pub fn label_in(self, language: Language) -> &'static str {
        let key = match self {
            PreviewMode::Alias => Key::ModeAliasDefinition,
            PreviewMode::File => Key::ModeWholeShellFile,
        };
        key.text(language)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewState {
    pub alias: Box<AliasRecord>,
    pub shells: Vec<ShellKind>,
    pub index: usize,
    pub body: String,
    pub error: Option<String>,
    pub scroll: u16,
    pub mode: PreviewMode,
}

impl PreviewState {
    pub fn shell(&self) -> Option<&ShellKind> {
        self.shells.get(self.index)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorState {
    pub findings: Vec<DoctorFinding>,
    pub selected: usize,
    pub scroll: u16,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollState {
    pub title: String,
    pub lines: Vec<String>,
    pub scroll: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReportState {
    pub run: SyncRun,
    pub scroll: u16,
    pub retry: bool,
    /// `Some(reason)` when this report came from an automatic post-write sync.
    pub auto: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    ConfirmDelete {
        alias: Box<AliasRecord>,
    },
    ConfirmQuit,
    /// Quit requested while a background job runs: read-only results may be
    /// discarded, write jobs must finish first.
    ConfirmQuitBusy {
        job: String,
        read_only: bool,
    },
    ConfirmDiscard,
    Rename {
        alias: Box<AliasRecord>,
        input: TextInput,
        error: Option<String>,
    },
    TagFilter {
        entries: Vec<TagFacetEntry>,
        cursor: usize,
    },
    ConfirmBulkDelete {
        aliases: Vec<AliasRecord>,
    },
    BulkTag {
        operation: BulkOperation,
        targets: Vec<AliasRecord>,
        input: TextInput,
    },
    Conflict {
        base: Box<AliasRecord>,
        current: Box<AliasRecord>,
    },
    /// The record was deleted in another front end while the editor was open.
    Deleted {
        name: String,
    },
    /// Startup shell-integration notice. Never a full wizard; the user can
    /// repair, ignore for this session, or persist a disable/dismiss.
    ShellNotice {
        notices: Vec<ShellNotice>,
        cursor: usize,
    },
    /// Add/edit was blocked because a target shell is disabled or its loader is
    /// invalid. The draft is kept; Enter opens the shared setup flow.
    ShellPreflight {
        problems: Vec<ShellReadinessProblem>,
        shells: Vec<ShellKind>,
    },
    Message {
        title: String,
        lines: Vec<String>,
        scroll: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellNoticeKind {
    InvalidEnabled,
    NewlyDetected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellNotice {
    pub kind: ShellNoticeKind,
    pub shell: ShellKind,
}

#[derive(Debug)]
pub enum Screen {
    Browse,
    Editor(Box<Editor>),
    Preview(PreviewState),
    Doctor(DoctorState),
    Help(ScrollState),
    SyncReport(SyncReportState),
    BulkResult(BulkResultState),
    Import(ImportState),
    Export(ExportState),
    Settings(Box<SettingsState>),
    Uninstall(Box<UninstallState>),
    /// First-run wizard, startup repair, the settings shell panel, or the
    /// add/edit preflight. The state machine lives in `shell_setup_ui`.
    ShellSetup(Box<SetupApp>),
}

pub struct App {
    pub root: PathBuf,
    pub database: Database,
    pub snapshot: Snapshot,
    pub visible: Vec<usize>,
    pub selected: usize,
    pub list_offset: usize,
    pub list_height: usize,
    pub detail_scroll: u16,
    pub detail_height: u16,
    pub preview_height: usize,
    pub preview_max_scroll: u16,
    pub preview_rows: usize,
    pub doctor_height: usize,
    pub doctor_max_scroll: u16,
    pub doctor_rows: usize,
    /// Wrapped row `(start, height)` of each Doctor finding for selection
    /// tracking, computed by the renderer alongside `doctor_rows`.
    pub doctor_finding_rows: Vec<(usize, usize)>,
    /// Renderer-computed viewport metrics per scrollable screen. Only the
    /// active screen's entry is read by key handling.
    pub detail_metrics: ScrollMetrics,
    pub help_metrics: ScrollMetrics,
    pub sync_metrics: ScrollMetrics,
    pub bulk_metrics: ScrollMetrics,
    pub import_metrics: ScrollMetrics,
    pub export_metrics: ScrollMetrics,
    pub filter: FilterState,
    /// Tag counts from core `AliasService::tag_counts`, refreshed with the
    /// snapshot. Used only for display; the picker re-reads the shared API.
    pub tag_counts: BTreeMap<String, usize>,
    /// Multi-select mode (`v`) and the ids marked with `Space`/`a`.
    pub selection_mode: bool,
    pub marked: BTreeSet<Uuid>,
    pub screen: Screen,
    pub focus: Focus,
    pub show_detail: bool,
    /// Set by the renderer; lets Enter/Esc choose between the wide two-pane
    /// and narrow single-pane semantics without a second size query.
    pub wide_layout: bool,
    pub modal: Option<Modal>,
    pub status: Status,
    /// Recent warning/error statuses, newest last, for the `!`/`m` message view.
    pub status_history: Vec<Status>,
    /// Renderer-computed scroll bounds for `Modal::Message`.
    pub message_max_scroll: u16,
    pub message_page: u16,
    /// Scroll offset/bounds for wrapped modal content (Conflict, confirm,
    /// preflight, ...). Conflict keeps its decision options pinned below the
    /// scrollable diff.
    pub modal_scroll: u16,
    pub modal_max_scroll: u16,
    pub modal_page: u16,
    pub theme: Theme,
    /// Shared `runtime.language` mode read at startup / config reload.
    pub lang: Language,
    pub should_quit: bool,
    pub dirty: bool,
    pub jobs: Jobs,
    /// Monotonic id for background write requests (stale results are dropped).
    write_seq: u64,
    /// Confirmed quit that waits for running write jobs to finish.
    pub quit_after_jobs: bool,
    /// Screen that started the running sync job; completion only replaces the
    /// same view, otherwise the report is stashed for `F6`.
    sync_origin: Option<ScreenToken>,
    /// Latest sync report completed while the user was elsewhere.
    stashed_sync_report: Option<SyncReportState>,
    /// Screens restored when stashed reports opened with F6 are closed, in
    /// LIFO order. A stack keeps nested F6 chains (including Help layers)
    /// from overwriting and losing the original dirty screen.
    sync_report_returns: Vec<Screen>,
    pub saving: bool,
    pub external_pending: bool,
    /// True while an uninstall worker runs (and after a purge removed the
    /// database) with an in-memory placeholder connection. Cleared when the
    /// real database is reopened.
    pub database_detached: bool,
    /// When the DB snapshot was last refreshed (relative time in the header).
    pub last_refresh: Instant,
    /// Set by the renderer. While the terminal is too small every key except
    /// q/Ctrl+C is ignored, so invisible destructive modals cannot fire.
    pub too_small: bool,
    last_external_check: Instant,
    /// Latest shared shell detection rows/plans (read-only projection).
    pub shell_rows: Vec<ShellInstallation>,
    pub shell_plans: BTreeMap<ShellKind, ShellSetupPlan>,
    shell_scan: Option<Receiver<ShellInstallation>>,
    pending_shell_notices: Vec<ShellNotice>,
    /// Shells ignored for this session only (never persisted).
    shell_notices_ignored: Vec<ShellKind>,
    /// Screen replaced by the shell setup panel (editor or settings), restored
    /// when the panel closes so drafts are never discarded.
    suspended: Option<Box<Screen>>,
    /// Screens suspended by nested Help layers (`?`), restored in LIFO order
    /// on Esc with their drafts, scroll offsets and sub-state intact. A stack
    /// (not a single slot) keeps Help -> F6 SyncReport -> Help chains safe.
    help_returns: Vec<Screen>,
    /// Set when Esc abandons a read-only background job (Import preview /
    /// Doctor); its late result must clear state without popping a result or
    /// touching the current screen.
    abandoned_read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenToken {
    Browse,
    Editor,
    Preview,
    Doctor,
    Help,
    SyncReport,
    BulkResult,
    Import,
    Export,
    Settings,
    Uninstall,
    ShellSetup,
}

fn screen_token(screen: &Screen) -> ScreenToken {
    match screen {
        Screen::Browse => ScreenToken::Browse,
        Screen::Editor(_) => ScreenToken::Editor,
        Screen::Preview(_) => ScreenToken::Preview,
        Screen::Doctor(_) => ScreenToken::Doctor,
        Screen::Help(_) => ScreenToken::Help,
        Screen::SyncReport(_) => ScreenToken::SyncReport,
        Screen::BulkResult(_) => ScreenToken::BulkResult,
        Screen::Import(_) => ScreenToken::Import,
        Screen::Export(_) => ScreenToken::Export,
        Screen::Settings(_) => ScreenToken::Settings,
        Screen::Uninstall(_) => ScreenToken::Uninstall,
        Screen::ShellSetup(_) => ScreenToken::ShellSetup,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModalScroll {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// Scroll keys for a modal's wrapped content. Text-input modals (Rename,
/// BulkTag) keep Home/End/j/k for the input; Filter/Notice use j/k for their
/// own cursor; Message has a dedicated handler.
fn modal_scroll_command(modal: &Modal, key: &KeyEvent) -> Option<ModalScroll> {
    if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    if matches!(
        modal,
        Modal::Message { .. } | Modal::TagFilter { .. } | Modal::ShellNotice { .. }
    ) {
        return None;
    }
    let text_input = matches!(modal, Modal::Rename { .. } | Modal::BulkTag { .. });
    match key.code {
        KeyCode::PageUp => Some(ModalScroll::PageUp),
        KeyCode::PageDown => Some(ModalScroll::PageDown),
        KeyCode::Up => Some(ModalScroll::Up),
        KeyCode::Down => Some(ModalScroll::Down),
        KeyCode::Char('k') | KeyCode::Char('K') if !text_input => Some(ModalScroll::Up),
        KeyCode::Char('j') | KeyCode::Char('J') if !text_input => Some(ModalScroll::Down),
        KeyCode::Home | KeyCode::Char('g') if !text_input => Some(ModalScroll::Home),
        KeyCode::End | KeyCode::Char('G') if !text_input => Some(ModalScroll::End),
        _ => None,
    }
}

impl App {
    pub fn new(root: PathBuf) -> Result<Self, AliasError> {
        AppPaths { root: root.clone() }.ensure_directories()?;
        let language = AppPaths { root: root.clone() }
            .load_config()
            .map(|config| Language::from_config_value(&config.runtime.language))
            .unwrap_or(Language::En);
        // A sync interrupted by a crash leaves a journal. Recover it through
        // the shared core helper under the same lock sync uses; never write a
        // second recovery implementation here.
        let journal = root.join("operation.journal");
        // The core predicate distinguishes prepared/committed work from the
        // completed journal a successful sync leaves behind, and surfaces
        // unreadable or unknown states instead of silently skipping them.
        let recovery = match sync::journal_needs_recovery(&journal) {
            Ok(false) => None,
            Ok(true) => match FileLock::acquire(root.join("sync.lock"), Duration::from_secs(2)) {
                Ok(_lock) => Some(
                    SyncCoordinator::new(root.clone())
                        .recover_pending_operations()
                        .map_err(|error| error.to_string()),
                ),
                Err(error) => Some(Err(tr!(language, Key::ErrSyncLockUnavailable, error))),
            },
            Err(error) => Some(Err(tr!(language, Key::ErrCannotInspectJournal, error))),
        };
        let database = Database::open(root.join("aliases.db"))?;
        let snapshot = data::load_snapshot(&database, &root)?;
        let tag_counts = AliasService::new(&database)
            .tag_counts()
            .unwrap_or_default();
        let mut app = Self {
            root,
            database,
            snapshot,
            visible: Vec::new(),
            selected: 0,
            list_offset: 0,
            list_height: 10,
            detail_scroll: 0,
            detail_height: 10,
            preview_height: 10,
            preview_max_scroll: 0,
            preview_rows: 0,
            doctor_height: 10,
            doctor_max_scroll: 0,
            doctor_rows: 0,
            doctor_finding_rows: Vec::new(),
            detail_metrics: ScrollMetrics::default(),
            help_metrics: ScrollMetrics::default(),
            sync_metrics: ScrollMetrics::default(),
            bulk_metrics: ScrollMetrics::default(),
            import_metrics: ScrollMetrics::default(),
            export_metrics: ScrollMetrics::default(),
            filter: FilterState::default(),
            tag_counts,
            selection_mode: false,
            marked: BTreeSet::new(),
            screen: Screen::Browse,
            focus: Focus::List,
            show_detail: false,
            wide_layout: false,
            modal: None,
            status: Status {
                kind: StatusKind::Info,
                text: language.text(Key::Ready).to_string(),
            },
            status_history: Vec::new(),
            message_max_scroll: 0,
            message_page: 0,
            modal_scroll: 0,
            modal_max_scroll: 0,
            modal_page: 0,
            theme: Theme::detect(),
            lang: language,
            should_quit: false,
            dirty: true,
            jobs: Jobs::new(),
            write_seq: 0,
            quit_after_jobs: false,
            sync_origin: None,
            stashed_sync_report: None,
            sync_report_returns: Vec::new(),
            saving: false,
            external_pending: false,
            database_detached: false,
            last_refresh: Instant::now(),
            too_small: false,
            last_external_check: Instant::now(),
            shell_rows: Vec::new(),
            shell_plans: BTreeMap::new(),
            shell_scan: None,
            pending_shell_notices: Vec::new(),
            shell_notices_ignored: Vec::new(),
            suspended: None,
            help_returns: Vec::new(),
            abandoned_read_only: false,
        };
        app.recompute_visible();
        match recovery {
            Some(Ok(())) => app.set_status(
                StatusKind::Warning,
                tr!(language, Key::RecoveredInterruptedSync).to_string(),
            ),
            Some(Err(error)) => app.set_status(
                StatusKind::Error,
                tr!(language, Key::JournalRecoveryFailed, error),
            ),
            None => {}
        }
        Ok(app)
    }

    /// Startup shell-integration pass. Called by [`crate::run`] after the App is
    /// constructed so ordinary tests and embedders are not forced into a wizard.
    /// A brand-new configuration opens the first-run screen; later launches
    /// only scan enabled loaders and newly detected shells in the background.
    pub fn start_shell_startup(&mut self) {
        let paths = AppPaths {
            root: self.root.clone(),
        };
        let config_exists = paths.config_file().exists();
        let config = match paths.load_config() {
            Ok(config) => config,
            Err(error) => {
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::ConfigReadForShellIntegrationFailed, error),
                );
                return;
            }
        };
        let language = Language::from_config_value(&config.runtime.language);
        if language != self.lang {
            self.apply_language(language);
        }
        let enabled = shell_setup::enabled_shells(&config);
        if !config_exists && enabled.is_empty() {
            self.open_shell_setup(SetupOrigin::FirstRun, &[]);
            return;
        }
        if enabled.is_empty() {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::ShellNotConfigured));
        }
        self.start_shell_scan();
    }

    fn start_shell_scan(&mut self) {
        if self.shell_scan.is_some() {
            return;
        }
        let config = match (AppPaths {
            root: self.root.clone(),
        })
        .load_config()
        {
            Ok(config) => config,
            Err(error) => {
                self.set_status(
                    StatusKind::Warning,
                    tr!(self.lang, Key::ShellDetectionSkippedConfig, error),
                );
                return;
            }
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for kind in SUPPORTED_SHELLS {
                let row = detection::detect_shell(&config, &kind);
                if sender.send(row).is_err() {
                    break;
                }
            }
        });
        self.shell_scan = Some(receiver);
    }

    /// Polls the startup detection thread. Called from the event loop; writes
    /// are never blocked because this is a separate read-only worker.
    pub fn poll_shell_scan(&mut self) {
        if let Screen::ShellSetup(state) = &mut self.screen {
            state.poll_detection();
            // Background detection is not a key/resize event. Propagate the
            // setup screen's repaint request or the first-run list stays blank
            // until the user presses a key.
            if state.take_dirty() {
                self.dirty = true;
            }
        }
        let Some(receiver) = self.shell_scan.take() else {
            return;
        };
        let mut rows = Vec::new();
        let mut disconnected = false;
        loop {
            match receiver.try_recv() {
                Ok(row) => rows.push(row),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if !rows.is_empty() {
            self.apply_shell_scan(rows);
        }
        if disconnected {
            self.after_shell_scan();
        } else {
            self.shell_scan = Some(receiver);
        }
    }

    /// Merges detected rows and rebuilds the shared setup plans. Exposed for
    /// deterministic tests; the production path feeds it from the scan thread.
    pub(crate) fn apply_shell_scan(&mut self, rows: Vec<ShellInstallation>) {
        for row in rows {
            if let Some(existing) = self.shell_rows.iter_mut().find(|r| r.kind == row.kind) {
                *existing = row;
            } else {
                self.shell_rows.push(row);
            }
        }
        let config = AppPaths {
            root: self.root.clone(),
        }
        .load_config()
        .unwrap_or_default();
        let paths = AppPaths {
            root: self.root.clone(),
        };
        self.shell_plans = self
            .shell_rows
            .iter()
            .filter_map(|row| {
                shell_setup::plan_shell_setup_with_installation(
                    &config, &paths, &row.kind, row, None, None,
                )
                .ok()
                .map(|plan| (row.kind.clone(), plan))
            })
            .collect();
        self.refresh_editor_shell_states();
        self.dirty = true;
    }

    fn after_shell_scan(&mut self) {
        let paths = AppPaths {
            root: self.root.clone(),
        };
        let config = paths.load_config().unwrap_or_default();
        let enabled = shell_setup::enabled_shells(&config);
        let mut notices = Vec::new();
        for kind in &enabled {
            let invalid = self
                .shell_plans
                .get(kind)
                .map(|plan| !plan.detected || !plan.loader_status.is_installed())
                .unwrap_or(true);
            if invalid && !self.shell_notice_ignored(kind) {
                notices.push(ShellNotice {
                    kind: ShellNoticeKind::InvalidEnabled,
                    shell: kind.clone(),
                });
            }
        }
        for row in &self.shell_rows {
            if row.detected
                && !row.wsl
                && !enabled.contains(&row.kind)
                && !shell_setup::shell_prompt_dismissed(&config, row)
                && !self.shell_notice_ignored(&row.kind)
            {
                notices.push(ShellNotice {
                    kind: ShellNoticeKind::NewlyDetected,
                    shell: row.kind.clone(),
                });
            }
        }
        if !notices.is_empty() {
            self.pending_shell_notices = notices;
            self.maybe_show_shell_notice();
        } else if enabled.is_empty() {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::ShellNotConfigured));
        }
    }

    fn shell_notice_ignored(&self, kind: &ShellKind) -> bool {
        self.shell_notices_ignored.contains(kind)
    }

    fn maybe_show_shell_notice(&mut self) {
        if self.pending_shell_notices.is_empty()
            || self.modal.is_some()
            || self.jobs.is_busy()
            || !matches!(self.screen, Screen::Browse)
        {
            return;
        }
        let notices = std::mem::take(&mut self.pending_shell_notices);
        self.modal = Some(Modal::ShellNotice { notices, cursor: 0 });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn open_shell_setup(&mut self, origin: SetupOrigin, checked: &[ShellKind]) -> bool {
        if matches!(self.screen, Screen::ShellSetup(_)) {
            return true;
        }
        if self.jobs.is_busy() {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::JobRunningBeforeWrite),
            );
            return false;
        }
        let paths = AppPaths {
            root: self.root.clone(),
        };
        match SetupApp::new_with_origin(paths, origin, checked) {
            Ok(state) => {
                let language = state.lang;
                if language != self.lang {
                    self.apply_language(language);
                }
                let previous = std::mem::replace(&mut self.screen, Screen::Browse);
                self.suspended = Some(Box::new(previous));
                self.screen = Screen::ShellSetup(Box::new(state));
                self.dirty = true;
                true
            }
            Err(error) => {
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::ShellSetupOpenFailed, error),
                );
                false
            }
        }
    }

    fn handle_shell_setup_key(&mut self, key: KeyEvent) {
        let jobs_busy = self.jobs.is_busy();
        let finished = match &mut self.screen {
            Screen::ShellSetup(state) => {
                state.set_jobs_busy(jobs_busy);
                state.handle_key(key);
                state.poll_detection();
                state.is_quit()
            }
            _ => return,
        };
        if !finished {
            self.dirty = true;
            return;
        }
        let (origin, success, attempted, failed, summary) = match &self.screen {
            Screen::ShellSetup(state) => (
                state.origin(),
                state.has_success(),
                state.attempted_apply(),
                state.has_failures(),
                state.summary_text(),
            ),
            _ => (SetupOrigin::Doctor, false, false, false, String::new()),
        };
        self.close_shell_setup();
        match origin {
            SetupOrigin::FirstRun if success && !failed => self.set_status(
                StatusKind::Success,
                tr!(self.lang, Key::ShellReady, summary),
            ),
            SetupOrigin::FirstRun if success => self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::ShellPartiallyUpdated, summary),
            ),
            SetupOrigin::FirstRun if attempted => self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::ShellSetupDidNotComplete, summary),
            ),
            SetupOrigin::FirstRun => {
                // Skipping is a real choice: persist an empty enabled list so
                // the full wizard is not shown on every launch. A configuration
                // that already existed is never modified.
                match self.persist_first_run_skip() {
                    Ok(()) => {
                        self.set_status(StatusKind::Warning, tr!(self.lang, Key::ShellSkipped))
                    }
                    Err(error) => self.set_status(
                        StatusKind::Error,
                        tr!(self.lang, Key::ShellSkippedConfigSaveFailed, error),
                    ),
                }
            }
            SetupOrigin::Preflight if success && !failed => self.set_status(
                StatusKind::Success,
                tr!(self.lang, Key::ShellUpdatedSaveAgain),
            ),
            SetupOrigin::Preflight if success => self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::ShellSomeUpdatedFailed, summary),
            ),
            SetupOrigin::Preflight if attempted => self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::ShellSetupDidNotCompleteDraftKept, summary),
            ),
            SetupOrigin::Preflight => self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::ShellSetupClosedDraftKept),
            ),
            SetupOrigin::Settings | SetupOrigin::Repair => {
                if success && !failed {
                    self.set_status(
                        StatusKind::Success,
                        tr!(self.lang, Key::ShellIntegrationUpdated),
                    );
                } else if attempted {
                    self.set_status(
                        StatusKind::Warning,
                        tr!(self.lang, Key::ShellIntegrationFinishedWithErrors, summary),
                    );
                } else {
                    self.set_status(
                        StatusKind::Info,
                        tr!(self.lang, Key::ShellIntegrationClosed),
                    );
                }
            }
            SetupOrigin::Doctor => {}
        }
        self.maybe_show_shell_notice();
    }

    /// Skip persistence shared by `q`/Esc and Ctrl+C on the first-run wizard.
    /// Writes an empty `shells.enabled` only when no configuration exists yet.
    fn persist_first_run_skip(&self) -> Result<(), AliasError> {
        let paths = AppPaths {
            root: self.root.clone(),
        };
        // A non-file at the config path (for example a directory) is not a
        // usable existing configuration, so attempt the write and surface the
        // failure instead of silently reporting a successful skip.
        if !paths.config_file().is_file() {
            shell_setup::set_enabled_shells(&paths, &[])?;
        }
        Ok(())
    }

    /// Ctrl+C quits immediately (no screen key handler runs), so persist the
    /// first-run skip best-effort when the wizard was not applied.
    fn persist_first_run_skip_on_ctrl_c(&self) {
        if let Screen::ShellSetup(state) = &self.screen {
            if state.origin() == SetupOrigin::FirstRun && !state.attempted_apply() {
                let _ = self.persist_first_run_skip();
            }
        }
    }

    fn close_shell_setup(&mut self) {
        if let Screen::ShellSetup(state) = &self.screen {
            self.shell_rows = state.installations().to_vec();
            self.shell_plans = state
                .installations()
                .iter()
                .zip(state.setup_plans().iter())
                .filter_map(|(row, plan)| plan.clone().map(|plan| (row.kind.clone(), plan)))
                .collect();
        }
        self.screen = self
            .suspended
            .take()
            .map(|screen| *screen)
            .unwrap_or(Screen::Browse);
        self.refresh_editor_shell_states();
        self.dirty = true;
    }

    /// Display-only shell readiness for the editor's shell checkboxes.
    pub fn shell_choice_states(&self) -> BTreeMap<ShellKind, ShellChoiceState> {
        let paths = AppPaths {
            root: self.root.clone(),
        };
        let config = paths.load_config().unwrap_or_default();
        let enabled = shell_setup::enabled_shells(&config);
        SUPPORTED_SHELLS
            .iter()
            .map(|kind| {
                let row = self.shell_rows.iter().find(|row| &row.kind == kind);
                let state = if row.is_some_and(|row| row.wsl) {
                    ShellChoiceState::Wsl
                } else if row.is_some_and(|row| !row.detected) {
                    ShellChoiceState::NotInstalled
                } else if enabled.contains(kind) {
                    // Probe the loader live: an external CLI/GUI enable or
                    // repair since startup must not leave a stale
                    // "loader invalid" label in the editor.
                    let installed =
                        integration::loader_status_with_config(&config, &paths, kind.as_str())
                            .map(|outcome| outcome.installed)
                            .unwrap_or(false);
                    if installed {
                        ShellChoiceState::Enabled
                    } else {
                        ShellChoiceState::LoaderInvalid
                    }
                } else {
                    ShellChoiceState::Disabled
                };
                (kind.clone(), state)
            })
            .collect()
    }

    fn refresh_editor_shell_states(&mut self) {
        let states = self.shell_choice_states();
        if let Screen::Editor(editor) = &mut self.screen {
            editor.shell_choice_states = states;
        }
    }

    pub fn selected_alias(&self) -> Option<&AliasRecord> {
        self.visible
            .get(self.selected)
            .and_then(|index| self.snapshot.aliases.get(*index))
    }

    pub fn selected_alias_cloned(&self) -> Option<AliasRecord> {
        self.selected_alias().cloned()
    }

    pub fn set_status(&mut self, kind: StatusKind, message: impl Into<String>) {
        let status = Status {
            kind,
            text: message.into(),
        };
        if matches!(kind, StatusKind::Warning | StatusKind::Error) {
            let duplicate = self
                .status_history
                .last()
                .is_some_and(|last| last.kind == status.kind && last.text == status.text);
            if !duplicate {
                self.status_history.push(status.clone());
                if self.status_history.len() > STATUS_HISTORY_LIMIT {
                    let excess = self.status_history.len() - STATUS_HISTORY_LIMIT;
                    self.status_history.drain(..excess);
                }
            }
        }
        self.status = status;
        self.dirty = true;
    }

    pub fn busy_label(&self) -> Option<String> {
        self.jobs.running().map(|kind| kind.label_in(self.lang))
    }

    fn recompute_visible(&mut self) {
        let query = SearchQuery {
            query: self.filter.input.value().to_string(),
            fuzzy: self.filter.fuzzy,
            field: self.filter.field,
            limit: 0,
            sort: self.filter.sort,
            descending: self.filter.descending,
            tag_filter: self.filter.tags.clone(),
        };
        let positions: BTreeMap<uuid::Uuid, usize> = self
            .snapshot
            .aliases
            .iter()
            .enumerate()
            .map(|(index, alias)| (alias.id, index))
            .collect();
        self.visible = search(&self.snapshot.aliases, &query)
            .into_iter()
            .filter_map(|result| positions.get(&result.alias.id).copied())
            .collect();
        self.selected = if self.visible.is_empty() {
            0
        } else {
            self.selected.min(self.visible.len() - 1)
        };
    }

    /// Refreshes the display-only tag counts from the shared core API and drops
    /// marks whose records disappeared from the latest snapshot.
    fn refresh_tag_counts_and_prune_marks(&mut self) {
        self.tag_counts = AliasService::new(&self.database)
            .tag_counts()
            .unwrap_or_default();
        let known: BTreeSet<Uuid> = self.snapshot.aliases.iter().map(|alias| alias.id).collect();
        self.marked.retain(|id| known.contains(id));
    }

    pub fn reload(&mut self) -> bool {
        let selected_id = self.selected_alias().map(|alias| alias.id);
        match data::load_snapshot(&self.database, &self.root) {
            Ok(snapshot) => {
                self.snapshot = snapshot;
                self.external_pending = false;
                self.last_refresh = Instant::now();
                self.refresh_tag_counts_and_prune_marks();
                self.recompute_visible();
                if let Some(id) = selected_id {
                    if let Some(position) = self
                        .visible
                        .iter()
                        .position(|index| self.snapshot.aliases[*index].id == id)
                    {
                        self.selected = position;
                    }
                }
                self.dirty = true;
                true
            }
            Err(error) => {
                self.set_status(StatusKind::Error, tr!(self.lang, Key::RefreshFailed, error));
                false
            }
        }
    }

    /// Re-reads `runtime.language` from the shared configuration. Returns true
    /// when the TUI language changed; callers repaint and report the change.
    fn reload_language_from_config(&mut self) -> bool {
        let Ok(config) = (AppPaths {
            root: self.root.clone(),
        })
        .load_config() else {
            return false;
        };
        let language = Language::from_config_value(&config.runtime.language);
        if language == self.lang {
            return false;
        }
        self.apply_language(language);
        true
    }

    fn apply_language(&mut self, language: Language) {
        self.lang = language;
        self.sync_language_to_states();
        // Replace any status text that may still be in the previous language
        // with a localized Ready line; callers that have an action-specific
        // status (language saved, refresh result, ...) overwrite it immediately
        // afterwards.
        self.status = Status {
            kind: StatusKind::Info,
            text: language.text(Key::Ready).to_string(),
        };
        if let Screen::Help(state) = &mut self.screen {
            state.title = tr!(language, Key::HelpTitle).to_string();
            state.lines = help_lines_in(language);
            state.scroll = 0;
        }
        self.dirty = true;
    }

    fn sync_language_to_states(&mut self) {
        let language = self.lang;
        if let Some(screen) = &mut self.suspended {
            Self::apply_language_to_screen(screen, language);
        }
        for screen in &mut self.sync_report_returns {
            Self::apply_language_to_screen(screen, language);
        }
        for screen in &mut self.help_returns {
            Self::apply_language_to_screen(screen, language);
        }
        Self::apply_language_to_screen(&mut self.screen, language);
    }

    fn apply_language_to_screen(screen: &mut Screen, language: Language) {
        match screen {
            Screen::Settings(state) => state.set_language(language),
            Screen::Uninstall(state) => state.set_language(language),
            Screen::Import(state) => state.lang = language,
            Screen::Export(state) => state.lang = language,
            Screen::ShellSetup(state) => state.set_language(language),
            Screen::Help(state) => {
                state.title = tr!(language, Key::HelpTitle).to_string();
                state.lines = help_lines_in(language);
            }
            _ => {}
        }
    }

    /// Persists a language code to the shared `config.toml` through core
    /// validation, preserving every other field and unknown top-level key.
    fn persist_language(&self, code: &str) -> Result<Language, String> {
        let normalized = match code.trim() {
            "en" => "en",
            "zh" => "zh",
            other => return Err(tr!(self.lang, Key::UnsupportedLanguage, other)),
        };
        let paths = AppPaths {
            root: self.root.clone(),
        };
        let mut config = paths.load_config().map_err(|error| error.to_string())?;
        config.runtime.language = normalized.to_owned();
        config.validate().map_err(|error| error.to_string())?;
        config.save(&paths).map_err(|error| error.to_string())?;
        Ok(Language::from_config_value(normalized))
    }

    /// The Browse `L` shortcut: switch between en and zh immediately, repaint
    /// and persist the shared mode. A failed write leaves the old language.
    fn toggle_language(&mut self) {
        let next = self.lang.other();
        match self.persist_language(next.code()) {
            Ok(language) => {
                self.apply_language(language);
                let message = tr!(
                    self.lang,
                    Key::LanguageSetStatus,
                    self.lang.code(),
                    self.lang.native_name()
                );
                self.set_status(StatusKind::Info, message);
            }
            Err(error) => {
                let message = tr!(self.lang, Key::LanguageSaveFailed, error);
                self.set_status(StatusKind::Error, message);
            }
        }
    }

    /// Applies a worker-built snapshot and tag counts on the UI thread. Used
    /// by background writes and external-change refreshes so the event loop
    /// never waits on DB/disk reads.
    fn apply_snapshot_bundle(&mut self, bundle: data::SnapshotBundle) {
        let selected_id = self.selected_alias().map(|alias| alias.id);
        self.snapshot = bundle.snapshot;
        self.tag_counts = bundle.tag_counts;
        self.external_pending = false;
        self.last_refresh = Instant::now();
        let known: BTreeSet<Uuid> = self.snapshot.aliases.iter().map(|alias| alias.id).collect();
        self.marked.retain(|id| known.contains(id));
        self.recompute_visible();
        if let Some(id) = selected_id {
            if let Some(position) = self
                .visible
                .iter()
                .position(|index| self.snapshot.aliases[*index].id == id)
            {
                self.selected = position;
            }
        }
        self.dirty = true;
    }

    /// Re-reads the database on demand and reports whether another front end
    /// changed it since the last snapshot. Also picks up an external
    /// `runtime.language` change from `config.toml`.
    pub fn manual_refresh(&mut self) {
        let before = self.snapshot.fingerprint.clone();
        let language_changed = self.reload_language_from_config();
        if !self.reload() {
            return;
        }
        let external = before != self.snapshot.fingerprint;
        if language_changed {
            let code = self.lang.code();
            let name = self.lang.native_name();
            let message = if external {
                tr!(self.lang, Key::RefreshedExternalWithLanguage, code, name)
            } else {
                tr!(self.lang, Key::RefreshedLanguageOnly, code, name)
            };
            self.set_status(StatusKind::Info, message);
        } else if !external {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::RefreshedNoExternal));
        } else {
            self.set_status(
                StatusKind::Info,
                tr!(self.lang, Key::RefreshedExternalApplied),
            );
        }
    }

    /// Detects writes from the CLI/GUI. The editor keeps its draft, but the
    /// revision check will refuse a silent overwrite on save.
    pub fn poll_external_changes(&mut self) {
        if self.jobs.is_busy() || self.last_external_check.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_external_check = Instant::now();
        let Ok(fingerprint) = data::disk_fingerprint(&self.database) else {
            return;
        };
        if fingerprint == self.snapshot.fingerprint {
            return;
        }
        // The cheap fingerprint check runs first; the full snapshot/disk read
        // runs on a worker and is applied in `apply_job_outcome`.
        self.jobs
            .start_with_lang(JobKind::ExternalRefresh, self.root.clone(), self.lang);
    }

    /// A terminal resize only needs a redraw; layout is recomputed from the
    /// new frame area, including the too-small guard. Focus is reconciled
    /// against the new layout during the next render and immediately for the
    /// last known layout.
    pub fn on_resize(&mut self) {
        self.reconcile_focus(self.wide_layout);
        self.dirty = true;
    }

    /// Keeps `focus`/`show_detail` consistent with the active layout: the
    /// detail pane is always visible in the wide two-pane layout, while a
    /// narrow frame only has a focused detail when `show_detail` is set.
    pub fn reconcile_focus(&mut self, wide: bool) {
        let before = (self.focus, self.show_detail);
        if wide {
            // Wide layout renders the detail pane unconditionally; single-pane
            // "detail open" state must not leak back into a later narrow frame.
            self.show_detail = false;
        } else if self.show_detail {
            self.focus = Focus::Detail;
        } else {
            self.focus = Focus::List;
        }
        if (self.focus, self.show_detail) != before {
            self.dirty = true;
        }
    }

    /// True when `!`/`m` must stay with the current context instead of
    /// opening the status-message view: active text inputs (filter, editor,
    /// settings, import/export paths, shell setup path), selection mode, and
    /// modal dialogs (handled before this shortcut anyway).
    fn status_shortcut_blocked(&self) -> bool {
        if self.filter.active || self.selection_mode || self.modal.is_some() {
            return true;
        }
        match &self.screen {
            Screen::Editor(editor) => editor.field.is_text() || editor.list_input.is_some(),
            Screen::Settings(state) => state.field.is_text(),
            Screen::Import(state) => state.phase == ImportPhase::Input,
            Screen::Export(state) => state.phase == ExportPhase::Input,
            Screen::ShellSetup(state) => state.accepts_text_input(),
            _ => false,
        }
    }

    /// True while a text field owns printable keys on the active screen.
    /// Frozen/busy input phases are excluded because they no longer accept
    /// text, so global shortcuts such as the busy-job quit ladder still work.
    fn text_input_active(&self) -> bool {
        if self.filter.active {
            return true;
        }
        match &self.screen {
            Screen::Editor(editor) => editor.field.is_text() || editor.list_input.is_some(),
            Screen::Settings(state) => state.field.is_text(),
            Screen::Import(state) => state.phase == ImportPhase::Input && !state.busy,
            Screen::Export(state) => state.phase == ExportPhase::Input && !state.busy,
            Screen::ShellSetup(state) => state.accepts_text_input(),
            _ => false,
        }
    }

    /// True when `?` belongs to the current context instead of opening Help:
    /// active text inputs, modals, and the editor screen (whose fields and
    /// list sub-inputs own their keys). On every other screen `?` opens Help
    /// and Esc returns to it unchanged.
    fn help_shortcut_blocked(&self) -> bool {
        if self.modal.is_some() {
            return true;
        }
        match &self.screen {
            Screen::Editor(editor) => {
                editor.saving || editor.field.is_text() || editor.list_input.is_some()
            }
            _ => self.text_input_active(),
        }
    }

    fn open_status_messages(&mut self) {
        if let Screen::ShellSetup(state) = &self.screen {
            // The embedded setup owns its visible status; never show the old
            // App status/history behind it. Preserve multi-line Result
            // summaries as separate message rows.
            let mut lines: Vec<String> = state
                .status_text()
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| format!("[info] {}", text::one_line(line)))
                .collect();
            if lines.is_empty() {
                lines.push("[info]".to_string());
            }
            self.modal = Some(Modal::Message {
                title: tr!(self.lang, Key::StatusHistoryTitle).to_string(),
                lines,
                scroll: 0,
            });
            self.modal_scroll = 0;
            self.dirty = true;
            return;
        }
        let mut lines: Vec<String> = Vec::new();
        let mut push = |kind: StatusKind, text: &str| {
            let prefix = match kind {
                StatusKind::Info => "[info]",
                StatusKind::Success => "[ok]",
                StatusKind::Warning => "[warn]",
                StatusKind::Error => "[error]",
            };
            let line = format!("{prefix} {}", text::one_line(text));
            if lines.last() != Some(&line) {
                lines.push(line);
            }
        };
        push(self.status.kind, &self.status.text);
        for status in self.status_history.iter().rev().take(8) {
            push(status.kind, &status.text);
        }
        self.modal = Some(Modal::Message {
            title: tr!(self.lang, Key::StatusHistoryTitle).to_string(),
            lines,
            scroll: 0,
        });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if !is_actionable(&key) {
            return;
        }
        if self.too_small {
            let plain_q = !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT)
                && matches!(key.code, KeyCode::Char('q'));
            if is_ctrl(&key, 'c') || plain_q {
                if is_ctrl(&key, 'c') {
                    self.persist_first_run_skip_on_ctrl_c();
                }
                // Read-only work may be abandoned; a write job must finish.
                match self.jobs.running() {
                    Some(kind) if kind.is_write() => self.quit_after_jobs = true,
                    _ => self.should_quit = true,
                }
            }
            return;
        }
        // Any key while a confirmed quit is waiting for a write job cancels
        // that pending quit first, so a new editor/modal/selection can never
        // be discarded silently when the job completes.
        if self.quit_after_jobs {
            self.quit_after_jobs = false;
            self.set_status(StatusKind::Info, tr!(self.lang, Key::QuitCancelled));
        }
        if is_ctrl(&key, 'c') {
            // Ctrl+C bypasses the screen key handler, so persist the first-run
            // skip here as well; otherwise the full wizard would reappear on
            // the next launch.
            self.persist_first_run_skip_on_ctrl_c();
            self.request_quit();
            return;
        }
        if self.modal.is_some() {
            let modal = self.modal.take().expect("checked above");
            self.handle_modal(modal, key);
            if self.modal.is_none() {
                self.modal_scroll = 0;
            }
            return;
        }
        // F6 opens a sync report that arrived while the user was on another
        // screen, keeping that screen to restore on Esc.
        if key.modifiers.is_empty() && key.code == KeyCode::F(6) {
            // Never suspend an editor that owns an in-flight save behind a
            // report screen: its result must apply to that editor.
            if matches!(&self.screen, Screen::Editor(editor) if editor.saving) {
                return;
            }
            if let Some(report) = self.stashed_sync_report.take() {
                let previous = std::mem::replace(&mut self.screen, Screen::SyncReport(report));
                self.sync_report_returns.push(previous);
                self.dirty = true;
            }
            return;
        }
        // A running job must stay exit-safe even on screens that otherwise
        // consume `q` (Import busy, Export busy, ...). Outside text inputs a
        // bare `q` goes through the shared quit ladder: unsaved drafts first,
        // then read-only result discard vs write-job wait confirmation.
        if self.jobs.is_busy()
            && self.modal.is_none()
            && !matches!(self.screen, Screen::ShellSetup(_))
            && !self.text_input_active()
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Char('q'))
        {
            self.request_quit();
            return;
        }
        // `!` and `m` open the full status/history view outside text fields;
        // long errors truncated in the footer stay retrievable.
        if !self.status_shortcut_blocked()
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Char('!') | KeyCode::Char('m'))
        {
            self.open_status_messages();
            return;
        }
        // `?` opens Help from every non-text-input screen and remembers the
        // originating screen so Esc returns to it with its state preserved.
        // Text inputs (including modal text fields) keep `?` as a character.
        if !self.help_shortcut_blocked()
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Char('?'))
        {
            self.open_help();
            return;
        }
        match &mut self.screen {
            Screen::Browse => self.handle_browser_key(key),
            Screen::Editor(_) => {
                // While a background save owns the draft, ignore edits so the
                // result is applied at a safe point and no typing is lost.
                let saving_now = matches!(&self.screen, Screen::Editor(editor) if editor.saving);
                if saving_now {
                    if is_ctrl(&key, 's') {
                        self.set_status(
                            StatusKind::Warning,
                            tr!(self.lang, Key::SaveAlreadyInProgress),
                        );
                    }
                    return;
                }
                let (outcome, dirty) = if let Screen::Editor(editor) = &mut self.screen {
                    (editor.handle_key(key), editor.is_dirty())
                } else {
                    unreachable!()
                };
                self.dirty = true;
                match outcome {
                    EditorOutcome::Dirty | EditorOutcome::None => {}
                    EditorOutcome::SaveRequested => self.save_editor(),
                    EditorOutcome::CancelRequested => {
                        if dirty {
                            self.modal = Some(Modal::ConfirmDiscard);
                            self.modal_scroll = 0;
                        } else {
                            self.screen = Screen::Browse;
                        }
                    }
                }
            }
            Screen::Preview(_) => self.handle_preview_key(key),
            Screen::Doctor(_) => self.handle_doctor_key(key),
            Screen::Help(_) => self.handle_scroll_key(key),
            Screen::SyncReport(_) => self.handle_sync_report_key(key),
            Screen::BulkResult(_) => self.handle_bulk_result_key(key),
            Screen::Import(_) => self.handle_import_key(key),
            Screen::Export(_) => self.handle_export_key(key),
            Screen::Settings(_) => self.handle_settings_key(key),
            Screen::Uninstall(_) => self.handle_uninstall_key(key),
            Screen::ShellSetup(_) => self.handle_shell_setup_key(key),
        }
    }

    /// Routes a bracketed-paste payload to the active text input. Paste is
    /// never interpreted as a key sequence: CR/LF/tab collapse to spaces and
    /// no submission, confirmation, or shortcut can be triggered by pasted
    /// content. Non-text screens/modals ignore it.
    pub fn handle_paste(&mut self, text: String) {
        if self.too_small || text.is_empty() {
            return;
        }
        if self.quit_after_jobs {
            self.quit_after_jobs = false;
            self.set_status(StatusKind::Info, tr!(self.lang, Key::QuitCancelled));
        }
        let sanitized = text::one_line(&text);
        if let Some(mut modal) = self.modal.take() {
            match &mut modal {
                Modal::Rename {
                    alias,
                    input,
                    error,
                } => {
                    input.insert_str(&sanitized);
                    self.modal_scroll = 0;
                    *error = self.rename_error(alias, input.value());
                    self.dirty = true;
                }
                Modal::BulkTag { input, .. } => {
                    input.insert_str(&sanitized);
                    self.modal_scroll = 0;
                    self.dirty = true;
                }
                _ => {}
            }
            self.modal = Some(modal);
            return;
        }
        // A background save owns the editor draft: freeze paste (including
        // list sub-inputs) just like key input so nothing is silently lost
        // when the save completes or conflicts.
        if matches!(&self.screen, Screen::Editor(editor) if editor.saving) {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::SaveAlreadyInProgress),
            );
            return;
        }
        match &mut self.screen {
            Screen::Browse => {
                if self.filter.active {
                    self.filter.input.insert_str(&sanitized);
                    self.recompute_visible();
                    self.dirty = true;
                }
            }
            Screen::Editor(editor) => {
                if editor.handle_paste(&sanitized) {
                    self.dirty = true;
                }
            }
            Screen::Import(state) if state.phase == ImportPhase::Input && !state.busy => {
                state.path_input.insert_str(&sanitized);
                state.error = None;
                self.dirty = true;
            }
            Screen::Export(state) if state.phase == ExportPhase::Input && !state.busy => {
                state.path_input.insert_str(&sanitized);
                state.error = None;
                self.dirty = true;
            }
            Screen::Settings(state) => {
                if state.handle_paste(&sanitized) {
                    self.dirty = true;
                }
            }
            Screen::ShellSetup(state) => {
                if state.handle_paste(&sanitized) {
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn request_quit(&mut self) {
        let unsaved = self.has_unsaved_draft();
        if unsaved {
            self.modal = Some(Modal::ConfirmQuit);
            self.modal_scroll = 0;
            self.dirty = true;
            return;
        }
        if let Some((job, read_only)) = self.running_job_summary() {
            self.open_busy_quit_modal(job, read_only);
        } else {
            self.should_quit = true;
        }
    }

    /// True when the active screen or a screen suspended behind a stashed
    /// sync report / shell setup panel has unsaved editor or settings changes.
    fn has_unsaved_draft(&self) -> bool {
        fn dirty(screen: &Screen) -> bool {
            match screen {
                Screen::Editor(editor) => editor.is_dirty(),
                Screen::Settings(settings) => settings.is_dirty(),
                _ => false,
            }
        }
        dirty(&self.screen)
            || self.help_returns.iter().any(dirty)
            || self.sync_report_returns.iter().any(dirty)
            || self.suspended.as_deref().is_some_and(dirty)
    }

    /// Clears `saving` on an editor suspended behind a report or setup screen
    /// so it never returns as a permanently frozen editor.
    fn clear_suspended_editor_saving(&mut self) {
        for screen in &mut self.sync_report_returns {
            if let Screen::Editor(editor) = screen {
                editor.saving = false;
            }
        }
        if let Some(screen) = &mut self.suspended {
            if let Screen::Editor(editor) = screen.as_mut() {
                editor.saving = false;
            }
        }
    }

    /// Returns the editor that owns the in-flight save (restoring it from a
    /// suspended sync-report screen if needed) with `saving` cleared.
    fn editor_for_save_result(&mut self) -> Option<&mut Editor> {
        self.clear_suspended_editor_saving();
        if matches!(self.screen, Screen::Editor(_)) {
            let Screen::Editor(editor) = &mut self.screen else {
                unreachable!()
            };
            return Some(editor);
        }
        if let Some(index) = self
            .sync_report_returns
            .iter()
            .rposition(|screen| matches!(screen, Screen::Editor(_)))
        {
            let screen = self.sync_report_returns.remove(index);
            // The editor owning the save is restored in front; outer report
            // frames stacked around it are dropped so no stale branch stays.
            self.sync_report_returns.clear();
            self.screen = screen;
            if let Screen::Editor(editor) = &mut self.screen {
                return Some(editor);
            }
        }
        None
    }

    /// Marks the running read-only job as abandoned so its late result is
    /// discarded instead of popping a result over the current screen.
    fn abandon_read_only_job(&mut self) -> bool {
        let abandon = self
            .jobs
            .running()
            .is_some_and(|kind| matches!(kind, JobKind::ImportPreview { .. } | JobKind::Doctor));
        if abandon {
            self.abandoned_read_only = true;
        }
        abandon
    }

    /// Current job label and whether it is read-only (safe to abandon).
    fn running_job_summary(&self) -> Option<(String, bool)> {
        self.jobs
            .running()
            .map(|kind| (kind.label_in(self.lang), !kind.is_write()))
    }

    fn open_busy_quit_modal(&mut self, job: String, read_only: bool) {
        self.modal = Some(Modal::ConfirmQuitBusy { job, read_only });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    /// True when a sync report arrived while the user was on another screen
    /// and can be opened with F6.
    pub fn has_stashed_sync_report(&self) -> bool {
        self.stashed_sync_report.is_some()
    }

    #[cfg(test)]
    pub(crate) fn set_sync_origin_current_for_test(&mut self) {
        self.sync_origin = Some(screen_token(&self.screen));
    }

    fn move_selection(&mut self, delta: i64) {
        if self.visible.is_empty() {
            self.selected = 0;
            return;
        }
        let next = self.selected as i64 + delta;
        self.selected = next.clamp(0, self.visible.len() as i64 - 1) as usize;
        self.detail_scroll = 0;
        self.dirty = true;
    }

    fn page(&mut self, pages: i64) {
        let step = self.list_height.max(1) as i64 * pages;
        self.move_selection(step);
    }

    fn handle_browser_key(&mut self, key: KeyEvent) {
        if self.filter.active {
            match key.code {
                KeyCode::Enter => {
                    self.filter.active = false;
                    self.recompute_visible();
                    self.dirty = true;
                    return;
                }
                KeyCode::Esc => {
                    self.filter.active = false;
                    self.clear_filters();
                    return;
                }
                KeyCode::Up if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.move_selection(-1);
                    return;
                }
                KeyCode::Down if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.move_selection(1);
                    return;
                }
                _ => {
                    // Ctrl+W/U/K/A/E and Ctrl+Left/Right are handled by the
                    // text input; Ctrl+C is intercepted globally before this.
                    let changed = self.filter.input.handle_key(key);
                    if changed {
                        self.recompute_visible();
                    }
                    self.dirty = true;
                    return;
                }
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return;
        }
        if self.selection_mode {
            self.handle_selection_key(key);
            return;
        }
        if self.focus == Focus::Detail && !self.wide_layout && !self.show_detail {
            // A resize can leave Detail focus without a visible detail pane;
            // fall back to the list so navigation keeps working.
            self.focus = Focus::List;
        }
        if self.focus == Focus::Detail {
            let max = self.detail_metrics.max_scroll;
            let page = self.detail_metrics.height.max(1) as u16;
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.detail_scroll = self.detail_scroll.saturating_add(1).min(max);
                    self.dirty = true;
                    return;
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1).min(max);
                    self.dirty = true;
                    return;
                }
                KeyCode::PageDown => {
                    self.detail_scroll = self.detail_scroll.saturating_add(page).min(max);
                    self.dirty = true;
                    return;
                }
                KeyCode::PageUp => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(page).min(max);
                    self.dirty = true;
                    return;
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    self.detail_scroll = 0;
                    self.dirty = true;
                    return;
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.detail_scroll = max;
                    self.dirty = true;
                    return;
                }
                KeyCode::Esc => {
                    self.focus = Focus::List;
                    self.show_detail = false;
                    // A single Esc from detail focus both returns to the list
                    // and clears any applied filters.
                    if self.has_applied_filters() {
                        self.clear_filters();
                    } else {
                        self.dirty = true;
                    }
                    return;
                }
                KeyCode::Enter | KeyCode::Tab | KeyCode::BackTab => {
                    self.focus = Focus::List;
                    self.show_detail = false;
                    self.dirty = true;
                    return;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('L') => self.toggle_language(),
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::PageDown => self.page(1),
            KeyCode::PageUp => self.page(-1),
            KeyCode::Home | KeyCode::Char('g') => self.move_selection(-(self.visible.len() as i64)),
            KeyCode::End | KeyCode::Char('G') => self.move_selection(self.visible.len() as i64),
            KeyCode::Char('/') => {
                self.filter.active = true;
                self.dirty = true;
            }
            KeyCode::Char('n') => {
                self.screen = Screen::Editor(Box::new(Editor::new(None)));
                self.refresh_editor_shell_states();
                self.dirty = true;
            }
            KeyCode::Char('e') => self.edit_selected(),
            KeyCode::Char('r') => self.open_rename(),
            KeyCode::Char('p') => self.open_preview(),
            KeyCode::Char('d') => self.open_delete(),
            KeyCode::Char('s') => self.start_sync(),
            KeyCode::Char('D') => self.start_doctor(),
            KeyCode::Char('R') => self.manual_refresh(),
            KeyCode::Char('I') => self.open_import(),
            KeyCode::Char('X') => self.open_export(),
            KeyCode::Char('S') => self.open_settings(),
            KeyCode::Char('U') => self.open_uninstall(),
            KeyCode::Char('?') => self.open_help(),
            KeyCode::Char('t') => self.open_tag_filter(),
            KeyCode::Char('o') => self.cycle_sort(false),
            KeyCode::Char('O') => self.toggle_descending(),
            KeyCode::Char('F') => self.toggle_fuzzy(),
            KeyCode::Char('v') => self.enter_selection_mode(),
            KeyCode::Char(' ') => self.toggle_selected_enabled(),
            KeyCode::Tab | KeyCode::BackTab => {
                if self.wide_layout || self.show_detail {
                    self.focus = match self.focus {
                        Focus::List => Focus::Detail,
                        Focus::Detail => Focus::List,
                    };
                    if !self.wide_layout && self.focus == Focus::List {
                        self.show_detail = false;
                    }
                } else {
                    // Narrow layout: there is no second pane to focus, so Tab
                    // opens the detail view and focuses it (same as Enter).
                    self.show_detail = true;
                    self.focus = Focus::Detail;
                }
                self.dirty = true;
            }
            KeyCode::Enter => {
                if self.wide_layout {
                    self.focus = Focus::Detail;
                } else {
                    self.show_detail = true;
                    self.focus = Focus::Detail;
                }
                self.dirty = true;
            }
            KeyCode::Esc if self.show_detail => {
                self.show_detail = false;
                self.focus = Focus::List;
                self.dirty = true;
            }
            KeyCode::Esc if self.has_applied_filters() => {
                self.clear_filters();
            }
            _ => {}
        }
    }

    pub fn has_applied_filters(&self) -> bool {
        !self.filter.input.is_empty()
            || !self.filter.tags.is_empty()
            || self.filter.fuzzy
            || self.filter.descending
            || self.filter.sort != SortField::Name
    }

    pub fn clear_filters(&mut self) {
        self.filter = FilterState::default();
        self.selected = 0;
        self.list_offset = 0;
        self.recompute_visible();
        self.set_status(StatusKind::Info, tr!(self.lang, Key::FiltersCleared));
    }

    fn enter_selection_mode(&mut self) {
        self.selection_mode = true;
        self.marked.clear();
        self.focus = Focus::List;
        if !self.wide_layout {
            self.show_detail = false;
        }
        self.set_status(StatusKind::Info, tr!(self.lang, Key::SelectionModeStatus));
    }

    fn exit_selection_mode(&mut self) {
        self.selection_mode = false;
        self.marked.clear();
        self.set_status(StatusKind::Info, tr!(self.lang, Key::SelectionExited));
    }

    /// `Space` in multi-select mode: mark or unmark the highlighted row.
    fn toggle_mark_selected(&mut self) {
        let Some(id) = self.selected_alias().map(|alias| alias.id) else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        if !self.marked.remove(&id) {
            self.marked.insert(id);
        }
        self.dirty = true;
    }

    /// `a` in multi-select mode: add every currently visible row to the mark
    /// set. Rows hidden by a filter are not selected.
    fn select_all_visible(&mut self) {
        for index in &self.visible {
            if let Some(alias) = self.snapshot.aliases.get(*index) {
                self.marked.insert(alias.id);
            }
        }
        let count = self.marked.len();
        self.set_status(
            StatusKind::Info,
            tr!(self.lang, Key::SelectionAllStatus, count),
        );
        self.dirty = true;
    }

    fn marked_records(&self) -> Vec<AliasRecord> {
        self.snapshot
            .aliases
            .iter()
            .filter(|alias| self.marked.contains(&alias.id))
            .cloned()
            .collect()
    }

    fn marked_records_or_warn(&mut self) -> Option<Vec<AliasRecord>> {
        let records = self.marked_records();
        if records.is_empty() {
            self.set_status(StatusKind::Warning, tr!(self.lang, Key::NoAliasesMarked));
            self.dirty = true;
            None
        } else {
            Some(records)
        }
    }

    fn handle_selection_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return;
        }
        match key.code {
            KeyCode::Char('v') | KeyCode::Esc => self.exit_selection_mode(),
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::PageDown => self.page(1),
            KeyCode::PageUp => self.page(-1),
            KeyCode::Home | KeyCode::Char('g') => self.move_selection(-(self.visible.len() as i64)),
            KeyCode::End | KeyCode::Char('G') => self.move_selection(self.visible.len() as i64),
            KeyCode::Char(' ') => self.toggle_mark_selected(),
            KeyCode::Char('a') => self.select_all_visible(),
            KeyCode::Char('e') => self.start_bulk_enable(true),
            KeyCode::Char('u') => self.start_bulk_enable(false),
            KeyCode::Char('d') => self.open_bulk_delete(),
            KeyCode::Char('t') => self.open_bulk_tag(BulkOperation::AddTag),
            KeyCode::Char('T') => self.open_bulk_tag(BulkOperation::RemoveTag),
            KeyCode::Char('/') => {
                self.filter.active = true;
                self.dirty = true;
            }
            KeyCode::Char('o') => self.cycle_sort(false),
            KeyCode::Char('O') => self.toggle_descending(),
            KeyCode::Char('F') => self.toggle_fuzzy(),
            KeyCode::Char('R') => self.manual_refresh(),
            KeyCode::Char('L') => self.toggle_language(),
            KeyCode::Char('?') => self.open_help(),
            KeyCode::Char('q') => self.request_quit(),
            _ => {}
        }
    }

    fn toggle_fuzzy(&mut self) {
        self.filter.fuzzy = !self.filter.fuzzy;
        self.recompute_visible();
        let key = if self.filter.fuzzy {
            Key::FuzzySearchOn
        } else {
            Key::FuzzySearchOff
        };
        self.set_status(StatusKind::Info, tr!(self.lang, key));
    }

    fn start_bulk_enable(&mut self, enabled: bool) {
        if self.writes_blocked() {
            return;
        }
        let Some(records) = self.marked_records_or_warn() else {
            return;
        };
        let targets = records
            .iter()
            .map(BulkTarget::from_record)
            .collect::<Vec<_>>();
        let results = AliasService::new(&self.database).bulk_set_enabled(&targets, enabled);
        let operation = if enabled {
            BulkOperation::Enable
        } else {
            BulkOperation::Disable
        };
        self.finish_bulk(operation, results);
    }

    fn open_bulk_delete(&mut self) {
        let Some(aliases) = self.marked_records_or_warn() else {
            return;
        };
        self.modal = Some(Modal::ConfirmBulkDelete { aliases });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn perform_bulk_delete(&mut self, aliases: Vec<AliasRecord>) {
        if self.writes_blocked() {
            return;
        }
        let targets = aliases
            .iter()
            .map(BulkTarget::from_record)
            .collect::<Vec<_>>();
        let results = AliasService::new(&self.database).bulk_delete(&targets);
        self.finish_bulk(BulkOperation::Delete, results);
    }

    fn open_bulk_tag(&mut self, operation: BulkOperation) {
        let Some(targets) = self.marked_records_or_warn() else {
            return;
        };
        self.modal = Some(Modal::BulkTag {
            operation,
            targets,
            input: TextInput::default(),
        });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn perform_bulk_tag(
        &mut self,
        operation: BulkOperation,
        targets: &[AliasRecord],
        tags: Vec<String>,
    ) {
        if self.writes_blocked() {
            return;
        }
        let bulk_targets = targets
            .iter()
            .map(BulkTarget::from_record)
            .collect::<Vec<_>>();
        let service = AliasService::new(&self.database);
        let results = match operation {
            BulkOperation::AddTag => service.bulk_add_tags(&bulk_targets, &tags),
            BulkOperation::RemoveTag => service.bulk_remove_tags(&bulk_targets, &tags),
            _ => return,
        };
        self.finish_bulk(operation, results);
    }

    /// Records a bulk result, starts one auto-sync for the shells of items that
    /// actually changed, clears the multi-selection and opens the scrollable
    /// per-item result screen. A partial failure never rolls back committed
    /// items.
    fn finish_bulk(&mut self, operation: BulkOperation, results: Vec<BulkItemResult>) {
        let updated = results.iter().filter(|result| result.is_updated()).count();
        let skipped = results
            .iter()
            .filter(|result| matches!(result.outcome, BulkOutcome::Skipped(_)))
            .count();
        let failed = results
            .iter()
            .filter(|result| result.outcome.is_failed())
            .count();
        let affected = results
            .iter()
            .filter(|result| result.is_updated())
            .flat_map(|result| result.shells.iter().cloned())
            .collect::<Vec<_>>();
        self.selection_mode = false;
        self.marked.clear();
        self.reload();
        let label = operation.label_in(self.lang);
        // Open the result screen before starting auto-sync so the sync job's
        // origin is BulkResult (not Browse): leaving the result screen must
        // stash the report for F6 instead of replacing Browse afterwards.
        self.screen = Screen::BulkResult(BulkResultState {
            operation,
            results,
            sync: String::new(),
            scroll: 0,
        });
        let sync = if updated == 0 {
            tr!(self.lang, Key::BulkNoSyncNeeded).to_string()
        } else {
            self.auto_sync_after_write(&affected, operation.reason())
        };
        if let Screen::BulkResult(state) = &mut self.screen {
            state.sync = sync.clone();
        }
        let kind = if failed > 0 {
            StatusKind::Warning
        } else if updated > 0 {
            StatusKind::Success
        } else {
            StatusKind::Info
        };
        let message = tr!(
            self.lang,
            Key::BulkResultStatus,
            label,
            updated,
            skipped,
            failed,
            sync
        );
        self.set_status(kind, message);
        self.dirty = true;
    }

    fn edit_selected(&mut self) {
        let Some(alias) = self.selected_alias_cloned() else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        self.screen = Screen::Editor(Box::new(Editor::new(Some(&alias))));
        self.refresh_editor_shell_states();
        self.dirty = true;
    }

    fn open_rename(&mut self) {
        let Some(alias) = self.selected_alias_cloned() else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        let error = self.rename_error(&alias, &alias.name);
        self.modal = Some(Modal::Rename {
            input: TextInput::new(alias.name.clone()),
            alias: Box::new(alias),
            error,
        });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn open_delete(&mut self) {
        let Some(alias) = self.selected_alias_cloned() else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        self.modal = Some(Modal::ConfirmDelete {
            alias: Box::new(alias),
        });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn open_help(&mut self) {
        if matches!(self.screen, Screen::Help(_)) {
            return;
        }
        let help = Screen::Help(ScrollState {
            title: tr!(self.lang, Key::HelpTitle).to_string(),
            lines: help_lines_in(self.lang),
            scroll: 0,
        });
        let previous = std::mem::replace(&mut self.screen, help);
        self.help_returns.push(previous);
        self.dirty = true;
    }

    fn close_help(&mut self) {
        self.screen = self.help_returns.pop().unwrap_or(Screen::Browse);
        self.dirty = true;
    }

    fn open_tag_filter(&mut self) {
        // Counts come from the shared core API so CLI, GUI and TUI agree on
        // what a tag covers. Active tags whose last record disappeared stay in
        // the facet with count 0 so they can still be cleared.
        let counts = match AliasService::new(&self.database).tag_counts() {
            Ok(counts) => counts,
            Err(error) => {
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::TagCountsFailed, error),
                );
                return;
            }
        };
        self.tag_counts = counts.clone();
        let mut facets = counts;
        for tag in &self.filter.tags {
            facets.entry(tag.clone()).or_insert(0);
        }
        let entries = facets
            .into_iter()
            .map(|(tag, count)| TagFacetEntry {
                selected: self.filter.tags.iter().any(|value| value == &tag),
                tag,
                count,
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::NoTagsInDatabase));
            return;
        }
        self.modal = Some(Modal::TagFilter { entries, cursor: 0 });
        self.modal_scroll = 0;
        self.dirty = true;
    }

    fn cycle_sort(&mut self, backwards: bool) {
        let fields = [
            SortField::Name,
            SortField::UpdatedAt,
            SortField::CreatedAt,
            SortField::TargetType,
            SortField::Enabled,
        ];
        let index = fields
            .iter()
            .position(|field| *field == self.filter.sort)
            .unwrap_or(0);
        let next = if backwards {
            (index + fields.len() - 1) % fields.len()
        } else {
            (index + 1) % fields.len()
        };
        self.filter.sort = fields[next];
        self.recompute_visible();
        let direction = if self.filter.descending {
            tr!(self.lang, Key::Descending)
        } else {
            tr!(self.lang, Key::Ascending)
        };
        let message = tr!(
            self.lang,
            Key::SortStatus,
            sort_label_in(self.lang, self.filter.sort),
            direction
        );
        self.set_status(StatusKind::Info, message);
    }

    fn toggle_descending(&mut self) {
        self.filter.descending = !self.filter.descending;
        self.recompute_visible();
        let direction = if self.filter.descending {
            tr!(self.lang, Key::Descending)
        } else {
            tr!(self.lang, Key::Ascending)
        };
        let message = tr!(
            self.lang,
            Key::SortStatus,
            sort_label_in(self.lang, self.filter.sort),
            direction
        );
        self.set_status(StatusKind::Info, message);
    }

    fn open_import(&mut self) {
        let mut state = ImportState::new();
        state.lang = self.lang;
        self.screen = Screen::Import(state);
        self.dirty = true;
    }

    fn open_export(&mut self) {
        let mut state = ExportState::new();
        state.lang = self.lang;
        self.screen = Screen::Export(state);
        self.dirty = true;
    }

    fn open_settings(&mut self) {
        match SettingsState::new(&self.root) {
            Ok(state) => {
                let language = state.lang;
                if language != self.lang {
                    self.apply_language(language);
                }
                self.screen = Screen::Settings(Box::new(state));
                self.dirty = true;
            }
            Err(error) => {
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::SettingsLoadFailed, error),
                );
            }
        }
    }

    fn open_uninstall(&mut self) {
        let state = UninstallState::new(&self.root, self.lang);
        self.screen = Screen::Uninstall(Box::new(state));
        self.dirty = true;
    }

    fn handle_uninstall_key(&mut self, key: KeyEvent) {
        if let Screen::Uninstall(state) = &self.screen {
            if state.is_running()
                && key.modifiers.is_empty()
                && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('Q'))
            {
                // Running uninstall is a write job: offer the safe quit dialog
                // instead of silently ignoring q.
                self.request_quit();
                return;
            }
        }
        let action = match &mut self.screen {
            Screen::Uninstall(state) => state.handle_key(key, &self.root),
            _ => return,
        };
        self.dirty = true;
        match action {
            UninstallAction::None => {}
            UninstallAction::Back => self.leave_uninstall_screen(),
            UninstallAction::Quit => self.request_quit(),
            UninstallAction::Start(mode) => self.start_uninstall(mode),
        }
    }

    fn start_uninstall(&mut self, mode: aliasmgr_core::uninstall::UninstallMode) {
        if self.jobs.is_busy() {
            if let Screen::Uninstall(state) = &mut self.screen {
                state.on_start_error(tr!(self.lang, Key::BackgroundJobRunning).to_string());
            }
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::BackgroundJobRunning),
            );
            return;
        }
        // Close the SQLite handle before the worker runs: on Windows an open
        // connection can prevent deleting aliases.db, and closing it checkpoints
        // the WAL so purge leaves no sidecar files behind. The in-memory
        // placeholder keeps the App usable until the job reports back.
        let placeholder = match Database::open_in_memory() {
            Ok(database) => database,
            Err(error) => {
                if let Screen::Uninstall(state) = &mut self.screen {
                    state.on_start_error(error.to_string());
                }
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::UninstallJobFailed, error),
                );
                return;
            }
        };
        let previous = std::mem::replace(&mut self.database, placeholder);
        drop(previous);
        if self
            .jobs
            .start_with_lang(JobKind::Uninstall { mode }, self.root.clone(), self.lang)
        {
            self.database_detached = true;
            if let Screen::Uninstall(state) = &mut self.screen {
                state.begin_running();
            }
            self.set_status(
                StatusKind::Info,
                tr!(self.lang, Key::UninstallRunningStatus),
            );
        } else {
            match Database::open(self.root.join("aliases.db")) {
                Ok(database) => {
                    self.database = database;
                    self.database_detached = false;
                }
                Err(_) => self.database_detached = true,
            }
            if let Screen::Uninstall(state) = &mut self.screen {
                state.on_start_error(tr!(self.lang, Key::UninstallWorkerFailed).to_string());
            }
            self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::UninstallWorkerFailed),
            );
        }
        self.dirty = true;
    }

    /// Reopens the real database when it still exists after an uninstall job.
    /// A successful purge leaves the in-memory placeholder until the user
    /// leaves the result screen or quits.
    fn reattach_database_after_uninstall(&mut self) {
        if !self.database_detached || !self.root.join("aliases.db").exists() {
            return;
        }
        match Database::open(self.root.join("aliases.db")) {
            Ok(database) => {
                self.database = database;
                self.database_detached = false;
            }
            Err(error) => {
                self.set_status(StatusKind::Error, tr!(self.lang, Key::RefreshFailed, error));
            }
        }
    }

    fn leave_uninstall_screen(&mut self) {
        let was_result = matches!(
            &self.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Result
        );
        let mut reopened = false;
        if self.database_detached {
            // Purge deleted aliases.db. Returning to Browse creates a fresh
            // empty database so the interactive session stays usable; quitting
            // from the result screen (q/Ctrl+C) leaves the root purged. Reopen
            // BEFORE leaving the result screen: on failure the user stays there
            // (where no write path is reachable) with the error visible instead
            // of writing to an in-memory placeholder that would vanish on quit.
            match Database::open(self.root.join("aliases.db")) {
                Ok(database) => {
                    self.database = database;
                    self.database_detached = false;
                    reopened = true;
                }
                Err(error) => {
                    let message = tr!(self.lang, Key::RefreshFailed, &error).to_string();
                    if let Screen::Uninstall(state) = &mut self.screen {
                        state.on_leave_error(message.clone());
                    }
                    self.set_status(StatusKind::Error, message);
                    self.dirty = true;
                    return;
                }
            }
        }
        self.screen = Screen::Browse;
        if was_result || reopened {
            let _ = self.reload();
        }
        if was_result {
            if reopened {
                self.set_status(
                    StatusKind::Info,
                    tr!(self.lang, Key::UninstallFreshDatabase),
                );
            }
            self.start_shell_scan();
        }
        self.dirty = true;
    }

    fn handle_settings_key(&mut self, key: KeyEvent) {
        let before_language = match &self.screen {
            Screen::Settings(state) => Some(state.draft.language.clone()),
            _ => None,
        };
        let (outcome, dirty, field, after_language) =
            if let Screen::Settings(state) = &mut self.screen {
                let outcome = state.handle_key(key);
                (
                    outcome,
                    state.is_dirty(),
                    state.field,
                    state.draft.language.clone(),
                )
            } else {
                return;
            };
        self.dirty = true;
        if matches!(outcome, SettingsOutcome::Dirty)
            && field == SettingsField::Language
            && before_language.as_deref() != Some(after_language.as_str())
        {
            self.apply_settings_language_change(before_language.unwrap_or_default());
            return;
        }
        match outcome {
            SettingsOutcome::None | SettingsOutcome::Dirty => {}
            SettingsOutcome::SaveRequested => self.save_settings(),
            SettingsOutcome::CancelRequested => {
                if dirty {
                    self.modal = Some(Modal::ConfirmDiscard);
                    self.modal_scroll = 0;
                } else {
                    self.screen = Screen::Browse;
                }
            }
            SettingsOutcome::ShellPanelRequested => {
                if dirty {
                    self.set_status(
                        StatusKind::Warning,
                        tr!(self.lang, Key::SaveOrDiscardSettingsFirst),
                    );
                } else {
                    self.open_shell_setup(SetupOrigin::Settings, &[]);
                }
            }
        }
    }

    /// Settings language field: the UI switches immediately and the shared
    /// `runtime.language` is persisted right away. The loaded/original draft
    /// language is updated so Cancel never silently reverts a persisted value.
    fn apply_settings_language_change(&mut self, previous: String) {
        let requested = match &self.screen {
            Screen::Settings(state) => state.draft.language.clone(),
            _ => return,
        };
        match self.persist_language(&requested) {
            Ok(language) => {
                self.apply_language(language);
                if let Screen::Settings(state) = &mut self.screen {
                    state.base.runtime.language = language.code().to_string();
                    state.original.language = language.code().to_string();
                    state.lang = language;
                    state.error = None;
                }
                let message = tr!(
                    self.lang,
                    Key::LanguageSetStatus,
                    self.lang.code(),
                    self.lang.native_name()
                );
                self.set_status(StatusKind::Info, message);
            }
            Err(error) => {
                if let Screen::Settings(state) = &mut self.screen {
                    state.draft.language = previous;
                }
                let message = tr!(self.lang, Key::LanguageSaveFailed, error);
                self.set_status(StatusKind::Error, message);
            }
        }
    }

    fn save_settings(&mut self) {
        if self.writes_blocked() {
            return;
        }
        let result = match &mut self.screen {
            Screen::Settings(state) => state.save(),
            _ => return,
        };
        match result {
            Ok(()) => {
                let language = match &self.screen {
                    Screen::Settings(state) => {
                        Some(Language::from_config_value(&state.base.runtime.language))
                    }
                    _ => None,
                };
                if let Some(language) = language {
                    if language != self.lang {
                        self.apply_language(language);
                    }
                }
                self.set_status(StatusKind::Success, tr!(self.lang, Key::SettingsSaved));
            }
            Err(error) => {
                if let Screen::Settings(state) = &mut self.screen {
                    state.lang = self.lang;
                    state.reveal_pending = true;
                }
                let label = error
                    .field
                    .map(|field| field.label_in(self.lang))
                    .unwrap_or_else(|| tr!(self.lang, Key::ConfigToml).to_string());
                let message = format!("{}: {}", label, error.message);
                self.set_status(StatusKind::Error, message);
            }
        }
        self.dirty = true;
    }

    fn handle_import_key(&mut self, key: KeyEvent) {
        // A running read-only preview can be abandoned with Esc: leave the
        // screen and ignore its late result. A confirming import writes data
        // and stays non-cancellable (state.handle_key ignores keys while busy).
        if is_actionable(&key)
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Esc
        {
            if let Screen::Import(state) = &self.screen {
                if state.busy && state.phase == ImportPhase::Preview {
                    self.abandon_read_only_job();
                    self.screen = Screen::Browse;
                    self.set_status(
                        StatusKind::Info,
                        tr!(self.lang, Key::ImportPreviewAbandoned),
                    );
                    self.dirty = true;
                    return;
                }
            }
        }
        let action = match &mut self.screen {
            Screen::Import(state) => state.handle_key(key),
            _ => return,
        };
        self.dirty = true;
        match action {
            ImportAction::None => {}
            ImportAction::Back => self.screen = Screen::Browse,
            ImportAction::Preview { path, strategy } => {
                self.start_import_preview(path, strategy);
            }
            ImportAction::Confirm { path, strategy } => {
                self.start_import_confirm(path, strategy);
            }
        }
    }

    fn handle_export_key(&mut self, key: KeyEvent) {
        let action = match &mut self.screen {
            Screen::Export(state) => state.handle_key(key),
            _ => return,
        };
        self.dirty = true;
        match action {
            ExportAction::None => {}
            ExportAction::Back => self.screen = Screen::Browse,
            ExportAction::Start { path, overwrite } => self.start_export(path, overwrite),
        }
    }

    fn start_import_preview(
        &mut self,
        path: PathBuf,
        strategy: aliasmgr_core::transfer::ConflictStrategy,
    ) {
        if self.jobs.is_busy() {
            let message = tr!(self.lang, Key::AnotherJobImportPreviewNotStarted).to_string();
            if let Screen::Import(state) = &mut self.screen {
                state.on_error(message);
            }
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::BackgroundJobRunning),
            );
            return;
        }
        if self.jobs.start_with_lang(
            JobKind::ImportPreview { path, strategy },
            self.root.clone(),
            self.lang,
        ) {
            if let Screen::Import(state) = &mut self.screen {
                state.begin_preview();
            }
            self.set_status(StatusKind::Info, tr!(self.lang, Key::ReadingImportFile));
        } else if let Screen::Import(state) = &mut self.screen {
            state.on_error(tr!(self.lang, Key::ImportPreviewWorkerFailed).to_string());
        }
    }

    fn start_import_confirm(
        &mut self,
        path: PathBuf,
        strategy: aliasmgr_core::transfer::ConflictStrategy,
    ) {
        if self.jobs.is_busy() {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::BackgroundJobRunning),
            );
            return;
        }
        let (overwrite_existing, file_fingerprint) = match &self.screen {
            Screen::Import(state) => state
                .report
                .as_ref()
                .map(|report| {
                    (
                        report.overwrite_existing.clone(),
                        report.file_fingerprint.clone(),
                    )
                })
                .unwrap_or_default(),
            _ => (BTreeMap::new(), data::FileFingerprint::default()),
        };
        if self.jobs.start_with_lang(
            JobKind::ImportConfirm {
                path,
                strategy,
                overwrite_existing,
                file_fingerprint,
            },
            self.root.clone(),
            self.lang,
        ) {
            if let Screen::Import(state) = &mut self.screen {
                state.begin_confirm();
            }
            self.set_status(StatusKind::Info, tr!(self.lang, Key::ImportingRecords));
        } else if let Screen::Import(state) = &mut self.screen {
            state.on_error(tr!(self.lang, Key::ImportWorkerFailed).to_string());
        }
    }

    fn start_export(&mut self, path: PathBuf, overwrite: bool) {
        if self.jobs.is_busy() {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::BackgroundJobRunning),
            );
            return;
        }
        if let Screen::Export(state) = &mut self.screen {
            state.busy = true;
            state.error = None;
        }
        if self.jobs.start_with_lang(
            JobKind::Export { path, overwrite },
            self.root.clone(),
            self.lang,
        ) {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::ExportingAliases));
        } else if let Screen::Export(state) = &mut self.screen {
            state.busy = false;
            state.error = Some(tr!(self.lang, Key::ExportWorkerFailed).to_string());
        }
    }

    fn open_preview(&mut self) {
        let Some(alias) = self.selected_alias_cloned() else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        let shells = alias.shells.clone();
        let mut state = PreviewState {
            alias: Box::new(alias),
            shells,
            index: 0,
            body: String::new(),
            error: None,
            scroll: 0,
            mode: PreviewMode::Alias,
        };
        self.fill_preview(&mut state);
        self.screen = Screen::Preview(state);
        self.dirty = true;
    }

    fn fill_preview(&self, state: &mut PreviewState) {
        let Some(shell) = state.shell().cloned() else {
            state.error = Some(tr!(self.lang, Key::NoShellsForAlias).to_string());
            state.body.clear();
            return;
        };
        let result = match state.mode {
            PreviewMode::Alias => data::preview_alias(&state.alias, &shell),
            PreviewMode::File => {
                let aliases = data::with_draft(&self.snapshot.aliases, None);
                data::preview_shell(&self.root, &self.snapshot, &shell, &aliases)
            }
        };
        match result {
            Ok(body) => {
                state.body = body;
                state.error = None;
            }
            Err(error) => {
                state.body.clear();
                state.error = Some(error.to_string());
            }
        }
    }

    fn handle_preview_key(&mut self, key: KeyEvent) {
        let mut back = false;
        let mut quit = false;
        let mut switch: i64 = 0;
        let mut toggle_mode = false;
        let page = self.preview_height.max(1) as u16;
        let end = self.preview_max_scroll;
        {
            let Screen::Preview(state) = &mut self.screen else {
                return;
            };
            match key.code {
                KeyCode::Esc => back = true,
                KeyCode::Char('q') => quit = true,
                KeyCode::Char('j') | KeyCode::Down => {
                    state.scroll = state.scroll.saturating_add(1).min(end);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    state.scroll = state.scroll.saturating_sub(1).min(end);
                }
                KeyCode::PageDown => {
                    state.scroll = state.scroll.saturating_add(page).min(end);
                }
                KeyCode::PageUp => {
                    state.scroll = state.scroll.saturating_sub(page).min(end);
                }
                KeyCode::Home | KeyCode::Char('g') => state.scroll = 0,
                KeyCode::End | KeyCode::Char('G') => state.scroll = end,
                KeyCode::Char('f') => toggle_mode = true,
                KeyCode::Tab | KeyCode::Right | KeyCode::Char(']') => switch = 1,
                KeyCode::BackTab | KeyCode::Left | KeyCode::Char('[') => switch = -1,
                _ => {}
            }
        }
        if back {
            self.screen = Screen::Browse;
        } else if quit {
            self.request_quit();
        } else if switch != 0 {
            if let Screen::Preview(state) = &mut self.screen {
                if !state.shells.is_empty() {
                    let len = state.shells.len() as i64;
                    state.index = (state.index as i64 + switch).rem_euclid(len) as usize;
                    state.scroll = 0;
                }
            }
            self.refresh_preview_body();
        } else if toggle_mode {
            if let Screen::Preview(state) = &mut self.screen {
                state.mode = match state.mode {
                    PreviewMode::Alias => PreviewMode::File,
                    PreviewMode::File => PreviewMode::Alias,
                };
                state.scroll = 0;
            }
            self.refresh_preview_body();
        }
        self.dirty = true;
    }

    fn refresh_preview_body(&mut self) {
        let mut state = match std::mem::replace(&mut self.screen, Screen::Browse) {
            Screen::Preview(state) => state,
            other => {
                self.screen = other;
                return;
            }
        };
        self.fill_preview(&mut state);
        self.screen = Screen::Preview(state);
    }

    fn handle_doctor_key(&mut self, key: KeyEvent) {
        let mut action = None;
        let busy = matches!(&self.screen, Screen::Doctor(state) if state.busy);
        let mut abandon = false;
        let metrics = self.doctor_metrics();
        let ranges = self.doctor_finding_rows.clone();
        let page = metrics.height.max(1) as u16;
        let end = metrics.max_scroll;
        {
            let Screen::Doctor(state) = &mut self.screen else {
                return;
            };
            match key.code {
                KeyCode::Esc => {
                    abandon = busy;
                    action = Some(DoctorAction::Back);
                }
                KeyCode::Char('q') => action = Some(DoctorAction::Quit),
                KeyCode::Char('s') => action = Some(DoctorAction::Sync),
                KeyCode::Char('r') => action = Some(DoctorAction::Rescan),
                KeyCode::Char('j') | KeyCode::Down => {
                    if !state.findings.is_empty() {
                        state.selected = (state.selected + 1).min(state.findings.len() - 1);
                    }
                    reveal_doctor_selection(state, &ranges, metrics);
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    state.selected = state.selected.saturating_sub(1);
                    reveal_doctor_selection(state, &ranges, metrics);
                }
                KeyCode::PageDown => {
                    state.scroll = state.scroll.saturating_add(page).min(end);
                    sync_doctor_selection_to_viewport(state, &ranges, metrics);
                }
                KeyCode::PageUp => {
                    state.scroll = state.scroll.saturating_sub(page).min(end);
                    sync_doctor_selection_to_viewport(state, &ranges, metrics);
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    state.selected = 0;
                    state.scroll = 0;
                }
                KeyCode::End | KeyCode::Char('G') => {
                    if !state.findings.is_empty() {
                        state.selected = state.findings.len() - 1;
                    }
                    state.scroll = end;
                    reveal_doctor_selection(state, &ranges, metrics);
                }
                _ => {}
            }
            state.scroll = state.scroll.min(end);
        }
        match action {
            Some(DoctorAction::Back) => {
                if abandon {
                    // Leaving a running read-only scan abandons it: its late
                    // result is discarded and never touches the new screen.
                    self.abandon_read_only_job();
                    self.screen = Screen::Browse;
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::DoctorRunAbandoned));
                } else {
                    self.screen = Screen::Browse;
                }
            }
            Some(DoctorAction::Quit) => self.request_quit(),
            Some(DoctorAction::Sync) => self.start_sync(),
            Some(DoctorAction::Rescan) => self.start_doctor(),
            None => {}
        }
        self.dirty = true;
    }

    pub(crate) fn doctor_metrics(&self) -> ScrollMetrics {
        ScrollMetrics {
            height: self.doctor_height,
            rows: self.doctor_rows,
            max_scroll: self.doctor_max_scroll,
        }
    }

    fn handle_sync_report_key(&mut self, key: KeyEvent) {
        let mut back = false;
        let mut quit = false;
        let mut retry = false;
        let mut sync = false;
        let metrics = self.sync_metrics;
        match &mut self.screen {
            Screen::SyncReport(state) => match key.code {
                KeyCode::Char('r') | KeyCode::Char('R') => retry = true,
                KeyCode::Char('s') => sync = true,
                _ => match scroll_event(&key, &mut state.scroll, metrics) {
                    ScrollAction::Back => back = true,
                    ScrollAction::Quit => quit = true,
                    ScrollAction::None => {}
                },
            },
            _ => return,
        }
        if back {
            self.screen = self.sync_report_returns.pop().unwrap_or(Screen::Browse);
        } else if quit {
            // Keep `sync_report_returns` so request_quit can check a hidden
            // dirty Settings/Editor draft, and so cancelling the prompt leaves
            // Esc able to restore that screen.
            self.request_quit();
        } else if retry {
            self.start_retry_failed();
        } else if sync {
            self.sync_or_retry_from_report();
        }
        self.dirty = true;
    }

    /// `s` on a sync report retries only failed shells when any are present
    /// (matching the "press s to retry" guidance) and otherwise starts a full
    /// sync. `r` remains the explicit retry-failed shortcut.
    fn sync_or_retry_from_report(&mut self) {
        let has_failed = match &self.screen {
            Screen::SyncReport(state) => state
                .run
                .results
                .iter()
                .any(|result| result.status == ShellStatus::Failed),
            _ => false,
        };
        if has_failed {
            self.start_retry_failed();
        } else {
            self.start_sync();
        }
    }

    /// Bulk results keep scroll navigation, add `s` to run a sync/retry when
    /// the result line tells the user to press `s`, and Esc/q leave the screen.
    fn handle_bulk_result_key(&mut self, key: KeyEvent) {
        let mut back = false;
        let mut quit = false;
        let mut sync = false;
        let metrics = self.bulk_metrics;
        match &mut self.screen {
            Screen::BulkResult(state) => match key.code {
                KeyCode::Char('s') => sync = true,
                _ => match scroll_event(&key, &mut state.scroll, metrics) {
                    ScrollAction::Back => back = true,
                    ScrollAction::Quit => quit = true,
                    ScrollAction::None => {}
                },
            },
            _ => return,
        }
        if back {
            self.screen = Screen::Browse;
        } else if quit {
            self.request_quit();
        } else if sync {
            self.start_sync();
        }
        self.dirty = true;
    }

    fn handle_scroll_key(&mut self, key: KeyEvent) {
        let mut back = false;
        let mut quit = false;
        let help_metrics = self.help_metrics;
        let sync_metrics = self.sync_metrics;
        match &mut self.screen {
            Screen::Help(state) => match scroll_event(&key, &mut state.scroll, help_metrics) {
                ScrollAction::Back => back = true,
                ScrollAction::Quit => quit = true,
                ScrollAction::None => {}
            },
            Screen::SyncReport(state) => {
                match scroll_event(&key, &mut state.scroll, sync_metrics) {
                    ScrollAction::Back => back = true,
                    ScrollAction::Quit => quit = true,
                    ScrollAction::None => {}
                }
            }
            _ => return,
        }
        if back {
            if matches!(self.screen, Screen::Help(_)) {
                self.close_help();
            } else {
                self.screen = Screen::Browse;
            }
        } else if quit {
            self.request_quit();
        }
        self.dirty = true;
    }

    fn handle_modal(&mut self, modal: Modal, key: KeyEvent) {
        self.dirty = true;
        if let Some(command) = modal_scroll_command(&modal, &key) {
            let max = self.modal_max_scroll;
            let page = self.modal_page.max(1);
            let current = self.modal_scroll;
            let next = match command {
                ModalScroll::Up => current.saturating_sub(1),
                ModalScroll::Down => current.saturating_add(1),
                ModalScroll::PageUp => current.saturating_sub(page),
                ModalScroll::PageDown => current.saturating_add(page),
                ModalScroll::Home => 0,
                ModalScroll::End => max,
            };
            self.modal_scroll = next.min(max);
            self.modal = Some(modal);
            return;
        }
        match modal {
            Modal::ConfirmDelete { alias } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.perform_delete(*alias),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::DeleteCancelled));
                }
                _ => self.modal = Some(Modal::ConfirmDelete { alias }),
            },
            Modal::ConfirmBulkDelete { aliases } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.perform_bulk_delete(aliases),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::BulkDeleteCancelled));
                }
                _ => self.modal = Some(Modal::ConfirmBulkDelete { aliases }),
            },
            Modal::BulkTag {
                operation,
                targets,
                mut input,
            } => match key.code {
                KeyCode::Enter => {
                    let tags = parse_tag_input(input.value());
                    if tags.is_empty() {
                        self.set_status(StatusKind::Error, tr!(self.lang, Key::BulkTagEmpty));
                        self.modal = Some(Modal::BulkTag {
                            operation,
                            targets,
                            input,
                        });
                    } else {
                        self.perform_bulk_tag(operation, &targets, tags);
                    }
                }
                KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::BulkTagCancelled));
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.modal = Some(Modal::BulkTag {
                        operation,
                        targets,
                        input,
                    });
                }
                _ => {
                    input.handle_key(key);
                    self.modal_scroll = 0;
                    self.modal = Some(Modal::BulkTag {
                        operation,
                        targets,
                        input,
                    });
                }
            },
            Modal::ConfirmQuit => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if let Some((job, read_only)) = self.running_job_summary() {
                        self.open_busy_quit_modal(job, read_only);
                    } else {
                        self.should_quit = true;
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::QuitCancelled));
                }
                _ => self.modal = Some(Modal::ConfirmQuit),
            },
            Modal::ConfirmQuitBusy { job, read_only } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if read_only {
                        self.should_quit = true;
                    } else {
                        self.quit_after_jobs = true;
                        let message = tr!(self.lang, Key::WaitingForJobQuit, text::one_line(&job));
                        self.set_status(StatusKind::Info, message);
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.quit_after_jobs = false;
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::QuitCancelled));
                }
                _ => self.modal = Some(Modal::ConfirmQuitBusy { job, read_only }),
            },
            Modal::ConfirmDiscard => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.screen = Screen::Browse;
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::LocalChangesDiscarded));
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::KeptLocalChanges));
                }
                _ => self.modal = Some(Modal::ConfirmDiscard),
            },
            Modal::Rename {
                alias,
                mut input,
                mut error,
            } => match key.code {
                KeyCode::Enter => {
                    error = self.rename_error(&alias, input.value());
                    if let Some(message) = &error {
                        self.set_status(
                            StatusKind::Error,
                            tr!(self.lang, Key::RenameBlocked, message),
                        );
                        self.modal = Some(Modal::Rename {
                            alias,
                            input,
                            error,
                        });
                    } else {
                        self.perform_rename(*alias, input.value().to_string());
                    }
                }
                KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::RenameCancelled));
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.modal = Some(Modal::Rename {
                        alias,
                        input,
                        error,
                    });
                }
                _ => {
                    input.handle_key(key);
                    self.modal_scroll = 0;
                    error = self.rename_error(&alias, input.value());
                    self.modal = Some(Modal::Rename {
                        alias,
                        input,
                        error,
                    });
                }
            },
            Modal::Deleted { name } => match key.code {
                KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Esc => {
                    self.screen = Screen::Browse;
                    self.reload();
                    self.set_status(
                        StatusKind::Info,
                        tr!(
                            self.lang,
                            Key::DeletedExternallyDraftDiscarded,
                            text::one_line(&name)
                        ),
                    );
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    if let Screen::Editor(editor) = &mut self.screen {
                        editor.is_new = true;
                        editor.base_revision = 0;
                        editor.saving = false;
                        editor.conflict_revision = None;
                    }
                    self.saving = false;
                    self.save_editor();
                }
                _ => self.modal = Some(Modal::Deleted { name }),
            },
            Modal::TagFilter {
                mut entries,
                mut cursor,
            } => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    cursor = cursor.saturating_sub(1);
                    self.modal = Some(Modal::TagFilter { entries, cursor });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    cursor = (cursor + 1).min(entries.len().saturating_sub(1));
                    self.modal = Some(Modal::TagFilter { entries, cursor });
                }
                KeyCode::Char(' ') | KeyCode::Char('x') => {
                    if let Some(entry) = entries.get_mut(cursor) {
                        entry.selected = !entry.selected;
                    }
                    self.modal = Some(Modal::TagFilter { entries, cursor });
                }
                KeyCode::Char('c') => {
                    for entry in &mut entries {
                        entry.selected = false;
                    }
                    self.modal = Some(Modal::TagFilter { entries, cursor });
                }
                KeyCode::Enter => {
                    self.filter.tags = entries
                        .into_iter()
                        .filter(|entry| entry.selected)
                        .map(|entry| entry.tag)
                        .collect();
                    self.recompute_visible();
                    let count = self.filter.tags.len();
                    let message = if count == 0 {
                        tr!(self.lang, Key::TagFilterCleared).to_string()
                    } else {
                        tr!(self.lang, Key::TagFilterStatus, self.filter.tags.join(", "))
                    };
                    self.set_status(StatusKind::Info, message);
                }
                KeyCode::Esc => {
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::TagFilterUnchanged));
                }
                _ => self.modal = Some(Modal::TagFilter { entries, cursor }),
            },
            Modal::Conflict { base, current } => match key.code {
                KeyCode::Esc => {
                    // Keep the local draft and return to the editor; the
                    // external change stays pending until resolved.
                    self.modal_scroll = 0;
                    self.external_pending = true;
                    if let Screen::Editor(editor) = &mut self.screen {
                        editor.saving = false;
                    }
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::ConflictKeptEditing));
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    self.external_pending = false;
                    if let Screen::Editor(editor) = &mut self.screen {
                        editor.reload_from(&current);
                    }
                    self.set_status(
                        StatusKind::Info,
                        tr!(self.lang, Key::LoadedLatestDiscardedLocal),
                    );
                }
                KeyCode::Char('d') | KeyCode::Char('D') => {
                    self.external_pending = false;
                    self.screen = Screen::Browse;
                    self.set_status(StatusKind::Info, tr!(self.lang, Key::LocalChangesDiscarded));
                }
                KeyCode::Char('o') | KeyCode::Char('O') => {
                    self.external_pending = false;
                    if let Screen::Editor(editor) = &mut self.screen {
                        editor.base_revision = current.revision;
                        editor.conflict_revision = None;
                        editor.saving = false;
                    }
                    self.saving = false;
                    self.save_editor();
                }
                _ => {
                    // An unknown key never closes the conflict modal: the
                    // user must make an explicit choice.
                    self.modal = Some(Modal::Conflict { base, current });
                    self.modal_scroll = self.modal_scroll.min(self.modal_max_scroll);
                    self.set_status(StatusKind::Warning, tr!(self.lang, Key::ConflictChooseKeys));
                }
            },
            Modal::ShellPreflight { problems, shells } => match key.code {
                KeyCode::Enter | KeyCode::Char('e') | KeyCode::Char('E') => {
                    if self.open_shell_setup(SetupOrigin::Preflight, &shells) {
                        self.set_status(StatusKind::Info, tr!(self.lang, Key::EnableShellThenSave));
                    } else {
                        // Busy/open failure: keep the blocking modal and the
                        // warning produced by open_shell_setup.
                        self.modal = Some(Modal::ShellPreflight { problems, shells });
                    }
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.set_status(
                        StatusKind::Warning,
                        tr!(self.lang, Key::NotSavedShellStillDisabled),
                    );
                }
                _ => self.modal = Some(Modal::ShellPreflight { problems, shells }),
            },
            Modal::ShellNotice {
                mut notices,
                mut cursor,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('n') => {
                    self.set_status(
                        StatusKind::Info,
                        tr!(self.lang, Key::ShellNoticeClosedSession),
                    );
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    cursor = cursor.saturating_sub(1);
                    self.modal = Some(Modal::ShellNotice { notices, cursor });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !notices.is_empty() {
                        cursor = (cursor + 1).min(notices.len() - 1);
                    }
                    self.modal = Some(Modal::ShellNotice { notices, cursor });
                }
                KeyCode::Enter | KeyCode::Char('r') => {
                    if self.jobs.is_busy() {
                        self.set_status(
                            StatusKind::Warning,
                            tr!(self.lang, Key::JobRunningBeforeWrite),
                        );
                        self.modal = Some(Modal::ShellNotice { notices, cursor });
                    } else if let Some(notice) = notices.get(cursor).cloned() {
                        let mut remaining = notices.clone();
                        remaining.remove(cursor);
                        // Keep sibling notices queued; they reappear after the
                        // setup screen closes instead of being dropped.
                        let pending_len = self.pending_shell_notices.len();
                        self.pending_shell_notices.extend(remaining);
                        if !self.open_shell_setup(SetupOrigin::Repair, &[notice.shell]) {
                            // Refused (e.g. busy or failed startup): withdraw
                            // the queued siblings and restore the full notice
                            // list/selection.
                            self.pending_shell_notices.truncate(pending_len);
                            self.modal = Some(Modal::ShellNotice { notices, cursor });
                        }
                    }
                }
                KeyCode::Char('i') => {
                    if let Some(notice) = notices.get(cursor).cloned() {
                        self.shell_notices_ignored.push(notice.shell.clone());
                        self.set_status(
                            StatusKind::Info,
                            tr!(self.lang, Key::ShellIgnoredSession, notice.shell.label()),
                        );
                        notices.remove(cursor);
                        if notices.is_empty() {
                            self.modal = None;
                        } else {
                            cursor = cursor.min(notices.len() - 1);
                            self.modal = Some(Modal::ShellNotice { notices, cursor });
                        }
                    }
                }
                KeyCode::Char('d') => {
                    if let Some(notice) = notices.get(cursor).cloned() {
                        let paths = AppPaths {
                            root: self.root.clone(),
                        };
                        let result = match notice.kind {
                            ShellNoticeKind::InvalidEnabled => {
                                shell_setup::set_shell_enabled(&paths, &notice.shell, false)
                                    .map(|_| tr!(self.lang, Key::ShellActionDisabled))
                            }
                            ShellNoticeKind::NewlyDetected => shell_setup::mark_shells_seen(
                                &paths,
                                std::slice::from_ref(&notice.shell),
                            )
                            .map(|_| tr!(self.lang, Key::ShellActionDismissed)),
                        };
                        match result {
                            Ok(action) => {
                                self.set_status(
                                    StatusKind::Info,
                                    format!("{} {action}", notice.shell.label()),
                                );
                                notices.remove(cursor);
                                if notices.is_empty() {
                                    self.modal = None;
                                } else {
                                    cursor = cursor.min(notices.len() - 1);
                                    self.modal = Some(Modal::ShellNotice { notices, cursor });
                                }
                            }
                            Err(error) => {
                                self.set_status(
                                    StatusKind::Error,
                                    tr!(self.lang, Key::ShellNoticeActionFailed, error),
                                );
                                self.modal = Some(Modal::ShellNotice { notices, cursor });
                            }
                        }
                    }
                }
                _ => self.modal = Some(Modal::ShellNotice { notices, cursor }),
            },
            Modal::Message {
                title,
                lines,
                scroll,
            } => {
                let max = self.message_max_scroll;
                let page = self.message_page.max(1);
                let next = match key.code {
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => None,
                    KeyCode::Char('j') | KeyCode::Down => Some(scroll.saturating_add(1).min(max)),
                    KeyCode::Char('k') | KeyCode::Up => Some(scroll.saturating_sub(1).min(max)),
                    KeyCode::PageDown => Some(scroll.saturating_add(page).min(max)),
                    KeyCode::PageUp => Some(scroll.saturating_sub(page).min(max)),
                    KeyCode::Home | KeyCode::Char('g') => Some(0),
                    KeyCode::End | KeyCode::Char('G') => Some(max),
                    _ => Some(scroll.min(max)),
                };
                if let Some(scroll) = next {
                    self.modal = Some(Modal::Message {
                        title,
                        lines,
                        scroll,
                    });
                }
            }
        }
    }

    pub fn save_editor(&mut self) {
        if self.writes_blocked() {
            return;
        }
        if self.saving {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::SaveAlreadyInProgress),
            );
            return;
        }
        if let Screen::Editor(editor) = &self.screen {
            if editor.saving {
                self.set_status(
                    StatusKind::Warning,
                    tr!(self.lang, Key::SaveAlreadyInProgress),
                );
                return;
            }
        }
        let language = self.lang;
        let allow_relative_paths = aliasmgr_core::config::AppPaths {
            root: self.root.clone(),
        }
        .load_config()
        .map(|config| config.runtime.allow_relative_paths)
        .unwrap_or(false);
        let prepared = match &mut self.screen {
            Screen::Editor(editor) => match editor.draft.to_record_with_policy(
                language,
                &editor.base,
                allow_relative_paths,
            ) {
                Ok(record) => {
                    editor.error = None;
                    editor.saving = true;
                    Some((
                        record,
                        editor.is_new,
                        editor.base_revision,
                        editor.base.clone(),
                    ))
                }
                Err(error) => {
                    editor.error = Some(error);
                    None
                }
            },
            _ => None,
        };
        let Some((record, is_new, base_revision, base)) = prepared else {
            if let Screen::Editor(editor) = &self.screen {
                if let Some(error) = &editor.error {
                    let label = field_label_or_record(self.lang, error.field);
                    let message = format!("{}: {}", label, error.message);
                    self.set_status(StatusKind::Error, message);
                }
            }
            return;
        };
        let name = record.name.clone();
        self.write_seq = self.write_seq.wrapping_add(1);
        let seq = self.write_seq;
        self.saving = true;
        let started = self.jobs.start_with_lang(
            JobKind::WriteSave {
                seq,
                record: Box::new(record),
                is_new,
                base_revision,
                base: Box::new(base),
            },
            self.root.clone(),
            self.lang,
        );
        if !started {
            self.saving = false;
            if let Screen::Editor(editor) = &mut self.screen {
                editor.saving = false;
            }
            self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::WriteWorkerStartFailed),
            );
            self.dirty = true;
            return;
        }
        self.set_status(
            StatusKind::Info,
            tr!(self.lang, Key::StatusSavingAlias, name),
        );
        self.dirty = true;
    }

    /// Background sync/doctor/loader work is the only concurrent writer. Keep
    /// editor saves and other writes out of that window so one write wins at a
    /// time and the UI never reports a result built from a moving database.
    fn writes_blocked(&mut self) -> bool {
        if self.jobs.is_busy() {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::JobRunningBeforeWrite),
            );
            true
        } else {
            false
        }
    }

    fn perform_delete(&mut self, alias: AliasRecord) {
        if self.writes_blocked() {
            return;
        }
        let name = alias.name.clone();
        self.write_seq = self.write_seq.wrapping_add(1);
        let seq = self.write_seq;
        if self.jobs.start_with_lang(
            JobKind::WriteDelete {
                seq,
                alias: Box::new(alias),
            },
            self.root.clone(),
            self.lang,
        ) {
            self.set_status(
                StatusKind::Info,
                tr!(self.lang, Key::StatusDeletingAlias, name),
            );
        } else {
            self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::WriteWorkerStartFailed),
            );
        }
        self.dirty = true;
    }

    /// Core-backed live validation for the rename modal. The same rules that
    /// `rename_checked` enforces are checked while typing, without touching the
    /// database.
    pub fn rename_error(&self, alias: &AliasRecord, new_name: &str) -> Option<String> {
        if new_name == alias.name {
            return None;
        }
        if let Err(error) = validate_alias_name(new_name) {
            return Some(error.to_string());
        }
        let powershell = alias
            .shells
            .iter()
            .any(|shell| matches!(shell, ShellKind::PowerShell5 | ShellKind::PowerShell7));
        if powershell {
            if let Err(error) = validate_powershell_name(new_name) {
                return Some(error.to_string());
            }
        }
        match self.database.get_alias_by_name(new_name) {
            Ok(Some(existing)) if existing.id != alias.id => {
                return Some(tr!(self.lang, Key::AliasNameExists, existing.name));
            }
            Ok(_) => {}
            Err(error) => return Some(error.to_string()),
        }
        if powershell {
            match self
                .database
                .has_powershell_case_conflict(new_name, Some(alias.id))
            {
                Ok(true) => {
                    return Some(tr!(self.lang, Key::PowerShellCaseFoldConflict).to_string())
                }
                Ok(false) => {}
                Err(error) => return Some(error.to_string()),
            }
        }
        None
    }

    fn perform_rename(&mut self, alias: AliasRecord, new_name: String) {
        if self.writes_blocked() {
            return;
        }
        if new_name == alias.name {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::RenameNoOp, new_name));
            return;
        }
        let old_name = alias.name.clone();
        self.write_seq = self.write_seq.wrapping_add(1);
        let seq = self.write_seq;
        if self.jobs.start_with_lang(
            JobKind::WriteRename {
                seq,
                alias: Box::new(alias),
                new_name,
            },
            self.root.clone(),
            self.lang,
        ) {
            self.set_status(
                StatusKind::Info,
                tr!(self.lang, Key::StatusRenamingAlias, old_name),
            );
        } else {
            self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::WriteWorkerStartFailed),
            );
        }
        self.dirty = true;
    }

    fn toggle_selected_enabled(&mut self) {
        if self.writes_blocked() {
            return;
        }
        let Some(alias) = self.selected_alias_cloned() else {
            self.set_status(
                StatusKind::Warning,
                tr!(self.lang, Key::NoAliasSelectedStatus),
            );
            return;
        };
        let target = !alias.enabled;
        let name = alias.name.clone();
        self.write_seq = self.write_seq.wrapping_add(1);
        let seq = self.write_seq;
        if self.jobs.start_with_lang(
            JobKind::WriteToggle {
                seq,
                alias: Box::new(alias),
                enabled: target,
            },
            self.root.clone(),
            self.lang,
        ) {
            self.set_status(
                StatusKind::Info,
                tr!(self.lang, Key::StatusTogglingAlias, name),
            );
        } else {
            self.set_status(
                StatusKind::Error,
                tr!(self.lang, Key::WriteWorkerStartFailed),
            );
        }
        self.dirty = true;
    }

    /// Starts one background sync of the shells affected by a successful
    /// write when `runtime.auto_sync` is enabled. Returns a status suffix for
    /// the caller; never blocks and never starts a second job.
    fn auto_sync_after_write(&mut self, affected: &[ShellKind], reason: &str) -> String {
        let shells = union_shells(&[], affected);
        if shells.is_empty() {
            return tr!(self.lang, Key::NoTargetShellsSync).to_string();
        }
        let config = match (AppPaths {
            root: self.root.clone(),
        })
        .load_config()
        {
            Ok(config) => config,
            Err(error) => {
                return tr!(self.lang, Key::AutoSyncConfigReadFailed, error);
            }
        };
        if !config.runtime.auto_sync {
            return tr!(self.lang, Key::AutoSyncOff).to_string();
        }
        if self.jobs.is_busy() {
            return tr!(self.lang, Key::AutoSyncBusy).to_string();
        }
        let origin = screen_token(&self.screen);
        if self.jobs.start_with_lang(
            JobKind::AutoSync {
                shells: shells.clone(),
                reason: reason.to_string(),
            },
            self.root.clone(),
            self.lang,
        ) {
            self.sync_origin = Some(origin);
            tr!(self.lang, Key::AutoSyncStarted, shells.len())
        } else {
            tr!(self.lang, Key::AutoSyncStartFailed).to_string()
        }
    }

    /// Confirmed imports are one batch: sync every referenced shell exactly
    /// once after the transaction commits.
    fn auto_sync_full(&mut self, reason: &str) -> String {
        let config = match (AppPaths {
            root: self.root.clone(),
        })
        .load_config()
        {
            Ok(config) => config,
            Err(error) => {
                return tr!(self.lang, Key::ImportedAutoSyncConfigReadFailed, error);
            }
        };
        if !config.runtime.auto_sync {
            return tr!(self.lang, Key::AutoSyncOff).to_string();
        }
        if self.jobs.is_busy() {
            return tr!(self.lang, Key::AutoSyncBusy).to_string();
        }
        let origin = screen_token(&self.screen);
        if self.jobs.start_with_lang(
            JobKind::AutoSyncAll {
                reason: reason.to_string(),
            },
            self.root.clone(),
            self.lang,
        ) {
            self.sync_origin = Some(origin);
            tr!(self.lang, Key::AutoSyncAllStarted).to_string()
        } else {
            tr!(self.lang, Key::AutoSyncStartFailed).to_string()
        }
    }

    pub fn start_sync(&mut self) {
        if self.jobs.is_busy() {
            self.set_status(StatusKind::Warning, tr!(self.lang, Key::SyncJobBusy));
            return;
        }
        let origin = screen_token(&self.screen);
        if self
            .jobs
            .start_with_lang(JobKind::Sync, self.root.clone(), self.lang)
        {
            self.sync_origin = Some(origin);
            self.set_status(StatusKind::Info, tr!(self.lang, Key::SyncingStatus));
        } else {
            self.set_status(StatusKind::Error, tr!(self.lang, Key::SyncWorkerFailed));
        }
    }

    /// Retries only the failed shells of the current sync report. Successful
    /// shells are not rewritten; core applies the same lock/journal rules.
    pub fn start_retry_failed(&mut self) {
        if self.jobs.is_busy() {
            self.set_status(StatusKind::Warning, tr!(self.lang, Key::SyncJobBusy));
            return;
        }
        let shells = match &self.screen {
            Screen::SyncReport(state) => state
                .run
                .results
                .iter()
                .filter(|result| result.status == ShellStatus::Failed)
                .map(|result| result.shell.clone())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        if shells.is_empty() {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::NoFailedShells));
            return;
        }
        let origin = screen_token(&self.screen);
        if self.jobs.start_with_lang(
            JobKind::SyncRetry(shells.clone()),
            self.root.clone(),
            self.lang,
        ) {
            self.sync_origin = Some(origin);
            self.set_status(
                StatusKind::Info,
                tr!(
                    self.lang,
                    Key::RetryingFailedShells,
                    shells.len(),
                    shells
                        .iter()
                        .map(|shell| shell.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        } else {
            self.set_status(StatusKind::Error, tr!(self.lang, Key::RetryWorkerFailed));
        }
    }

    pub fn start_doctor(&mut self) {
        if self.jobs.is_busy() {
            self.set_status(StatusKind::Warning, tr!(self.lang, Key::SyncJobBusy));
            return;
        }
        if !matches!(self.screen, Screen::Doctor(_)) {
            self.screen = Screen::Doctor(DoctorState {
                findings: Vec::new(),
                selected: 0,
                scroll: 0,
                busy: true,
                error: None,
            });
        } else if let Screen::Doctor(state) = &mut self.screen {
            state.busy = true;
            state.error = None;
        }
        if self
            .jobs
            .start_with_lang(JobKind::Doctor, self.root.clone(), self.lang)
        {
            self.set_status(StatusKind::Info, tr!(self.lang, Key::RunningDiagnostics));
        } else if let Screen::Doctor(state) = &mut self.screen {
            state.busy = false;
            state.error = Some(tr!(self.lang, Key::DoctorWorkerFailed).to_string());
        }
        self.dirty = true;
    }

    pub fn poll_jobs(&mut self) {
        self.maybe_show_shell_notice();
        if let Some(outcome) = self.jobs.try_recv() {
            self.apply_job_outcome(outcome);
        }
        self.finish_pending_quit();
        if !self.should_quit {
            // Notices deferred while a job was busy become visible once the
            // job result has been applied.
            self.maybe_show_shell_notice();
        }
    }

    fn finish_pending_quit(&mut self) {
        if !self.quit_after_jobs || self.jobs.is_busy() {
            return;
        }
        self.quit_after_jobs = false;
        if self.modal.is_some() {
            // A dialog opened while waiting must not disappear in an exit.
            self.set_status(StatusKind::Info, tr!(self.lang, Key::QuitCancelled));
            return;
        }
        if self.has_unsaved_draft() {
            // Re-run the quit ladder: with the job finished this opens the
            // unsaved-draft confirmation instead of discarding new work.
            self.request_quit();
            return;
        }
        self.should_quit = true;
    }

    /// Applies a worker outcome. When Help is open the originating screen is
    /// kept behind it: the result updates that screen in place and Help stays
    /// on top, so a background job never yanks the user out of Help.
    fn apply_job_outcome(&mut self, outcome: data::JobOutcome) {
        // Every outcome (including abandoned and hidden-screen early returns)
        // must repaint so the busy indicator clears even without a key press.
        self.dirty = true;
        if matches!(self.screen, Screen::Help(_)) {
            if let Some(underlying) = self.help_returns.pop() {
                let help = std::mem::replace(&mut self.screen, underlying);
                self.apply_job_outcome_inner(outcome);
                self.help_returns
                    .push(std::mem::replace(&mut self.screen, help));
                return;
            }
        }
        self.apply_job_outcome_inner(outcome);
    }

    /// Visits the active screen and every screen suspended behind Help,
    /// SyncReport or the shell-setup panel.
    fn for_each_screen_mut(&mut self, mut visit: impl FnMut(&mut Screen)) {
        visit(&mut self.screen);
        for screen in &mut self.sync_report_returns {
            visit(screen);
        }
        if let Some(screen) = self.suspended.as_deref_mut() {
            visit(screen);
        }
        for screen in &mut self.help_returns {
            visit(screen);
        }
    }

    /// Clears in-flight state and records the failure on every Doctor/Import/
    /// Export/Uninstall screen (active or suspended). The active screen and
    /// status are handled by the caller.
    fn apply_worker_failure(&mut self, kind: &JobKind, message: &str) {
        let language = self.lang;
        let message = message.to_string();
        let doctor = matches!(kind, JobKind::Doctor);
        let import = matches!(
            kind,
            JobKind::ImportPreview { .. } | JobKind::ImportConfirm { .. }
        );
        let export = matches!(kind, JobKind::Export { .. });
        let uninstall = matches!(kind, JobKind::Uninstall { .. });
        self.for_each_screen_mut(|screen| match screen {
            Screen::Doctor(state) if doctor => {
                state.busy = false;
                state.error = Some(message.clone());
            }
            Screen::Import(state) if import => state.on_error(message.clone()),
            Screen::Export(state) if export => {
                state.busy = false;
                state.error = Some(message.clone());
            }
            Screen::Uninstall(state) if uninstall => {
                state.on_job_error(tr!(language, Key::UninstallJobFailed, &message).to_string());
            }
            _ => {}
        });
    }

    fn apply_job_outcome_inner(&mut self, outcome: data::JobOutcome) {
        // An abandoned read-only job (Esc on Import preview / Doctor) must
        // neither pop a result nor overwrite the current screen or status.
        let abandoned = std::mem::take(&mut self.abandoned_read_only);
        if abandoned
            && matches!(
                &outcome.kind,
                JobKind::ImportPreview { .. } | JobKind::Doctor
            )
        {
            return;
        }
        let job_kind = outcome.kind.clone();
        let retried = matches!(&outcome.kind, JobKind::SyncRetry(_));
        let auto_reason = match &outcome.kind {
            JobKind::AutoSync { reason, .. } | JobKind::AutoSyncAll { reason } => {
                Some(reason.clone())
            }
            _ => None,
        };
        let sync_origin = if matches!(
            &outcome.kind,
            JobKind::Sync
                | JobKind::SyncRetry(_)
                | JobKind::AutoSync { .. }
                | JobKind::AutoSyncAll { .. }
        ) {
            self.sync_origin.take()
        } else {
            None
        };
        let failed_write_job = outcome.kind.is_write_job();
        let failed_write_save = matches!(&outcome.kind, JobKind::WriteSave { .. });
        match outcome.result {
            JobResult::Sync(Ok(run)) => {
                let failed = run.failed();
                let count = run.results.len();
                let loader_missing = run
                    .results
                    .iter()
                    .filter(|result| !result.loader_installed)
                    .map(|result| result.shell.as_str().to_string())
                    .collect::<Vec<_>>();
                if let Some(reason_code) = auto_reason {
                    let reason = i18n::reason_label(self.lang, &reason_code);
                    self.reload();
                    let current = screen_token(&self.screen);
                    let replace_in_place =
                        matches!(self.screen, Screen::Browse | Screen::SyncReport(_))
                            && sync_origin.is_none_or(|origin| origin == current);
                    let report = SyncReportState {
                        run,
                        scroll: 0,
                        retry: false,
                        auto: Some(reason_code),
                    };
                    if matches!(self.screen, Screen::BulkResult(_)) {
                        if let Screen::BulkResult(state) = &mut self.screen {
                            state.sync = if failed {
                                tr!(self.lang, Key::BulkSyncFailed).to_string()
                            } else if !loader_missing.is_empty() {
                                tr!(
                                    self.lang,
                                    Key::BulkSyncLoaderMissing,
                                    count,
                                    loader_missing.join(", ")
                                )
                            } else {
                                tr!(self.lang, Key::BulkSyncCompleted, count)
                            };
                        }
                        self.stashed_sync_report = Some(report);
                        if failed {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::AutoSyncAfterReasonFailed, reason),
                            );
                        } else if !loader_missing.is_empty() {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(
                                    self.lang,
                                    Key::AutoSyncAfterReasonLoaderMissing,
                                    reason,
                                    count,
                                    loader_missing.join(", ")
                                ),
                            );
                        } else {
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::AutoSyncAfterReasonSynced, reason, count),
                            );
                        }
                    } else if replace_in_place {
                        self.stashed_sync_report = None;
                        self.screen = Screen::SyncReport(report);
                        if failed {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::AutoSyncAfterReasonFailed, reason),
                            );
                        } else if !loader_missing.is_empty() {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(
                                    self.lang,
                                    Key::AutoSyncAfterReasonLoaderMissing,
                                    reason,
                                    count,
                                    loader_missing.join(", ")
                                ),
                            );
                        } else {
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::AutoSyncAfterReasonSynced, reason, count),
                            );
                        }
                    } else {
                        // Completed away from the screen that started it (or
                        // on the Import screen): keep the user's screen and
                        // stash the report for F6.
                        self.stashed_sync_report = Some(report);
                        if failed {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::SyncFailedAway),
                            );
                        } else if !loader_missing.is_empty() {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::SyncLoaderWarningAway),
                            );
                        } else {
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::SyncFinishedAway),
                            );
                        }
                    }
                    self.dirty = true;
                    return;
                }
                let editor_open = matches!(self.screen, Screen::Editor(_));
                let current = screen_token(&self.screen);
                let same_view = sync_origin.is_none_or(|origin| origin == current);
                self.reload();
                let report = SyncReportState {
                    run,
                    scroll: 0,
                    retry: retried,
                    auto: None,
                };
                if editor_open {
                    // Never discard an unsaved draft because a background job
                    // happened to finish. Keep the editor; the report is
                    // stashed for F6 and summarized in the status line.
                    self.stashed_sync_report = Some(report);
                    let base = if failed {
                        tr!(self.lang, Key::SyncFailedEditorKept).to_string()
                    } else {
                        tr!(self.lang, Key::SyncedEditorKept, count).to_string()
                    };
                    let hint = tr!(self.lang, Key::SyncReportStashHint);
                    self.set_status(
                        if failed {
                            StatusKind::Warning
                        } else {
                            StatusKind::Success
                        },
                        format!("{base} {hint}"),
                    );
                } else if same_view {
                    self.stashed_sync_report = None;
                    self.screen = Screen::SyncReport(report);
                    if failed {
                        self.set_status(
                            StatusKind::Warning,
                            if retried {
                                tr!(self.lang, Key::RetryFailedReloadManual)
                            } else {
                                tr!(self.lang, Key::SyncFailedReloadManual)
                            },
                        );
                    } else if retried {
                        self.set_status(
                            StatusKind::Success,
                            tr!(self.lang, Key::RetriedFailedShells, count),
                        );
                    } else {
                        self.set_status(
                            StatusKind::Success,
                            tr!(self.lang, Key::SyncedShells, count),
                        );
                    }
                } else {
                    // The user moved to another screen while the sync ran:
                    // keep that screen/state and offer the report on F6.
                    self.stashed_sync_report = Some(report);
                    let message = if failed {
                        tr!(self.lang, Key::SyncFailedAway)
                    } else {
                        tr!(self.lang, Key::SyncFinishedAway)
                    };
                    self.set_status(
                        if failed {
                            StatusKind::Warning
                        } else {
                            StatusKind::Success
                        },
                        message,
                    );
                }
            }
            JobResult::Sync(Err(error)) => {
                if let Some(reason) = auto_reason {
                    let reason = i18n::reason_label(self.lang, &reason);
                    if let Screen::BulkResult(state) = &mut self.screen {
                        state.sync = tr!(self.lang, Key::BulkSyncError, &error);
                    }
                    self.set_status(
                        StatusKind::Error,
                        tr!(self.lang, Key::AutoSyncFailedAfterCommit, reason, error),
                    );
                } else {
                    self.set_status(
                        StatusKind::Error,
                        tr!(self.lang, Key::SyncFailedError, error),
                    );
                }
            }
            JobResult::Doctor(result) => {
                let on_origin = matches!(self.screen, Screen::Doctor(_));
                if !on_origin {
                    // The user moved away (F6/stashed report/Help layers).
                    // Write the outcome into every suspended Doctor screen so
                    // returning shows findings/errors, without touching the
                    // active screen or status bar.
                    self.for_each_screen_mut(|screen| {
                        if let Screen::Doctor(state) = screen {
                            match &result {
                                Ok(findings) => {
                                    state.findings = findings.clone();
                                    state.selected = 0;
                                    state.scroll = 0;
                                    state.busy = false;
                                    state.error = None;
                                }
                                Err(error) => {
                                    state.busy = false;
                                    state.error = Some(error.clone());
                                }
                            }
                        }
                    });
                    return;
                }
                match result {
                    Ok(findings) => {
                        if let Screen::Doctor(state) = &mut self.screen {
                            state.findings = findings;
                            state.selected = 0;
                            state.scroll = 0;
                            state.busy = false;
                            state.error = None;
                        }
                        let count = match &self.screen {
                            Screen::Doctor(state) => state.findings.len(),
                            _ => 0,
                        };
                        self.set_status(
                            StatusKind::Info,
                            tr!(self.lang, Key::DoctorFinished, count),
                        );
                    }
                    Err(error) => {
                        if let Screen::Doctor(state) = &mut self.screen {
                            state.busy = false;
                            state.error = Some(error.clone());
                        }
                        self.set_status(
                            StatusKind::Error,
                            tr!(self.lang, Key::DoctorFailedStatus, error),
                        );
                    }
                }
            }
            JobResult::ImportPreview(result) => {
                let counts = match &result {
                    Ok(report) => Some((
                        report.imported.len(),
                        report.skipped.len(),
                        report.unsupported.len(),
                        report.warnings.len(),
                    )),
                    Err(_) => None,
                };
                let on_origin = matches!(self.screen, Screen::Import(_));
                if !on_origin {
                    // Update every suspended Import screen without switching
                    // or overwriting the active screen/status.
                    self.for_each_screen_mut(|screen| {
                        if let Screen::Import(state) = screen {
                            match &result {
                                Ok(report) => state.on_preview(report.clone()),
                                Err(error) => state.on_error(error.clone()),
                            }
                        }
                    });
                    return;
                }
                match result {
                    Ok(report) => {
                        if let Screen::Import(state) = &mut self.screen {
                            state.on_preview(report);
                        }
                        let counts = counts.expect("ok counts");
                        self.set_status(
                            StatusKind::Info,
                            tr!(
                                self.lang,
                                Key::ImportPreviewCounts,
                                counts.0,
                                counts.1,
                                counts.2,
                                counts.3
                            ),
                        );
                    }
                    Err(error) => {
                        if let Screen::Import(state) = &mut self.screen {
                            state.on_error(error.clone());
                        }
                        self.set_status(
                            StatusKind::Error,
                            tr!(self.lang, Key::ImportPreviewFailed, error),
                        );
                    }
                }
            }
            JobResult::ImportConfirm(Ok(report)) => {
                let counts = (
                    report.imported.len(),
                    report.skipped.len(),
                    report.unsupported.len(),
                    report.warnings.len(),
                );
                self.reload();
                self.for_each_screen_mut(|screen| {
                    if let Screen::Import(state) = screen {
                        state.on_confirmed(report.clone());
                    }
                });
                let suffix = if counts.0 > 0 {
                    self.auto_sync_full("import")
                } else {
                    tr!(self.lang, Key::NoImportedRecordsSyncSkipped).to_string()
                };
                self.set_status(
                    StatusKind::Success,
                    tr!(
                        self.lang,
                        Key::ImportedCountsStatus,
                        counts.0,
                        counts.1,
                        counts.2,
                        counts.3,
                        suffix
                    ),
                );
            }
            JobResult::ImportConfirm(Err(error)) => {
                self.for_each_screen_mut(|screen| {
                    if let Screen::Import(state) = screen {
                        state.on_error(error.clone());
                    }
                });
                self.set_status(StatusKind::Error, tr!(self.lang, Key::ImportFailed, error));
            }
            JobResult::Export(Ok(summary)) => {
                self.for_each_screen_mut(|screen| {
                    if let Screen::Export(state) = screen {
                        state.on_result(summary.clone());
                    }
                });
                self.set_status(
                    StatusKind::Success,
                    tr!(
                        self.lang,
                        Key::ExportedStatus,
                        summary.count,
                        summary.path.display(),
                        summary.format
                    ),
                );
            }
            JobResult::Export(Err(error)) => {
                self.for_each_screen_mut(|screen| {
                    if let Screen::Export(state) = screen {
                        state.on_error(error.clone());
                    }
                });
                self.set_status(StatusKind::Error, tr!(self.lang, Key::ExportFailed, error));
            }
            JobResult::Snapshot(Ok(bundle)) => {
                let editor_open = matches!(self.screen, Screen::Editor(_));
                self.apply_snapshot_bundle(*bundle);
                self.external_pending = true;
                self.last_refresh = Instant::now();
                if editor_open {
                    self.set_status(
                        StatusKind::Warning,
                        tr!(self.lang, Key::ChangedExternalSavingAsks),
                    );
                } else {
                    self.set_status(
                        StatusKind::Info,
                        tr!(self.lang, Key::ChangedExternalListRefreshed),
                    );
                }
            }
            JobResult::Snapshot(Err(error)) => {
                self.set_status(StatusKind::Error, tr!(self.lang, Key::RefreshFailed, error));
            }
            JobResult::Write(write) => {
                let data::WriteJobOutcome {
                    seq,
                    outcome,
                    snapshot,
                } = *write;
                if seq == self.write_seq {
                    let refresh_view = !matches!(
                        &outcome,
                        data::WriteOutcome::SavePreflight { .. }
                            | data::WriteOutcome::SaveConfigError(_)
                            | data::WriteOutcome::SavePreflightError(_)
                    );
                    if let Some(bundle) = snapshot {
                        self.apply_snapshot_bundle(bundle);
                    } else if refresh_view {
                        self.reload();
                    }
                    match outcome {
                        data::WriteOutcome::SaveSaved { saved, affected } => {
                            self.saving = false;
                            if self.editor_for_save_result().is_some() {
                                self.screen = Screen::Browse;
                            }
                            let name = saved.name.clone();
                            let revision = saved.revision;
                            let suffix = self.auto_sync_after_write(&affected, "save");
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::SavedStatus, name, revision, suffix),
                            );
                        }
                        data::WriteOutcome::SavePreflight { problems, shells } => {
                            self.saving = false;
                            let message = problems
                                .iter()
                                .map(|problem| i18n::readiness_problem_message(self.lang, problem))
                                .collect::<Vec<_>>()
                                .join("; ");
                            if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                                editor.error =
                                    Some(DraftError::new(Some(Field::Shells), message.clone()));
                            }
                            self.modal = Some(Modal::ShellPreflight { problems, shells });
                            self.modal_scroll = 0;
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::PreflightBlockedStatus, message),
                            );
                        }
                        data::WriteOutcome::SaveConfigError(error) => {
                            self.saving = false;
                            if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                            }
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::ConfigReadForPreflightFailed, error),
                            );
                        }
                        data::WriteOutcome::SavePreflightError(error) => {
                            self.saving = false;
                            if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                            }
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::PreflightFailed, error),
                            );
                        }
                        data::WriteOutcome::SaveConflict {
                            message,
                            current,
                            base,
                        } => {
                            self.saving = false;
                            let current = if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                                match current {
                                    Some(current) => {
                                        editor.conflict_revision = Some(current.revision);
                                        Some(current)
                                    }
                                    None => None,
                                }
                            } else {
                                None
                            };
                            if let Some(current) = current {
                                self.modal = Some(Modal::Conflict { base, current });
                                self.modal_scroll = 0;
                            }
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::ConflictNotSaved, message),
                            );
                        }
                        data::WriteOutcome::SaveNotFound { message } => {
                            self.saving = false;
                            let name = if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                                editor.error = None;
                                editor.draft.name.clone()
                            } else {
                                message
                            };
                            self.modal = Some(Modal::Deleted { name: name.clone() });
                            self.modal_scroll = 0;
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::DeletedExternallyRecreate, name),
                            );
                        }
                        data::WriteOutcome::SaveError { field, message } => {
                            self.saving = false;
                            if let Some(editor) = self.editor_for_save_result() {
                                editor.saving = false;
                                editor.error = Some(DraftError::new(field, message.clone()));
                            }
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotSaved, message),
                            );
                        }
                        data::WriteOutcome::DeleteDone { name, affected } => {
                            let suffix = self.auto_sync_after_write(&affected, "delete");
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::DeletedStatus, name, suffix),
                            );
                        }
                        data::WriteOutcome::DeleteNoOp => {
                            self.set_status(
                                StatusKind::Warning,
                                tr!(self.lang, Key::AliasAlreadyDeleted),
                            );
                        }
                        data::WriteOutcome::DeleteConflict(message) => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotDeletedConflict, message),
                            );
                        }
                        data::WriteOutcome::DeleteError(error) => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotDeleted, error),
                            );
                        }
                        data::WriteOutcome::RenameDone {
                            old_name,
                            saved,
                            affected,
                        } => {
                            let suffix = self.auto_sync_after_write(&affected, "rename");
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::RenamedStatus, old_name, saved.name, suffix),
                            );
                        }
                        data::WriteOutcome::RenameConflict(message) => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotRenamedConflict, message),
                            );
                        }
                        data::WriteOutcome::RenameNotFound => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotRenamedDeleted),
                            );
                        }
                        data::WriteOutcome::RenameError(error) => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotRenamed, error),
                            );
                        }
                        data::WriteOutcome::ToggleDone { saved, affected } => {
                            let suffix = self.auto_sync_after_write(
                                &affected,
                                if saved.enabled { "enable" } else { "disable" },
                            );
                            let word = if saved.enabled {
                                tr!(self.lang, Key::EnableWord)
                            } else {
                                tr!(self.lang, Key::DisableWord)
                            };
                            self.set_status(
                                StatusKind::Success,
                                tr!(self.lang, Key::ToggleStatus, word, saved.name, suffix),
                            );
                        }
                        data::WriteOutcome::ToggleError(error) => {
                            self.set_status(
                                StatusKind::Error,
                                tr!(self.lang, Key::NotChanged, error),
                            );
                        }
                    }
                }
            }
            JobResult::WorkerFailed(message) => {
                if failed_write_job {
                    self.saving = false;
                    if failed_write_save {
                        // Only a save owns/restores the editor; a failed
                        // delete/rename/toggle must not switch the user away
                        // from an open sync report or restore a suspended one.
                        if let Some(editor) = self.editor_for_save_result() {
                            editor.saving = false;
                        }
                    } else if let Screen::Editor(editor) = &mut self.screen {
                        editor.saving = false;
                    }
                }
                self.apply_worker_failure(&job_kind, &message);
                self.reattach_database_after_uninstall();
                self.set_status(
                    StatusKind::Error,
                    tr!(self.lang, Key::BackgroundJobFailed, message),
                );
            }
            JobResult::Uninstall(result) => match result {
                Ok(report) => {
                    let detached_after =
                        self.database_detached && !self.root.join("aliases.db").exists();
                    self.reattach_database_after_uninstall();
                    let success = report.is_success();
                    let removed_blocks = report.removed_loader_blocks.len();
                    let removed_files = report.removed_files.len();
                    let errors = report.errors.len();
                    self.reload();
                    self.for_each_screen_mut(|screen| {
                        if let Screen::Uninstall(state) = screen {
                            state.on_result(report.clone());
                        }
                    });
                    if success {
                        self.set_status(
                            StatusKind::Success,
                            tr!(
                                self.lang,
                                Key::UninstallCompletedStatus,
                                removed_blocks,
                                removed_files
                            ),
                        );
                    } else {
                        self.set_status(
                            StatusKind::Warning,
                            tr!(self.lang, Key::UninstallCompletedWithErrorsStatus, errors),
                        );
                    }
                    // After a purge the placeholder stays until the user leaves
                    // the result screen; the snapshot is already empty.
                    if detached_after {
                        self.external_pending = false;
                    }
                    self.start_shell_scan();
                }
                Err(error) => {
                    self.reattach_database_after_uninstall();
                    self.reload();
                    let message = tr!(self.lang, Key::UninstallJobFailed, &error).to_string();
                    self.for_each_screen_mut(|screen| {
                        if let Screen::Uninstall(state) = screen {
                            state.on_job_error(message.clone());
                        }
                    });
                    self.set_status(
                        StatusKind::Error,
                        tr!(self.lang, Key::UninstallJobFailed, error),
                    );
                    self.start_shell_scan();
                }
            },
            JobResult::Loader(result) => match result {
                Ok(outcome) => {
                    self.reload();
                    let word = if outcome.changed {
                        tr!(self.lang, Key::LoaderUpdated)
                    } else {
                        tr!(self.lang, Key::LoaderUnchanged)
                    };
                    self.set_status(
                        StatusKind::Success,
                        tr!(
                            self.lang,
                            Key::LoaderOperationStatus,
                            outcome.shell,
                            word,
                            outcome.target.display()
                        ),
                    );
                }
                Err(error) => {
                    self.set_status(
                        StatusKind::Error,
                        tr!(self.lang, Key::LoaderOperationFailed, error),
                    );
                }
            },
        }
        self.dirty = true;
    }
}

/// Canonical, deduplicated union used by auto-sync after updates.
fn union_shells(left: &[ShellKind], right: &[ShellKind]) -> Vec<ShellKind> {
    SUPPORTED_SHELLS
        .iter()
        .filter(|kind| left.contains(kind) || right.contains(kind))
        .cloned()
        .collect()
}

/// Scrolls just enough to keep the selected Doctor finding (its whole wrapped
/// block) inside the viewport.
fn reveal_doctor_selection(
    state: &mut DoctorState,
    ranges: &[(usize, usize)],
    metrics: ScrollMetrics,
) {
    let Some(&(start, height)) = ranges.get(state.selected) else {
        state.scroll = state.scroll.min(metrics.max_scroll);
        return;
    };
    let height = height.max(1);
    let viewport = metrics.height.max(1);
    let mut scroll = state.scroll as usize;
    if start < scroll {
        scroll = start;
    } else if start + height > scroll + viewport {
        scroll = start + height - viewport;
    }
    state.scroll = scroll.min(metrics.max_scroll as usize) as u16;
}

/// After a page scroll, moves the selection to a finding still fully visible
/// in the viewport so the highlighted item never disappears off-screen.
fn sync_doctor_selection_to_viewport(
    state: &mut DoctorState,
    ranges: &[(usize, usize)],
    metrics: ScrollMetrics,
) {
    state.scroll = state.scroll.min(metrics.max_scroll);
    if ranges.is_empty() {
        return;
    }
    let scroll = state.scroll as usize;
    let viewport = metrics.height.max(1);
    let end = scroll + viewport;
    let fully_visible = |index: usize| {
        ranges.get(index).is_some_and(|&(start, height)| {
            let height = height.max(1);
            start >= scroll && start + height <= end
        })
    };
    if fully_visible(state.selected) {
        return;
    }
    let fully = ranges
        .iter()
        .enumerate()
        .filter(|(_, &(start, height))| start >= scroll && start + height.max(1) <= end)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if let Some(&index) = fully.first() {
        state.selected = index;
        return;
    }
    if let Some(index) = ranges
        .iter()
        .position(|&(start, height)| start < end && start + height.max(1) > scroll)
    {
        state.selected = index;
    }
}

enum DoctorAction {
    Back,
    Quit,
    Sync,
    Rescan,
}

enum ScrollAction {
    None,
    Back,
    Quit,
}

fn scroll_event(key: &KeyEvent, scroll: &mut u16, metrics: ScrollMetrics) -> ScrollAction {
    let max = metrics.max_scroll;
    let page = metrics.height.max(1) as u16;
    match key.code {
        KeyCode::Esc => return ScrollAction::Back,
        KeyCode::Char('q') => return ScrollAction::Quit,
        KeyCode::Char('j') | KeyCode::Down => {
            *scroll = scroll.saturating_add(1).min(max);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            *scroll = scroll.saturating_sub(1).min(max);
        }
        KeyCode::PageDown => {
            *scroll = scroll.saturating_add(page).min(max);
        }
        KeyCode::PageUp => {
            *scroll = scroll.saturating_sub(page).min(max);
        }
        KeyCode::Home | KeyCode::Char('g') => *scroll = 0,
        KeyCode::End | KeyCode::Char('G') => *scroll = max,
        _ => {}
    }
    *scroll = (*scroll).min(max);
    ScrollAction::None
}

#[allow(dead_code)]
pub fn sort_label(field: SortField) -> &'static str {
    sort_label_in(Language::En, field)
}

pub fn sort_label_in(language: Language, field: SortField) -> &'static str {
    let key = match field {
        SortField::Name => Key::SortName,
        SortField::UpdatedAt => Key::SortUpdatedAt,
        SortField::CreatedAt => Key::SortCreatedAt,
        SortField::TargetType => Key::SortTargetType,
        SortField::Enabled => Key::SortEnabled,
    };
    key.text(language)
}

#[allow(dead_code)]
pub fn filter_summary(filter: &FilterState) -> String {
    filter_summary_in(Language::En, filter)
}

pub fn filter_summary_in(language: Language, filter: &FilterState) -> String {
    filter_summary_with_counts_in(language, filter, &BTreeMap::new())
}

/// Filter summary with the shared per-tag counts appended to each active tag
/// (`tags: git(2),work(1)`). The header uses this; callers without counts get
/// plain tag names.
pub fn filter_summary_with_counts_in(
    language: Language,
    filter: &FilterState,
    counts: &BTreeMap<String, usize>,
) -> String {
    let mut parts = Vec::new();
    if !filter.input.is_empty() {
        parts.push(tr!(
            language,
            Key::FilterSearch,
            text::one_line(filter.input.value())
        ));
    }
    if !filter.tags.is_empty() {
        let tags = filter
            .tags
            .iter()
            .map(|tag| match counts.get(tag) {
                Some(count) => format!("{}({})", text::one_line(tag), count),
                None if !counts.is_empty() => format!("{}(0)", text::one_line(tag)),
                None => text::one_line(tag),
            })
            .collect::<Vec<_>>()
            .join(",");
        parts.push(tr!(language, Key::FilterTags, tags));
    }
    let descending = if filter.descending {
        tr!(language, Key::FilterDescendingSuffix).to_string()
    } else {
        String::new()
    };
    parts.push(tr!(
        language,
        Key::FilterSort,
        sort_label_in(language, filter.sort),
        descending
    ));
    if filter.fuzzy {
        parts.push(tr!(language, Key::FilterFuzzy).to_string());
    }
    parts.join(tr!(language, Key::FilterSummarySeparator))
}

fn field_label_or_record(language: Language, field: Option<Field>) -> String {
    field
        .map(|field| field.label_in(language).to_string())
        .unwrap_or_else(|| tr!(language, Key::RecordFallback).to_string())
}

/// Static help text. It documents the target-type semantics the editor renders
/// so the two cannot drift.
#[allow(dead_code)]
pub fn help_lines() -> Vec<String> {
    help_lines_in(Language::En)
}

pub fn help_lines_in(language: Language) -> Vec<String> {
    let mut lines = vec![
        tr!(language, Key::HelpLineTitle).to_string(),
        String::new(),
        tr!(language, Key::HelpLineBrowse).to_string(),
        tr!(language, Key::HelpLineBrowse1).to_string(),
        tr!(language, Key::HelpLineBrowse2).to_string(),
        tr!(language, Key::HelpLineBrowse3).to_string(),
        tr!(language, Key::HelpLineBrowse4).to_string(),
        tr!(language, Key::HelpLineBrowse5).to_string(),
        tr!(language, Key::HelpLineBrowse6).to_string(),
        tr!(language, Key::HelpLineBrowse7).to_string(),
        tr!(language, Key::HelpLineBrowse8).to_string(),
        tr!(language, Key::HelpLineBrowse9).to_string(),
        tr!(language, Key::HelpLineBrowse10).to_string(),
        String::new(),
        tr!(language, Key::HelpLineBulk).to_string(),
        tr!(language, Key::HelpLineBulk1).to_string(),
        tr!(language, Key::HelpLineBulk2).to_string(),
        tr!(language, Key::HelpLineBulk3).to_string(),
        String::new(),
        tr!(language, Key::HelpLineEdit).to_string(),
        tr!(language, Key::HelpLineEdit1).to_string(),
        tr!(language, Key::HelpLineEdit2).to_string(),
        tr!(language, Key::HelpLineEdit3).to_string(),
        tr!(language, Key::HelpLineEdit4).to_string(),
        tr!(language, Key::HelpLineEdit5).to_string(),
        tr!(language, Key::HelpLineEdit6).to_string(),
        String::new(),
        tr!(language, Key::HelpLinePreview).to_string(),
        tr!(language, Key::HelpLinePreview1).to_string(),
        tr!(language, Key::HelpLinePreview2).to_string(),
        tr!(language, Key::HelpLinePreview3).to_string(),
        tr!(language, Key::HelpLinePreview4).to_string(),
        String::new(),
        tr!(language, Key::HelpLineImport).to_string(),
        tr!(language, Key::HelpLineImport1).to_string(),
        tr!(language, Key::HelpLineImport2).to_string(),
        tr!(language, Key::HelpLineImport3).to_string(),
        tr!(language, Key::HelpLineImport4).to_string(),
        tr!(language, Key::HelpLineImport5).to_string(),
        tr!(language, Key::HelpLineImport6).to_string(),
        tr!(language, Key::HelpLineImport7).to_string(),
        String::new(),
        tr!(language, Key::HelpLineShell).to_string(),
        tr!(language, Key::HelpLineShell1).to_string(),
        tr!(language, Key::HelpLineShell2).to_string(),
        tr!(language, Key::HelpLineShell3).to_string(),
        tr!(language, Key::HelpLineShell4).to_string(),
        tr!(language, Key::HelpLineShell5).to_string(),
        tr!(language, Key::HelpLineShell6).to_string(),
        tr!(language, Key::HelpLineShell7).to_string(),
        tr!(language, Key::HelpLineShell8).to_string(),
        String::new(),
        tr!(language, Key::HelpLineTargetTypes).to_string(),
    ];
    for target in crate::model::target_type_choices() {
        lines.push(format!(
            "  {:<20} {}",
            crate::model::target_type_label_in(language, &target),
            crate::model::target_type_semantics_in(language, &target)
        ));
    }
    lines.extend([
        String::new(),
        tr!(language, Key::HelpLineStatusLayers).to_string(),
        tr!(language, Key::HelpLineStatus1).to_string(),
        tr!(language, Key::HelpLineStatus2).to_string(),
        tr!(language, Key::HelpLineStatus3).to_string(),
        String::new(),
        tr!(language, Key::HelpLineNotes).to_string(),
        tr!(language, Key::HelpLineNotes1).to_string(),
        tr!(language, Key::HelpLineNotes2).to_string(),
        tr!(language, Key::HelpLineNotes3).to_string(),
        tr!(language, Key::HelpLineNotes4).to_string(),
        tr!(language, Key::HelpLineNotes5).to_string(),
        tr!(language, Key::HelpLineNotes6).to_string(),
        tr!(language, Key::HelpLineNotes7).to_string(),
        tr!(language, Key::HelpLineNotes8).to_string(),
        tr!(language, Key::HelpLineNotes9).to_string(),
        String::new(),
        tr!(language, Key::HelpLineUninstall).to_string(),
        tr!(language, Key::HelpLineUninstall1).to_string(),
        tr!(language, Key::HelpLineUninstall2).to_string(),
    ]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_export::{ExportPhase, ImportPhase};
    use crate::model::{visible_fields, Field};
    use aliasmgr_core::bulk::BulkSkipReason;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-tui-app-{label}-{}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::SeqCst),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        // Alias-write tests need a loadable target shell, otherwise the strict
        // add/edit preflight (correctly) refuses every save. Auto-sync is off so
        // existing tests stay deterministic; auto-sync has dedicated tests.
        let paths = AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.runtime.auto_sync = false;
        config.save(&paths).unwrap();
        aliasmgr_core::integration::install_loader(&paths, "bash").unwrap();
        root
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn seed(app: &App, name: &str, executable: &str) -> AliasRecord {
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: name.into(),
                executable: executable.into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap()
    }

    fn app_with_two() -> (PathBuf, App) {
        let root = temp_root("two");
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        seed(&app, "ll", "ls");
        app.reload();
        (root, app)
    }

    #[test]
    fn startup_recovers_an_interrupted_sync_journal_under_the_sync_lock() {
        let root = temp_root("journal");
        std::fs::write(
            root.join("operation.journal"),
            "revision_from=0\nrevision_to=1\nstate=prepared\nbackups_json=[]\n",
        )
        .unwrap();
        let app = App::new(root.clone()).unwrap();
        assert!(!root.join("operation.journal").exists());
        assert!(app.status.text.contains("recovered an interrupted sync"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unknown_journal_state_is_surfaced_without_blocking_startup() {
        let root = temp_root("unknown-journal");
        std::fs::write(
            root.join("operation.journal"),
            "revision_from=0\nrevision_to=1\nstate=half-written\nbackups_json=[]\n",
        )
        .unwrap();
        let app = App::new(root.clone()).unwrap();
        assert!(app.status.text.contains("could not be recovered"));
        assert!(app.status.text.contains("unknown operation journal state"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_journal_is_surfaced_without_blocking_startup() {
        let root = temp_root("unreadable-journal");
        std::fs::create_dir(root.join("operation.journal")).unwrap();
        let app = App::new(root.clone()).unwrap();
        assert!(app.status.text.contains("could not be recovered"));
        assert!(app.status.text.contains("cannot inspect the journal"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_completed_sync_journal_is_left_alone_and_does_not_warn() {
        let root = temp_root("completed-journal");
        let path = root.join("operation.journal");
        std::fs::write(
            &path,
            "revision_from=1\nrevision_to=1\nstate=completed\nbackups_json=[]\n",
        )
        .unwrap();
        let app = App::new(root.clone()).unwrap();
        assert!(path.exists());
        assert!(!app.status.text.contains("recovered"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rename_modal_stays_bound_to_the_alias_it_was_opened_on() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('r')));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.set_value("renamed");
        }
        // Another front end deletes the record. The poll refreshes the list and
        // the selection falls onto the remaining alias.
        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other).delete("gs").unwrap();
        app.last_external_check = Instant::now() - Duration::from_secs(5);
        app.poll_external_changes();
        wait_for_jobs(&mut app);
        assert_eq!(app.selected_alias().unwrap().name, "ll");
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let names = app
            .snapshot
            .aliases
            .iter()
            .map(|alias| alias.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["ll"]);
        assert!(app.status.text.contains("not renamed"));
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sync_completion_keeps_an_open_editor_and_its_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "unsaved draft".into();
        }
        let revision = app.snapshot.revision;
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        let Screen::Editor(editor) = &app.screen else {
            panic!("sync completion replaced the open editor");
        };
        assert_eq!(editor.draft.description, "unsaved draft");
        assert!(app.status.text.contains("editor kept"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_deletion_while_editing_offers_discard_or_recreate() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "kept".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other).delete("gs").unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::Deleted { .. })));
        app.handle_key(key(KeyCode::Char('d')));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .is_none());
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_deletion_can_be_recreated_from_the_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "recreated carefully".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other).delete("gs").unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::Deleted { .. })));
        app.handle_key(key(KeyCode::Char('r')));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        let restored = AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .expect("recreated alias");
        assert_eq!(restored.description, "recreated carefully");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_s_in_browse_does_not_start_a_background_sync() {
        let (root, mut app) = app_with_two();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(!app.jobs.is_busy());
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.modal.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn wait_for_jobs(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.poll_jobs();
            if !app.jobs.is_busy() {
                break;
            }
            assert!(Instant::now() < deadline, "background job did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Polls until the in-flight background write has been applied. If that
    /// write starts an auto-sync, the helper stops while the auto-sync runs.
    fn wait_for_write_result(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.poll_jobs();
            if !matches!(
                app.jobs.running(),
                Some(
                    JobKind::WriteSave { .. }
                        | JobKind::WriteDelete { .. }
                        | JobKind::WriteRename { .. }
                        | JobKind::WriteToggle { .. }
                )
            ) {
                break;
            }
            assert!(Instant::now() < deadline, "write job did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn type_path(app: &mut App, path: &std::path::Path) {
        for character in path.to_string_lossy().chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
    }

    fn select_name(app: &mut App, name: &str) {
        let position = app
            .visible
            .iter()
            .position(|index| app.snapshot.aliases[*index].name == name)
            .unwrap_or_else(|| panic!("alias {name} is not visible"));
        app.selected = position;
    }

    fn set_rename_input(app: &mut App, value: &str) {
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.set_value(value);
        } else {
            panic!("rename modal");
        }
        // Trigger the live validation path, as a real key event would.
        app.handle_key(key(KeyCode::End));
    }

    fn rename_error(app: &App) -> Option<String> {
        match &app.modal {
            Some(Modal::Rename { error, .. }) => error.clone(),
            _ => None,
        }
    }

    #[test]
    fn per_alias_preview_ignores_an_unrelated_missing_target() {
        let root = temp_root("preview-per-alias");
        let mut app = App::new(root.clone()).unwrap();
        let service = AliasService::new(&app.database);
        service
            .create(AliasRecord {
                name: "good".into(),
                executable: "tool".into(),
                fixed_args: vec!["status".into()],
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        service
            .create(AliasRecord {
                name: "zz-bad".into(),
                executable: "/definitely/missing/tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        app.reload();
        select_name(&mut app, "good");
        app.handle_key(key(KeyCode::Char('p')));
        let Screen::Preview(state) = &app.screen else {
            panic!("preview");
        };
        assert_eq!(state.mode, PreviewMode::Alias);
        assert!(state.error.is_none(), "{:?}", state.error);
        assert!(state.body.contains("good"));
        assert!(!state.body.contains("zz-bad"));

        // The whole-file fallback is explicit and may show the unrelated error.
        app.handle_key(key(KeyCode::Char('f')));
        let Screen::Preview(state) = &app.screen else {
            panic!("preview");
        };
        assert_eq!(state.mode, PreviewMode::File);
        assert!(state
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("target is missing"));
        app.handle_key(key(KeyCode::Char('f')));
        let Screen::Preview(state) = &app.screen else {
            panic!("preview");
        };
        assert_eq!(state.mode, PreviewMode::Alias);
        assert!(state.error.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn retry_after_partial_sync_targets_only_failed_shells() {
        let root = temp_root("retry-failed");
        let mut app = App::new(root.clone()).unwrap();
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: "gs".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        app.reload();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: vec![
                    aliasmgr_core::sync::ShellSyncOutcome {
                        shell: ShellKind::Bash,
                        status: ShellStatus::Ok,
                        error: None,
                        error_code: None,
                        generated_path: root.join("generated/bash.sh"),
                        loader_installed: true,
                        loader_error_code: None,
                    },
                    aliasmgr_core::sync::ShellSyncOutcome {
                        shell: ShellKind::Zsh,
                        status: ShellStatus::Failed,
                        error: Some("synthetic failure".into()),
                        error_code: Some("sync_failed".into()),
                        generated_path: root.join("generated/zsh.sh"),
                        loader_installed: true,
                        loader_error_code: None,
                    },
                ],
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.handle_key(key(KeyCode::Char('r')));
        assert!(app.jobs.is_busy());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.poll_jobs();
            if !app.jobs.is_busy() {
                break;
            }
            assert!(Instant::now() < deadline, "retry did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
        let Screen::SyncReport(state) = &app.screen else {
            panic!("sync report");
        };
        assert!(state.retry);
        assert_eq!(state.run.results.len(), 1);
        assert_eq!(state.run.results[0].shell, ShellKind::Zsh);
        assert!(!root.join("generated/bash.sh").exists());
        assert!(root.join("generated/zsh.sh").exists());
        assert!(app
            .status
            .text
            .contains("successful shells were not rewritten"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn subset_retry_keeps_database_integrity_with_the_tui_connection_open() {
        let root = temp_root("retry-integrity");
        let mut app = App::new(root.clone()).unwrap();
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: "gs".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        app.reload();
        let failed = |shell: ShellKind| aliasmgr_core::sync::ShellSyncOutcome {
            shell,
            status: ShellStatus::Failed,
            error: Some("synthetic failure".into()),
            error_code: Some("sync_failed".into()),
            generated_path: root.join("generated/zsh.sh"),
            loader_installed: true,
            loader_error_code: None,
        };
        // C3 reproduced WAL-reset corruption on SQLite 3.46 in exactly this
        // shape: the TUI connection stays open while the retry worker opens
        // another connection and checkpoints. The in-loop check below documents
        // the pre-exit "ok" C3 also saw; the corruption is produced at the final
        // connection close/WAL reset, so the post-close check after `drop(app)`
        // is the regression assertion.
        for _ in 0..3 {
            app.screen = Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: vec![
                        aliasmgr_core::sync::ShellSyncOutcome {
                            shell: ShellKind::Bash,
                            status: ShellStatus::Ok,
                            error: None,
                            error_code: None,
                            generated_path: root.join("generated/bash.sh"),
                            loader_installed: true,
                            loader_error_code: None,
                        },
                        failed(ShellKind::Zsh),
                    ],
                },
                scroll: 0,
                retry: false,
                auto: None,
            });
            app.handle_key(key(KeyCode::Char('r')));
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                app.poll_jobs();
                if !app.jobs.is_busy() {
                    break;
                }
                assert!(Instant::now() < deadline, "retry did not finish");
                std::thread::sleep(Duration::from_millis(20));
            }
            let pre_exit_integrity: String = app
                .database
                .conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .unwrap();
            assert_eq!(pre_exit_integrity, "ok");
        }
        assert!(!root.join("generated/bash.sh").exists());
        assert!(root.join("generated/zsh.sh").exists());

        // Close the TUI connection (and every retry connection) before
        // inspecting the database. This is the shape C3 saw fail on 3.46:
        // integrity was ok before exit and malformed afterwards.
        drop(app);
        let reopened = Database::open_read_only(root.join("aliases.db")).unwrap();
        let post_close_integrity: String = reopened
            .conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(post_close_integrity, "ok");
        drop(reopened);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn retry_with_no_failed_shells_is_a_no_op() {
        let (root, mut app) = app_with_two();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.start_retry_failed();
        assert!(!app.jobs.is_busy());
        assert!(app.status.text.contains("no failed shells"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn manual_refresh_updates_timestamp_and_reports_external_changes() {
        let (root, mut app) = app_with_two();
        app.last_refresh = Instant::now() - Duration::from_secs(5);
        let before = app.last_refresh;
        app.manual_refresh();
        assert!(app.last_refresh > before);
        assert!(app.status.text.contains("no external changes"));

        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other)
            .create(AliasRecord {
                name: "newone".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        let before = app.last_refresh;
        app.handle_key(key(KeyCode::Char('R')));
        assert!(app.last_refresh > before);
        assert!(app.status.text.contains("external changes applied"));
        assert!(app
            .snapshot
            .aliases
            .iter()
            .any(|alias| alias.name == "newone"));
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn renaming_to_the_unchanged_name_is_a_no_op() {
        let (root, mut app) = app_with_two();
        let alias = AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .unwrap();
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char('r')));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.status.text.contains("no rename performed"));
        assert!(matches!(app.screen, Screen::Browse));
        let after = AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .unwrap();
        assert_eq!(after.revision, alias.revision);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rename_validation_blocks_invalid_reserved_duplicate_and_casefold_names() {
        let (root, mut app) = app_with_two();
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char('r')));

        set_rename_input(&mut app, "bad name");
        assert!(rename_error(&app).unwrap().contains("invalid alias name"));
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.modal, Some(Modal::Rename { .. })));
        assert!(AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .is_some());

        set_rename_input(&mut app, "ll");
        assert!(rename_error(&app).unwrap().contains("already exists"));
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.modal, Some(Modal::Rename { .. })));

        set_rename_input(&mut app, "gs2");
        assert!(rename_error(&app).is_none());
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(AliasService::new(&app.database)
            .get_by_name("gs2")
            .unwrap()
            .is_some());

        // PowerShell reserved and case-fold rules.
        {
            let service = AliasService::new(&app.database);
            service
                .create(AliasRecord {
                    name: "Build".into(),
                    executable: "tool".into(),
                    shells: vec![ShellKind::PowerShell7],
                    ..Default::default()
                })
                .unwrap();
            service
                .create(AliasRecord {
                    name: "other".into(),
                    executable: "tool".into(),
                    shells: vec![ShellKind::PowerShell7],
                    ..Default::default()
                })
                .unwrap();
        }
        app.reload();
        select_name(&mut app, "other");
        app.handle_key(key(KeyCode::Char('r')));
        set_rename_input(&mut app, "ls");
        assert!(rename_error(&app).unwrap().contains("reserved"));
        set_rename_input(&mut app, "BUILD");
        assert!(rename_error(&app).unwrap().contains("case-fold"));
        set_rename_input(&mut app, "renamed-ps");
        assert!(rename_error(&app).is_none());
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        assert!(AliasService::new(&app.database)
            .get_by_name("renamed-ps")
            .unwrap()
            .is_some());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn esc_clears_search_tag_sort_and_fuzzy_filters() {
        let (root, mut app) = app_with_two();
        // Search.
        app.handle_key(key(KeyCode::Char('/')));
        for character in "gs".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.visible.len(), 1);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.filter.input.is_empty());
        assert_eq!(app.visible.len(), 2);
        assert!(app.status.text.contains("filters cleared"));

        // Sort and fuzzy.
        app.handle_key(key(KeyCode::Char('o')));
        app.handle_key(key(KeyCode::Char('F')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        assert!(app.filter.fuzzy);
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.filter.sort, SortField::Name);
        assert!(!app.filter.fuzzy);
        assert!(!app.filter.descending);

        // Tag filter (and a combined search/tag/sort state).
        let tagged = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        let mut tagged = tagged;
        tagged.tags = vec!["git".into()];
        AliasService::new(&app.database).update(tagged).unwrap();
        app.reload();
        app.handle_key(key(KeyCode::Char('t')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.filter.tags, vec!["git".to_string()]);
        assert_eq!(app.visible.len(), 1);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.filter.tags.is_empty());
        assert_eq!(app.visible.len(), 2);

        // Combination: every filter cleared by one Esc.
        app.handle_key(key(KeyCode::Char('/')));
        for character in "gs".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('o')));
        app.handle_key(key(KeyCode::Char('F')));
        app.filter.tags = vec!["git".into()];
        app.recompute_visible();
        app.handle_key(key(KeyCode::Esc));
        assert!(app.filter.input.is_empty());
        assert!(app.filter.tags.is_empty());
        assert_eq!(app.filter.sort, SortField::Name);
        assert!(!app.filter.fuzzy);
        assert_eq!(app.visible.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn refused_import_preview_does_not_leave_a_confirmable_empty_preview() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &root.join("input.json"));
        app.handle_key(key(KeyCode::Enter));
        let Screen::Import(state) = &app.screen else {
            panic!("import screen");
        };
        assert_eq!(state.phase, ImportPhase::Input);
        assert!(!state.busy);
        assert!(state.report.is_none());
        assert!(state
            .error
            .as_deref()
            .unwrap()
            .contains("another background job"));
        assert!(app.status.text.contains("background job"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn confirming_phase_is_visible_while_the_import_writes() {
        let (root, mut app) = app_with_two();
        let file = root.join("input.json");
        aliasmgr_core::transfer::export_json(
            &file,
            &[AliasRecord {
                name: "imported".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }],
        )
        .unwrap();
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        app.handle_key(key(KeyCode::Char('y')));
        let Screen::Import(state) = &app.screen else {
            panic!("import screen");
        };
        assert_eq!(state.phase, ImportPhase::Confirming);
        assert!(state.busy);
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Import(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn overwrite_import_does_not_replace_a_row_created_after_preview() {
        let root = temp_root("import-overwrite-race");
        let mut app = App::new(root.clone()).unwrap();
        let file = root.join("input.json");
        aliasmgr_core::transfer::export_json(
            &file,
            &[AliasRecord {
                name: "gs".into(),
                executable: "imported".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }],
        )
        .unwrap();

        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        // Ask -> Skip -> Overwrite; each change refreshes the preview.
        app.handle_key(key(KeyCode::Char('c')));
        wait_for_jobs(&mut app);
        app.handle_key(key(KeyCode::Char('c')));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import preview");
        };
        assert_eq!(
            state.strategy,
            aliasmgr_core::transfer::ConflictStrategy::Overwrite
        );
        assert!(state.report.as_ref().unwrap().overwrite_existing.is_empty());

        // Another front end creates the same name after preview.
        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other)
            .create(AliasRecord {
                name: "gs".into(),
                executable: "external".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import result");
        };
        let report = state.report.as_ref().unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.skipped, vec!["gs"]);
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("created or replaced after preview")));
        let saved = AliasService::new(&other)
            .get_by_name("gs")
            .unwrap()
            .unwrap();
        assert_eq!(saved.executable, "external");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_preview_then_confirm_persists_and_cancel_does_not() {
        let root = temp_root("import-flow");
        let mut app = App::new(root.clone()).unwrap();
        let file = root.join("input.json");
        aliasmgr_core::transfer::export_json(
            &file,
            &[AliasRecord {
                name: "imported".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }],
        )
        .unwrap();

        app.handle_key(key(KeyCode::Char('I')));
        assert!(matches!(app.screen, Screen::Import(_)));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import screen");
        };
        assert_eq!(state.phase, ImportPhase::Preview);
        assert_eq!(state.report.as_ref().unwrap().imported, vec!["imported"]);
        assert!(app.database.list_aliases().unwrap().is_empty());

        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import result");
        };
        assert_eq!(state.phase, ImportPhase::Result);
        assert!(app
            .snapshot
            .aliases
            .iter()
            .any(|alias| alias.name == "imported"));
        assert!(app.status.text.contains("single transaction"));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // Cancel before preview.
        let cancel_file = root.join("cancel.json");
        aliasmgr_core::transfer::export_json(
            &cancel_file,
            &[AliasRecord {
                name: "not_imported".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }],
        )
        .unwrap();
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &cancel_file);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!app
            .database
            .list_aliases()
            .unwrap()
            .iter()
            .any(|alias| alias.name == "not_imported"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn confirming_after_the_import_file_changes_requires_a_new_preview() {
        let root = temp_root("import-changed");
        let mut app = App::new(root.clone()).unwrap();
        let file = root.join("input.json");
        aliasmgr_core::transfer::export_json(
            &file,
            &[AliasRecord {
                name: "changed".into(),
                executable: "first".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }],
        )
        .unwrap();
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let mut content = std::fs::read_to_string(&file).unwrap();
        content.push_str("   ");
        std::fs::write(&file, content).unwrap();
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import screen");
        };
        assert_eq!(state.phase, ImportPhase::Input);
        assert!(state
            .error
            .as_deref()
            .unwrap()
            .contains("changed since the preview"));
        assert!(app.database.list_aliases().unwrap().is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_missing_file_and_sensitive_values_are_reported_without_secrets() {
        let root = temp_root("import-errors");
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &root.join("missing.json"));
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import screen");
        };
        assert_eq!(state.phase, ImportPhase::Input);
        assert!(state.error.as_deref().unwrap().contains("file not found"));
        app.handle_key(key(KeyCode::Esc));

        let file = root.join("sensitive.json");
        let mut alias = AliasRecord {
            name: "secret".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "hunter2".into());
        alias.environment.insert("MODE".into(), "fast".into());
        let envelope = aliasmgr_core::transfer::ExportFile {
            format_version: aliasmgr_core::transfer::FORMAT_VERSION,
            exported_at: "2026-01-01T00:00:00+00:00".into(),
            exported_by_version: "test".into(),
            aliases: vec![alias],
        };
        std::fs::write(&file, serde_json::to_string(&envelope).unwrap()).unwrap();
        app.handle_key(key(KeyCode::Char('I')));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let Screen::Import(state) = &app.screen else {
            panic!("import preview");
        };
        let report = state.report.as_ref().unwrap();
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("sensitive environment variable omitted")));
        assert!(!report.warnings.join("\n").contains("hunter2"));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        let saved = AliasService::new(&app.database)
            .get_by_name("secret")
            .unwrap()
            .unwrap();
        assert!(!saved.environment.contains_key("TOKEN"));
        assert_eq!(
            saved.environment.get("MODE").map(String::as_str),
            Some("fast")
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_export_settings_keys_are_text_inside_a_dirty_editor() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        let before = match &app.screen {
            Screen::Editor(editor) => editor.draft.name.clone(),
            _ => String::new(),
        };
        for character in "IXS".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor must stay open");
        };
        assert_eq!(editor.draft.name, format!("{before}IXS"));
        assert!(editor.is_dirty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn export_flow_writes_json_and_requires_overwrite_confirmation() {
        let (root, mut app) = app_with_two();
        let file = root.join("export.json");
        app.handle_key(key(KeyCode::Char('X')));
        assert!(matches!(app.screen, Screen::Export(_)));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        let Screen::Export(state) = &app.screen else {
            panic!("export result");
        };
        assert_eq!(state.phase, ExportPhase::Result);
        assert_eq!(state.summary.as_ref().unwrap().count, 2);
        assert!(file.exists());
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        std::fs::write(&file, "keep-me").unwrap();
        app.handle_key(key(KeyCode::Char('X')));
        type_path(&mut app, &file);
        app.handle_key(key(KeyCode::Enter));
        let Screen::Export(state) = &app.screen else {
            panic!("export confirm");
        };
        assert_eq!(state.phase, ExportPhase::ConfirmOverwrite);
        app.handle_key(key(KeyCode::Esc));
        let Screen::Export(state) = &app.screen else {
            panic!("export input");
        };
        assert_eq!(state.phase, ExportPhase::Input);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep-me");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_save_is_shared_and_invalid_counts_keep_the_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        let Screen::Settings(state) = &app.screen else {
            panic!("settings");
        };
        assert_eq!(state.config_dir, root);
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.allow_relative_paths = true;
            state.draft.language = "en".into();
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        let loaded = aliasmgr_core::config::AppPaths { root: root.clone() }
            .load_config()
            .unwrap();
        assert!(loaded.runtime.allow_relative_paths);
        assert_eq!(loaded.runtime.language, "en");
        assert!(app.status.text.contains("settings saved"));
        assert!(matches!(app.screen, Screen::Settings(_)));

        let before = std::fs::read_to_string(root.join("config.toml")).unwrap();
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.rc_keep = "not-a-number".into();
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(app.status.text.contains("must be a non-negative integer"));
        assert_eq!(
            std::fs::read_to_string(root.join("config.toml")).unwrap(),
            before
        );
        let Screen::Settings(state) = &app.screen else {
            panic!("settings stays open");
        };
        assert_eq!(state.draft.rc_keep, "not-a-number");
        assert!(state.error.is_some());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_config_file_reports_an_error_instead_of_opening_settings() {
        let (root, mut app) = app_with_two();
        std::fs::write(root.join("config.toml"), "not = [valid").unwrap();
        app.handle_key(key(KeyCode::Char('S')));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.status.text.contains("could not load config.toml"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_cancel_dirty_and_save_failure_keep_the_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.language = "zh".into();
        }
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.modal, Some(Modal::ConfirmDiscard)));
        app.handle_key(key(KeyCode::Char('n')));
        assert!(matches!(app.screen, Screen::Settings(_)));

        if let Screen::Settings(state) = &mut app.screen {
            state.draft.language = "zh".into();
        }
        // Force a deterministic write failure by making the target a directory.
        let config_file = root.join("config.toml");
        if config_file.exists() {
            std::fs::remove_file(&config_file).unwrap();
        }
        std::fs::create_dir(&config_file).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(app.status.text.contains("settings were not saved"));
        let Screen::Settings(state) = &app.screen else {
            panic!("settings stays open");
        };
        assert_eq!(state.draft.language, "zh");
        assert!(state.error.is_some());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn esc_from_detail_focus_clears_applied_filters_in_one_press() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('/')));
        for character in "gs".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.visible.len(), 1);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Focus::Detail);
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.focus, Focus::List);
        assert!(app.filter.input.is_empty());
        assert_eq!(app.visible.len(), 2);
        assert!(app.status.text.contains("filters cleared"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn navigation_clamps_and_scrolls_without_panicking_on_empty_lists() {
        let root = temp_root("nav");
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::End));
        assert_eq!(app.selected, 0);
        let alias = seed(&app, "gs", "git");
        app.reload();
        assert_eq!(app.selected_alias().unwrap().id, alias.id);
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.selected, 0);
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.selected, 0);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn resize_marks_dirty_and_keeps_state() {
        let (root, mut app) = app_with_two();
        app.dirty = false;
        app.handle_key(key(KeyCode::Char('j')));
        let selected = app.selected;
        app.on_resize();
        assert!(app.dirty);
        assert_eq!(app.selected, selected);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn search_input_consumes_shortcuts_and_esc_restores_the_list() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('/')));
        assert!(app.filter.active);
        for character in "gs".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        // `g` and `s` were typed, not executed as shortcuts.
        assert_eq!(app.filter.input.value(), "gs");
        assert_eq!(app.visible.len(), 1);
        assert_eq!(app.selected_alias().unwrap().name, "gs");
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.filter.active);
        assert_eq!(app.visible.len(), 1);
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.filter.input.value(), "");
        assert_eq!(app.visible.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn q_quits_only_outside_text_input() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(!app.should_quit);
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert!(editor.input.value().contains('q'));
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(app.screen, Screen::Browse));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_c_asks_before_discarding_an_unsaved_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('!')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Char('n')));
        assert!(!app.should_quit);
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn dirty_editor_cancel_and_quit_require_confirmation() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('x')));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.modal, Some(Modal::ConfirmDiscard)));
        app.handle_key(key(KeyCode::Char('n')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(app.screen, Screen::Browse));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn create_and_save_reports_sync_required_and_bumps_revision_once() {
        let root = temp_root("create");
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('n')));
        let Screen::Editor(editor) = &mut app.screen else {
            panic!("editor");
        };
        editor.draft.name = "gs".into();
        editor.draft.executable = "git".into();
        editor.draft.fixed_args = vec!["status".into()];
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.status.text.contains("press s to sync"));
        let saved = app.selected_alias_cloned().unwrap();
        assert_eq!(saved.name, "gs");
        assert_eq!(saved.revision, 1);
        // A second save call with no editor is a no-op (no duplicate submit).
        app.save_editor();
        assert_eq!(
            AliasService::new(&app.database)
                .get(saved.id)
                .unwrap()
                .unwrap()
                .revision,
            1
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn double_submit_guard_refuses_a_second_save_while_saving() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.saving = true;
            editor.draft.description = "changed".into();
        }
        app.save_editor();
        assert!(app.status.text.contains("save already in progress"));
        if let Screen::Editor(editor) = &app.screen {
            assert!(editor.saving);
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_modification_causes_a_conflict_and_is_never_overwritten_silently() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        // Another front end writes the same record.
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        let stored = AliasService::new(&other).get(original.id).unwrap().unwrap();
        assert_eq!(stored.description, "external edit");
        assert_eq!(stored.revision, original.revision + 1);
        // Ignoring the conflict leaves the record untouched.
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert_eq!(
            AliasService::new(&other)
                .get(original.id)
                .unwrap()
                .unwrap()
                .description,
            "external edit"
        );
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn conflict_overwrite_requires_an_explicit_choice_and_then_saves() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        app.handle_key(key(KeyCode::Char('o')));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        let stored = AliasService::new(&other).get(original.id).unwrap().unwrap();
        assert_eq!(stored.description, "local edit");
        assert_eq!(stored.revision, original.revision + 2);
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn conflict_reload_discards_the_draft_and_loads_the_latest_revision() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        app.handle_key(key(KeyCode::Char('r')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.draft.description, "external edit");
        assert_eq!(editor.base_revision, original.revision + 1);
        assert!(!editor.is_dirty());
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_requires_confirmation_and_retires_the_name() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('d')));
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.snapshot.aliases.len(), 2);
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        assert_eq!(app.snapshot.aliases.len(), 1);
        assert!(app.status.text.contains("press s to sync"));
        let names = app.database.managed_name_set(&ShellKind::Bash).unwrap();
        assert_eq!(names.retired, vec!["gs".to_string()]);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rename_and_enable_disable_reuse_service_semantics() {
        let (root, mut app) = app_with_two();
        // Selected alias sorts first: gs.
        app.handle_key(key(KeyCode::Char('r')));
        let Some(Modal::Rename {
            alias, mut input, ..
        }) = app.modal.take()
        else {
            panic!("rename modal");
        };
        input.set_value("git-status");
        app.modal = Some(Modal::Rename {
            alias,
            input,
            error: None,
        });
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        assert!(app.snapshot.aliases.iter().any(|a| a.name == "git-status"));
        app.handle_key(key(KeyCode::Char(' ')));
        wait_for_jobs(&mut app);
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|a| a.name == "git-status")
            .unwrap();
        assert!(!alias.enabled);
        app.handle_key(key(KeyCode::Char(' ')));
        wait_for_jobs(&mut app);
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|a| a.name == "git-status")
            .unwrap();
        assert!(alias.enabled);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_rename_retires_the_old_name() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(Field::Name);
            editor.input.set_value("git-status");
            editor.draft.name = "git-status".into();
        }
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(app.snapshot.aliases.iter().any(|a| a.name == "git-status"));
        let names = app.database.managed_name_set(&ShellKind::Bash).unwrap();
        assert_eq!(names.retired, vec!["gs".to_string()]);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tag_filter_modal_applies_and_clears() {
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        let mut tagged = alias.clone();
        tagged.tags = vec!["git".into()];
        AliasService::new(&app.database).update(tagged).unwrap();
        app.reload();
        app.handle_key(key(KeyCode::Char('t')));
        assert!(matches!(app.modal, Some(Modal::TagFilter { .. })));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.filter.tags, vec!["git".to_string()]);
        assert_eq!(app.visible.len(), 1);
        app.handle_key(key(KeyCode::Char('t')));
        app.handle_key(key(KeyCode::Char('c')));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.filter.tags.is_empty());
        assert_eq!(app.visible.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sort_cycle_and_fuzzy_toggle_recompute_the_list() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        app.handle_key(key(KeyCode::Char('O')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        assert!(app.filter.descending);
        assert!(app.status.text.contains("descending"));
        app.handle_key(key(KeyCode::Char('F')));
        assert!(app.filter.fuzzy);
        assert!(app.status.text.contains("fuzzy"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_switches_shells_and_does_not_leak_secret_values() {
        let root = temp_root("preview-app");
        let mut app = App::new(root.clone()).unwrap();
        let mut alias = AliasRecord {
            name: "secret".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash, ShellKind::Zsh],
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "hunter2".into());
        let saved = AliasService::new(&app.database).create(alias).unwrap();
        app.reload();
        app.handle_key(key(KeyCode::Char('p')));
        let Screen::Preview(state) = &app.screen else {
            panic!("preview");
        };
        assert!(state.body.contains("secret"));
        assert!(state.body.contains("***"));
        assert!(!state.body.contains("hunter2"));
        assert_eq!(state.shells.len(), 2);
        app.handle_key(key(KeyCode::Tab));
        let Screen::Preview(state) = &app.screen else {
            panic!("preview");
        };
        assert_eq!(state.index, 1);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        let _ = saved;
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_change_poll_refreshes_without_discarding_an_editor_draft() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external".into();
        AliasService::new(&other).update(external).unwrap();
        app.last_external_check = Instant::now() - Duration::from_secs(5);
        app.poll_external_changes();
        assert!(
            matches!(app.jobs.running(), Some(JobKind::ExternalRefresh)),
            "external refresh must run on a worker"
        );
        wait_for_jobs(&mut app);
        assert!(app.external_pending);
        assert!(app.status.text.contains("saving will ask"));
        app.reload();
        assert!(!app.external_pending);
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.draft.description, "local");
        assert!(editor.is_dirty());
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sync_and_doctor_jobs_update_the_ui_without_blocking_key_handling() {
        let root = temp_root("jobs");
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        app.start_sync();
        assert!(app.jobs.is_busy());
        // Keys still work while the job runs.
        app.handle_key(key(KeyCode::Char('j')));
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.poll_jobs();
            if !app.jobs.is_busy() {
                break;
            }
            assert!(Instant::now() < deadline, "sync job did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(app.status.text.contains("reload"));
        assert!(root.join("generated/bash.sh").exists());
        app.handle_key(key(KeyCode::Esc));
        app.start_doctor();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.poll_jobs();
            if !app.jobs.is_busy() {
                break;
            }
            assert!(Instant::now() < deadline, "doctor job did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
        let Screen::Doctor(state) = &app.screen else {
            panic!("doctor");
        };
        assert!(!state.busy);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn filter_summary_and_help_cover_semantics() {
        let filter = FilterState {
            input: TextInput::new("git"),
            tags: vec!["work".into()],
            sort: SortField::UpdatedAt,
            descending: true,
            fuzzy: true,
            ..Default::default()
        };
        let summary = filter_summary(&filter);
        assert!(summary.contains("search: git"));
        assert!(summary.contains("tags: work"));
        assert!(summary.contains("sort: updated_at desc"));
        let help = help_lines().join("\n");
        assert!(help.contains("python_script"));
        assert!(help.contains("classification only"));
        assert!(help.contains("current shell unknown"));
        assert!(help.contains("never runs source"));
    }

    #[test]
    fn help_uses_visible_fields_consistently() {
        assert_eq!(visible_fields(false), Field::BASIC.to_vec());
        assert_eq!(
            visible_fields(true).len(),
            Field::BASIC.len() + Field::ADVANCED.len()
        );
    }

    fn fake_executable(root: &std::path::Path, name: &str) -> PathBuf {
        let path = root.join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        });
        std::fs::write(&path, b"").unwrap();
        crate::test_support::mark_executable(&path);
        path
    }

    fn set_runtime(
        root: &std::path::Path,
        mutate: impl FnOnce(&mut aliasmgr_core::config::AppConfig),
    ) {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let mut config = paths.load_config().unwrap();
        mutate(&mut config);
        config.save(&paths).unwrap();
    }

    fn install_loader_for(root: &std::path::Path, shell: &str) {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        aliasmgr_core::integration::install_loader(&paths, shell).unwrap();
    }

    fn detected_row(kind: ShellKind, executable: Option<PathBuf>) -> ShellInstallation {
        ShellInstallation {
            kind,
            detected: executable.is_some(),
            source: if executable.is_some() {
                aliasmgr_core::detection::ShellDetectionSource::Manual
            } else {
                aliasmgr_core::detection::ShellDetectionSource::NotFound
            },
            executable,
            version: None,
            wsl: false,
        }
    }

    fn sync_outcome(
        root: &std::path::Path,
        shell: ShellKind,
        status: ShellStatus,
        loader_installed: bool,
    ) -> aliasmgr_core::sync::ShellSyncOutcome {
        aliasmgr_core::sync::ShellSyncOutcome {
            shell: shell.clone(),
            status,
            error: None,
            error_code: None,
            generated_path: root.join(format!("generated/{}.sh", shell.as_str())),
            loader_installed,
            loader_error_code: (!loader_installed).then(|| "loader_missing".to_string()),
        }
    }

    fn empty_first_run_root(label: &str) -> PathBuf {
        let root = temp_root(label);
        let paths = AppPaths { root: root.clone() };
        let _ = std::fs::remove_file(paths.config_file());
        // Starting from a genuinely fresh install also means no loader profile.
        let _ = std::fs::remove_file(root.join("bashrc"));
        root
    }

    #[test]
    fn first_run_opens_the_shared_setup_screen_and_skip_persists_empty_enabled() {
        let root = empty_first_run_root("first-run");
        let mut app = App::new(root.clone()).unwrap();
        app.start_shell_startup();
        assert!(
            matches!(app.screen, Screen::ShellSetup(_)),
            "a brand-new configuration must open the first-run wizard"
        );
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.status.text.contains("skipped"), "{}", app.status.text);
        let paths = AppPaths { root: root.clone() };
        assert!(paths.config_file().exists(), "skip must persist a config");
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn startup_scan_reports_invalid_enabled_and_newly_detected_shells() {
        let root = temp_root("startup-notices");
        let zsh = fake_executable(&root, "zsh");
        set_runtime(&root, |config| {
            config.shells.bash_rc_path = Some(root.join("missing-bashrc"));
            config.shells.executables.insert("zsh".into(), zsh.clone());
        });
        let mut app = App::new(root.clone()).unwrap();
        let rows = vec![
            detected_row(ShellKind::Bash, None),
            detected_row(ShellKind::Zsh, Some(zsh.clone())),
            detected_row(ShellKind::PowerShell5, None),
            detected_row(ShellKind::PowerShell7, None),
        ];
        app.apply_shell_scan(rows);
        app.after_shell_scan();
        let Some(Modal::ShellNotice { notices, .. }) = &app.modal else {
            panic!("expected a startup shell notice, got {:?}", app.modal);
        };
        assert!(notices.iter().any(|notice| {
            notice.kind == ShellNoticeKind::InvalidEnabled && notice.shell == ShellKind::Bash
        }));
        assert!(notices.iter().any(|notice| {
            notice.kind == ShellNoticeKind::NewlyDetected && notice.shell == ShellKind::Zsh
        }));
        // Invalid enabled shell: `d` persists enabled=false.
        app.handle_key(key(KeyCode::Char('d')));
        let config = AppPaths { root: root.clone() }.load_config().unwrap();
        assert!(!config.shells.enabled.contains(&"bash".to_string()));
        // Newly detected shell: `d` records the executable in shells.seen.
        app.handle_key(key(KeyCode::Char('d')));
        let config = AppPaths { root: root.clone() }.load_config().unwrap();
        assert_eq!(
            config.shells.seen.get("zsh").map(String::as_str),
            Some(zsh.to_string_lossy().as_ref())
        );
        assert!(app.modal.is_none());
        // A second scan does not nag about the dismissed shell.
        app.after_shell_scan();
        assert!(app.modal.is_none(), "{:?}", app.modal);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn startup_notice_ignore_is_session_only_and_repair_opens_setup() {
        let root = temp_root("startup-ignore");
        set_runtime(&root, |config| {
            config.shells.bash_rc_path = Some(root.join("missing-bashrc"));
        });
        let mut app = App::new(root.clone()).unwrap();
        app.apply_shell_scan(vec![detected_row(ShellKind::Bash, None)]);
        app.after_shell_scan();
        assert!(matches!(app.modal, Some(Modal::ShellNotice { .. })));
        app.handle_key(key(KeyCode::Char('i')));
        assert!(app.modal.is_none());
        assert!(app.shell_notices_ignored.contains(&ShellKind::Bash));
        let config = AppPaths { root: root.clone() }.load_config().unwrap();
        assert!(config.shells.enabled.contains(&"bash".to_string()));

        // Repair (Enter) opens the shared setup screen.
        let mut app = App::new(root.clone()).unwrap();
        app.apply_shell_scan(vec![detected_row(ShellKind::Bash, None)]);
        app.after_shell_scan();
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preflight_blocks_save_keeps_the_draft_and_restores_it_after_setup() {
        let root = temp_root("preflight-block");
        set_runtime(&root, |config| config.shells.enabled.clear());
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('n')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.name = "blocked".into();
            editor.draft.executable = "tool".into();
        }
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Editor(_)));
        let Screen::Editor(editor) = &app.screen else {
            unreachable!()
        };
        assert_eq!(editor.draft.name, "blocked");
        assert!(editor.error.is_some());
        assert!(matches!(app.modal, Some(Modal::ShellPreflight { .. })));
        assert!(app.database.get_alias_by_name("blocked").unwrap().is_none());
        // Offer the shared setup flow and return with the draft intact.
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        let Screen::Editor(editor) = &app.screen else {
            unreachable!()
        };
        assert_eq!(editor.draft.name, "blocked");
        assert_eq!(editor.draft.executable, "tool");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_shell_selector_shows_enabled_disabled_and_not_installed() {
        let root = temp_root("shell-labels");
        let zsh = fake_executable(&root, "zsh");
        set_runtime(&root, |config| {
            config.shells.executables.insert("zsh".into(), zsh.clone());
        });
        let mut app = App::new(root.clone()).unwrap();
        let rows = vec![
            detected_row(ShellKind::Bash, Some(fake_executable(&root, "bash"))),
            detected_row(ShellKind::Zsh, Some(zsh)),
            detected_row(ShellKind::PowerShell5, None),
            detected_row(ShellKind::PowerShell7, None),
        ];
        app.apply_shell_scan(rows);
        app.handle_key(key(KeyCode::Char('n')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor expected");
        };
        assert_eq!(
            editor.shell_choice_states.get(&ShellKind::Bash),
            Some(&ShellChoiceState::Enabled)
        );
        assert_eq!(
            editor.shell_choice_states.get(&ShellKind::Zsh),
            Some(&ShellChoiceState::Disabled)
        );
        assert_eq!(
            editor.shell_choice_states.get(&ShellKind::PowerShell7),
            Some(&ShellChoiceState::NotInstalled)
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_after_update_runs_once_for_old_and_new_shells() {
        let root = temp_root("autosync-start");
        let zsh_profile = root.join("zshrc");
        set_runtime(&root, |config| {
            config.runtime.auto_sync = true;
            config.shells.enabled = vec!["bash".into(), "zsh".into()];
            config.shells.zsh_rc_path = Some(zsh_profile.clone());
        });
        install_loader_for(&root, "zsh");
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.shells = vec![ShellKind::Zsh];
        }
        app.save_editor();
        wait_for_write_result(&mut app);
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { shells, .. })
                if shells == &vec![ShellKind::Bash, ShellKind::Zsh]
        ));
        wait_for_jobs(&mut app);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_is_skipped_when_disabled_busy_or_without_shells() {
        let root = temp_root("autosync-skip");
        set_runtime(&root, |config| config.runtime.auto_sync = false);
        let mut app = App::new(root.clone()).unwrap();
        assert!(app
            .auto_sync_after_write(&[ShellKind::Bash], "save")
            .contains("auto-sync is off"));
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        app.jobs.mark_running_for_test(JobKind::Sync);
        assert!(app
            .auto_sync_after_write(&[ShellKind::Bash], "save")
            .contains("another background job"));
        assert!(app
            .auto_sync_after_write(&[], "save")
            .contains("no target shells"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_results_show_per_shell_status_and_loader_warning() {
        let (root, mut app) = app_with_two();
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                reason: "save".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 3,
                results: vec![
                    sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true),
                    sync_outcome(&root, ShellKind::Zsh, ShellStatus::LoaderMissing, false),
                ],
            })),
        });
        app.poll_jobs();
        assert!(app.status.text.contains("no loader is installed for zsh"));
        let Screen::SyncReport(state) = &app.screen else {
            panic!("auto-sync results should open the shared report");
        };
        assert_eq!(state.auto.as_deref(), Some("save"));
        assert_eq!(state.run.results.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_success_and_failure_never_roll_back_the_database() {
        let (root, mut app) = app_with_two();
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "save".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 3,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            })),
        });
        app.poll_jobs();
        assert!(app.status.text.contains("synced 1 shell(s)"));
        assert!(app.status.text.contains("reload"));
        assert!(app.database.get_alias_by_name("gs").unwrap().is_some());
        app.screen = Screen::Browse;
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "delete".into(),
            },
            result: JobResult::Sync(Err("lock busy".into())),
        });
        app.poll_jobs();
        assert!(app.status.text.contains("committed"), "{}", app.status.text);
        assert!(app.status.text.contains("auto-sync failed"));
        assert!(app.database.get_alias_by_name("gs").unwrap().is_some());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_confirm_starts_one_full_sync_and_preview_never_starts_one() {
        let root = temp_root("import-autosync");
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        let mut app = App::new(root.clone()).unwrap();
        let summary = crate::data::ImportReportSummary {
            imported: vec!["gs".into()],
            skipped: Vec::new(),
            unsupported: Vec::new(),
            warnings: Vec::new(),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            path: root.join("in.json"),
            format: "JSON",
            overwrite_existing: BTreeMap::new(),
            file_fingerprint: crate::data::FileFingerprint::default(),
        };
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: root.join("in.json"),
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            },
            result: JobResult::ImportPreview(Ok(summary.clone())),
        });
        app.poll_jobs();
        assert!(!app.jobs.is_busy(), "a preview must never trigger a sync");
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::ImportConfirm {
                path: root.join("in.json"),
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
                overwrite_existing: BTreeMap::new(),
                file_fingerprint: crate::data::FileFingerprint::default(),
            },
            result: JobResult::ImportConfirm(Ok(summary)),
        });
        app.poll_jobs();
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSyncAll { reason }) if reason == "import"
        ));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_runs_after_delete_rename_and_alias_toggle() {
        // Toggle.
        let (root, mut app) = app_with_two();
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char(' ')));
        wait_for_write_result(&mut app);
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { reason, .. }) if reason == "disable"
        ));
        wait_for_jobs(&mut app);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Delete.
        let (root, mut app) = app_with_two();
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_write_result(&mut app);
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { reason, .. }) if reason == "delete"
        ));
        wait_for_jobs(&mut app);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Rename.
        let (root, mut app) = app_with_two();
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char('r')));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.set_value("gs2");
        }
        app.handle_key(key(KeyCode::Enter));
        wait_for_write_result(&mut app);
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { reason, .. }) if reason == "rename"
        ));
        wait_for_jobs(&mut app);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preflight_blocks_an_enabled_shell_whose_loader_disappeared() {
        let root = temp_root("preflight-loader");
        // Enabled intent remains, but the loader block was removed externally.
        std::fs::write(root.join("bashrc"), b"# cleaned by hand\n").unwrap();
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('n')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.name = "loader-gone".into();
            editor.draft.executable = "tool".into();
        }
        app.save_editor();
        wait_for_jobs(&mut app);
        let Screen::Editor(editor) = &app.screen else {
            panic!("draft must stay in the editor");
        };
        assert!(editor
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("loader block"));
        assert!(matches!(app.modal, Some(Modal::ShellPreflight { .. })));
        assert!(app
            .database
            .get_alias_by_name("loader-gone")
            .unwrap()
            .is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn type_chars(app: &mut App, text: &str) {
        for character in text.chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
    }

    #[test]
    fn repairing_one_startup_notice_requeues_its_siblings() {
        let root = temp_root("notice-siblings");
        let zsh = fake_executable(&root, "zsh");
        set_runtime(&root, |config| {
            config.shells.bash_rc_path = Some(root.join("missing-bashrc"));
            config.shells.executables.insert("zsh".into(), zsh.clone());
        });
        let mut app = App::new(root.clone()).unwrap();
        app.apply_shell_scan(vec![
            detected_row(ShellKind::Bash, None),
            detected_row(ShellKind::Zsh, Some(zsh)),
            detected_row(ShellKind::PowerShell5, None),
            detected_row(ShellKind::PowerShell7, None),
        ]);
        app.after_shell_scan();
        let Some(Modal::ShellNotice { notices, .. }) = &app.modal else {
            panic!("expected notices");
        };
        assert_eq!(notices.len(), 2);
        // Repair the first notice; the sibling must not be dropped.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        app.handle_key(key(KeyCode::Char('q')));
        let Some(Modal::ShellNotice { notices, .. }) = &app.modal else {
            panic!("sibling notice was dropped: {:?}", app.modal);
        };
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].shell, ShellKind::Zsh);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_preflight_setup_reports_failure_and_restores_the_draft() {
        let root = temp_root("preflight-fail");
        set_runtime(&root, |config| {
            config.shells.enabled.clear();
            config.shells.bash_rc_path = Some(root.join("bashrc"));
        });
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('n')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.name = "still-blocked".into();
            editor.draft.executable = "tool".into();
        }
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::ShellPreflight { .. })));
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.inject_rows_for_test(vec![
                detected_row(ShellKind::Bash, None),
                detected_row(ShellKind::Zsh, None),
                detected_row(ShellKind::PowerShell5, None),
                detected_row(ShellKind::PowerShell7, None),
            ]);
        }
        let executable = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        // Enter on the checked Bash row -> option 2 -> manual paths. The
        // profile is prefilled from config, so only the executable is typed.
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('2')));
        type_chars(&mut app, &executable.display().to_string());
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Enter));
        // The executable disappears before confirmation, so apply must fail.
        std::fs::remove_file(&executable).unwrap();
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        let Screen::Editor(editor) = &app.screen else {
            unreachable!()
        };
        assert_eq!(editor.draft.name, "still-blocked");
        assert_eq!(app.status.kind, StatusKind::Error);
        assert!(
            app.status.text.contains("did not complete"),
            "{}",
            app.status.text
        );
        assert!(
            !app.status.text.contains("updated"),
            "failed setup must not report success: {}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_with_zero_accepted_records_does_not_start_an_auto_sync() {
        let root = temp_root("import-zero");
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        let mut app = App::new(root.clone()).unwrap();
        let summary = crate::data::ImportReportSummary {
            imported: Vec::new(),
            skipped: vec!["gs".into()],
            unsupported: Vec::new(),
            warnings: Vec::new(),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            path: root.join("in.json"),
            format: "JSON",
            overwrite_existing: BTreeMap::new(),
            file_fingerprint: crate::data::FileFingerprint::default(),
        };
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::ImportConfirm {
                path: root.join("in.json"),
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
                overwrite_existing: BTreeMap::new(),
                file_fingerprint: crate::data::FileFingerprint::default(),
            },
            result: JobResult::ImportConfirm(Ok(summary)),
        });
        app.poll_jobs();
        assert!(!app.jobs.is_busy(), "zero imports must not sync");
        assert!(
            app.status.text.contains("no imported records"),
            "{}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn background_shell_detection_requests_a_redraw_without_input() {
        let root = empty_first_run_root("detection-redraw");
        let mut app = App::new(root.clone()).unwrap();
        app.start_shell_startup();
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        let (sender, receiver) = std::sync::mpsc::channel();
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.set_detection_receiver_for_test(receiver);
        }
        app.dirty = false;
        sender.send(detected_row(ShellKind::Bash, None)).unwrap();
        app.poll_shell_scan();
        assert!(
            app.dirty,
            "a detected row must request a repaint without a key or resize"
        );
        if let Screen::ShellSetup(state) = &app.screen {
            assert_eq!(state.installations().len(), 1);
            assert!(state.is_detecting());
        }

        app.dirty = false;
        sender.send(detected_row(ShellKind::Zsh, None)).unwrap();
        drop(sender);
        app.poll_shell_scan();
        assert!(
            app.dirty,
            "detection completion must request a repaint without input"
        );
        if let Screen::ShellSetup(state) = &app.screen {
            assert_eq!(state.installations().len(), 2);
            assert!(!state.is_detecting());
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn first_run_skip_reports_a_failed_config_write() {
        let root = empty_first_run_root("skip-write-fail");
        let mut app = App::new(root.clone()).unwrap();
        app.start_shell_startup();
        let paths = AppPaths { root: root.clone() };
        std::fs::remove_file(paths.config_file()).ok();
        std::fs::create_dir(paths.config_file()).unwrap();
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.screen, Screen::Browse));
        assert_eq!(app.status.kind, StatusKind::Error);
        assert!(
            app.status.text.contains("could not be saved"),
            "{}",
            app.status.text
        );
        std::fs::remove_dir_all(paths.config_file()).ok();
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_c_on_first_run_persists_the_skip_before_quitting() {
        let root = empty_first_run_root("ctrl-c-skip");
        let mut app = App::new(root.clone()).unwrap();
        app.start_shell_startup();
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.should_quit);
        let paths = AppPaths { root: root.clone() };
        assert!(paths.config_file().exists());
        assert!(paths.load_config().unwrap().shells.enabled.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_shell_panel_opens_and_restores_the_settings_screen() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        let Screen::Settings(state) = &mut app.screen else {
            panic!("settings expected");
        };
        state.set_field(crate::settings::SettingsField::ShellIntegration);
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.screen, Screen::Settings(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_shell_panel_loader_action_applies_through_shared_core_and_restores_settings() {
        let root = temp_root("settings-loader-action");
        let profile = root.join("bashrc");
        let paths = AppPaths { root: root.clone() };
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('S')));
        let Screen::Settings(state) = &mut app.screen else {
            panic!("settings expected");
        };
        state.set_field(crate::settings::SettingsField::ShellIntegration);
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        let executable = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.inject_rows_for_test(vec![detected_row(ShellKind::Bash, Some(executable))]);
        }
        // Cancel keeps the loader and intent untouched.
        app.handle_key(key(KeyCode::Char('u')));
        app.handle_key(key(KeyCode::Char('n')));
        assert!(paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        // Confirm removes the block and disables through the shared API.
        app.handle_key(key(KeyCode::Char('u')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        // A successful loader action returns to the suspended Settings screen.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::Settings(_)));
        assert_eq!(app.status.kind, StatusKind::Success);
        assert!(
            app.status.text.contains("shell integration updated"),
            "{}",
            app.status.text
        );
        assert!(!paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(!std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(app
            .shell_plans
            .get(&ShellKind::Bash)
            .is_some_and(|plan| !plan.loader_status.is_installed()));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn language_shortcut_persists_shared_config_preserving_other_fields_and_handles_failure() {
        let root = temp_root("lang-persist-extra");
        let paths = AppPaths { root: root.clone() };
        // Unknown top-level keys and shell settings must survive a language write.
        let file = paths.config_file();
        let existing = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            format!(
                "custom_top_level = \"keep\"
{existing}"
            ),
        )
        .unwrap();
        let mut app = App::new(root.clone()).unwrap();
        assert_eq!(app.lang, Language::En);
        app.handle_key(key(KeyCode::Char('L')));
        assert_eq!(app.lang, Language::Zh);
        let loaded = paths.load_config().unwrap();
        assert_eq!(loaded.runtime.language, "zh");
        assert!(!loaded.runtime.auto_sync);
        assert_eq!(loaded.shells.bash_rc_path, Some(root.join("bashrc")));
        assert_eq!(loaded.shells.enabled, vec!["bash".to_string()]);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("custom_top_level = \"keep\""), "{text}");
        assert!(text.contains("language = \"zh\""), "{text}");
        assert!(
            app.status.text.contains("语言已设置为 zh"),
            "{}",
            app.status.text
        );

        // An unsupported language is rejected before any save.
        let error = app.persist_language("fr").unwrap_err();
        assert!(error.contains("不支持的语言"), "{error}");

        // A write failure leaves the old language active and reports it.
        let file = paths.config_file();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        app.handle_key(key(KeyCode::Char('L')));
        assert_eq!(app.lang, Language::Zh);
        assert_eq!(app.status.kind, StatusKind::Error);
        assert!(
            app.status.text.contains("无法保存语言设置"),
            "{}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_language_change_is_immediate_and_failure_reverts_the_draft() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        app.handle_key(key(KeyCode::Tab));
        assert!(matches!(
            &app.screen,
            Screen::Settings(state) if state.field == crate::settings::SettingsField::Language
        ));
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.lang, Language::Zh);
        let paths = AppPaths { root: root.clone() };
        assert_eq!(paths.load_config().unwrap().runtime.language, "zh");
        let Screen::Settings(state) = &app.screen else {
            panic!("settings");
        };
        assert_eq!(state.draft.language, "zh");
        assert_eq!(state.original.language, "zh");
        assert!(!state.is_dirty());
        assert!(app.status.text.contains("语言已设置为 zh"));
        // Esc returns immediately because the language change was persisted.
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!matches!(app.modal, Some(Modal::ConfirmDiscard)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Failure path: a non-writable config target keeps the old language
        // and restores the previous field value.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        app.handle_key(key(KeyCode::Tab));
        let file = root.join("config.toml");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.lang, Language::En);
        let Screen::Settings(state) = &app.screen else {
            panic!("settings stays open");
        };
        assert_eq!(state.field, crate::settings::SettingsField::Language);
        assert_eq!(state.draft.language, "en");
        assert_eq!(state.original.language, "en");
        assert_eq!(state.lang, Language::En);
        assert_eq!(app.status.kind, StatusKind::Error);
        assert!(
            app.status.text.contains("could not save language setting"),
            "{}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn language_pack_changes_help_filter_summary_and_status_messages() {
        let filter = FilterState {
            input: TextInput::new("git"),
            tags: vec!["work".into()],
            sort: SortField::UpdatedAt,
            descending: true,
            fuzzy: true,
            ..Default::default()
        };
        let en = filter_summary_in(Language::En, &filter);
        assert!(en.contains("search: git"));
        assert!(en.contains("sort: updated_at desc"));
        let zh = filter_summary_in(Language::Zh, &filter);
        assert!(zh.contains("搜索：git"), "{zh}");
        assert!(zh.contains("标签：work"), "{zh}");
        assert!(zh.contains("排序：更新时间 降序"), "{zh}");
        assert!(zh.contains("模糊"), "{zh}");
        assert!(!zh.contains("search:") && !zh.contains("descending"));

        let help_en = help_lines_in(Language::En).join("\n");
        let help_zh = help_lines_in(Language::Zh).join("\n");
        assert!(help_en.contains("BROWSE"));
        assert!(help_en.contains("python_script"));
        assert!(help_en.contains("UNINSTALL"));
        assert!(help_en.contains("U: choose retain (default) or purge"));
        assert!(help_en.contains("Purge needs a second explicit confirmation"));
        assert!(help_zh.contains("浏览"));
        assert!(help_zh.contains("Python 脚本"));
        assert!(help_zh.contains("卸载"));
        assert!(help_zh.contains("U：选择保留（默认）或清除"));
        assert!(help_zh.contains("清除需要第二次显式确认"));
        assert!(help_zh.contains("状态层"));
        assert!(!help_zh.contains("BROWSE"));
        assert!(!help_zh.contains("python_script"));
        assert_ne!(help_en, help_zh);
    }

    fn seed_full(
        app: &App,
        name: &str,
        shells: Vec<ShellKind>,
        tags: &[&str],
        enabled: bool,
        target_type: aliasmgr_core::model::TargetType,
        offset_seconds: i64,
    ) -> AliasRecord {
        let timestamp = chrono::Utc::now() + chrono::Duration::seconds(offset_seconds);
        let mut alias = AliasRecord {
            name: name.into(),
            executable: "tool".into(),
            shells,
            tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
            enabled,
            target_type,
            created_at: timestamp,
            updated_at: timestamp,
            ..Default::default()
        };
        alias.record_checksum = aliasmgr_core::model::record_checksum(&alias).unwrap();
        app.database.insert_alias(&alias).unwrap();
        alias
    }

    fn visible_names(app: &App) -> Vec<String> {
        app.visible
            .iter()
            .map(|index| app.snapshot.aliases[*index].name.clone())
            .collect()
    }

    fn marked_names(app: &App) -> Vec<String> {
        app.snapshot
            .aliases
            .iter()
            .filter(|alias| app.marked.contains(&alias.id))
            .map(|alias| alias.name.clone())
            .collect()
    }

    fn bulk_results(app: &App) -> &[BulkItemResult] {
        match &app.screen {
            Screen::BulkResult(state) => &state.results,
            other => panic!("expected bulk result screen, got {other:?}"),
        }
    }

    #[test]
    fn tag_facet_uses_core_counts_multi_selects_and_combines_filters() {
        let root = temp_root("tag-facet");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "delta",
            vec![ShellKind::Bash],
            &["git", "work"],
            true,
            target.clone(),
            0,
        );
        seed_full(
            &app,
            "eps",
            vec![ShellKind::Bash],
            &["git"],
            true,
            target.clone(),
            10,
        );
        seed_full(
            &app,
            "gamma",
            vec![ShellKind::Bash],
            &["git", "work"],
            false,
            target,
            20,
        );
        app.reload();
        assert_eq!(app.tag_counts.get("git"), Some(&3));
        assert_eq!(app.tag_counts.get("work"), Some(&2));

        app.handle_key(key(KeyCode::Char('t')));
        let Some(Modal::TagFilter { entries, cursor }) = &app.modal else {
            panic!("tag facet modal");
        };
        assert_eq!(*cursor, 0);
        assert_eq!(
            entries,
            &vec![
                TagFacetEntry {
                    tag: "git".into(),
                    count: 3,
                    selected: false,
                },
                TagFacetEntry {
                    tag: "work".into(),
                    count: 2,
                    selected: false,
                },
            ]
        );
        // Space toggles multiple tags; Enter applies AND semantics.
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.filter.tags, vec!["git", "work"]);
        assert_eq!(visible_names(&app), vec!["delta", "gamma"]);
        let summary = filter_summary_with_counts_in(Language::En, &app.filter, &app.tag_counts);
        assert!(summary.contains("tags: git(3),work(2)"), "{summary}");

        // Reopening the facet reflects the active selection; c + Enter clears.
        app.handle_key(key(KeyCode::Char('t')));
        let Some(Modal::TagFilter { entries, .. }) = &app.modal else {
            panic!("tag facet modal");
        };
        assert!(entries.iter().all(|entry| entry.selected));
        app.handle_key(key(KeyCode::Char('c')));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.filter.tags.is_empty());
        assert_eq!(app.visible.len(), 3);

        // Esc cancels the picker without changing the applied filter.
        app.handle_key(key(KeyCode::Char('t')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(app.filter.tags.is_empty());
        assert!(app.status.text.contains("unchanged"));

        // Combine AND tag filter, search and descending sort deterministically.
        app.handle_key(key(KeyCode::Char('t')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        app.handle_key(key(KeyCode::Char('O')));
        assert!(app.filter.descending);
        app.filter.input = TextInput::new("a");
        app.recompute_visible();
        // Best match first: delta and gamma tie on substring score, so the
        // selected updated_at descending sort decides (gamma is newest).
        assert_eq!(visible_names(&app), vec!["gamma", "delta"]);
        let summary = filter_summary_with_counts_in(Language::En, &app.filter, &app.tag_counts);
        assert!(summary.contains("search: a"), "{summary}");
        assert!(summary.contains("tags: git(3),work(2)"), "{summary}");
        assert!(summary.contains("sort: updated_at desc"), "{summary}");

        // One Esc clears search, tags, sort and descending together.
        app.handle_key(key(KeyCode::Esc));
        assert!(app.filter.tags.is_empty());
        assert_eq!(app.filter.sort, SortField::Name);
        assert!(!app.filter.descending);
        assert!(app.filter.input.is_empty());
        assert_eq!(app.visible.len(), 3);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tag_facet_reports_no_tags_and_keeps_missing_active_tag_clearable() {
        let root = temp_root("tag-empty");
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('t')));
        assert!(app.modal.is_none());
        assert!(app.status.text.contains("no tags"));
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &["git"],
            true,
            aliasmgr_core::model::TargetType::NativeExecutable,
            0,
        );
        app.reload();
        app.filter.tags = vec!["ghost".into()];
        app.recompute_visible();
        assert!(app.visible.is_empty());
        let summary = filter_summary_with_counts_in(Language::En, &app.filter, &app.tag_counts);
        assert!(summary.contains("tags: ghost"), "{summary}");
        app.handle_key(key(KeyCode::Char('t')));
        let Some(Modal::TagFilter { entries, cursor }) = &app.modal else {
            panic!("tag facet modal");
        };
        assert_eq!(*cursor, 0);
        assert_eq!(
            entries,
            &vec![
                TagFacetEntry {
                    tag: "ghost".into(),
                    count: 0,
                    selected: true,
                },
                TagFacetEntry {
                    tag: "git".into(),
                    count: 1,
                    selected: false,
                },
            ]
        );
        // Deselect the stale tag and re-apply to restore the list.
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.filter.tags, vec!["git"]);
        assert_eq!(visible_names(&app), vec!["alpha"]);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn filter_all_matches_description_tags_shells_and_target_type() {
        let root = temp_root("search-all-fields");
        let mut app = App::new(root.clone()).unwrap();
        for alias in [
            AliasRecord {
                name: "a1".into(),
                executable: "tool".into(),
                description: "alpha desc".into(),
                tags: vec!["git".into(), "vcs".into()],
                shells: vec![aliasmgr_core::model::ShellKind::Bash],
                ..Default::default()
            },
            AliasRecord {
                name: "a2".into(),
                executable: "tool".into(),
                description: "beta desc".into(),
                tags: vec!["git".into()],
                shells: vec![aliasmgr_core::model::ShellKind::Bash],
                ..Default::default()
            },
            AliasRecord {
                name: "a3".into(),
                executable: "python3".into(),
                description: "gamma".into(),
                tags: vec!["other".into()],
                shells: vec![aliasmgr_core::model::ShellKind::Zsh],
                target_type: aliasmgr_core::model::TargetType::PythonScript,
                ..Default::default()
            },
            AliasRecord {
                name: "a4".into(),
                executable: "tool".into(),
                description: "pwsh target".into(),
                shells: vec![aliasmgr_core::model::ShellKind::PowerShell5],
                target_type: aliasmgr_core::model::TargetType::PowerShellScript,
                ..Default::default()
            },
            AliasRecord {
                name: "a5".into(),
                executable: "tool".into(),
                description: "cd target".into(),
                shells: vec![aliasmgr_core::model::ShellKind::PosixSh],
                target_type: aliasmgr_core::model::TargetType::ChangeDirectory,
                ..Default::default()
            },
        ] {
            AliasService::new(&app.database).create(alias).unwrap();
        }
        app.reload();
        let names = |app: &mut App, query: &str, fuzzy: bool, field: SearchField| {
            app.filter.field = field;
            app.filter.fuzzy = fuzzy;
            app.filter.tags.clear();
            app.filter.input.set_value(query);
            app.recompute_visible();
            visible_names(app)
        };
        assert_eq!(
            names(&mut app, "alpha", false, SearchField::All),
            vec!["a1"]
        );
        assert_eq!(
            names(&mut app, "git", false, SearchField::All),
            vec!["a1", "a2"]
        );
        assert_eq!(names(&mut app, "vcs", false, SearchField::All), vec!["a1"]);
        assert_eq!(names(&mut app, "zsh", false, SearchField::All), vec!["a3"]);
        assert_eq!(
            names(&mut app, "python", false, SearchField::All),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "alpa", false, SearchField::All),
            Vec::<String>::new()
        );
        assert_eq!(names(&mut app, "alpa", true, SearchField::All), vec!["a1"]);
        assert_eq!(
            names(&mut app, "python3", false, SearchField::Target),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "alpha", false, SearchField::Name),
            Vec::<String>::new()
        );
        assert_eq!(
            names(&mut app, "alpha", false, SearchField::Description),
            vec!["a1"]
        );
        assert_eq!(
            names(&mut app, "git", false, SearchField::Tags),
            vec!["a1", "a2"]
        );
        assert_eq!(
            names(&mut app, "zsh", false, SearchField::Shells),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "python", false, SearchField::TargetType),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "python_script", false, SearchField::All),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "pythonscript", false, SearchField::TargetType),
            vec!["a3"]
        );
        assert_eq!(
            names(&mut app, "native_executable", false, SearchField::All),
            vec!["a1", "a2"]
        );
        assert_eq!(
            names(&mut app, "powershell_script", false, SearchField::All),
            vec!["a4"]
        );
        assert_eq!(
            names(
                &mut app,
                "power_shell_script",
                false,
                SearchField::TargetType
            ),
            vec!["a4"]
        );
        assert_eq!(
            names(&mut app, "change_directory", false, SearchField::TargetType),
            vec!["a5"]
        );
        assert_eq!(
            names(&mut app, "powershell5", false, SearchField::Shells),
            vec!["a4"]
        );
        assert_eq!(
            names(&mut app, "power_shell5", false, SearchField::All),
            vec!["a4"]
        );
        assert_eq!(
            names(&mut app, "posix_sh", false, SearchField::All),
            vec!["a5"]
        );
        assert_eq!(
            names(&mut app, "posixsh", false, SearchField::Shells),
            vec!["a5"]
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sort_cycle_covers_every_core_field_preserves_descending_and_matches_core() {
        let root = temp_root("sort-all");
        let mut app = App::new(root.clone()).unwrap();
        seed_full(
            &app,
            "zeta",
            vec![ShellKind::Bash],
            &[],
            true,
            aliasmgr_core::model::TargetType::PythonScript,
            10,
        );
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            false,
            aliasmgr_core::model::TargetType::NativeExecutable,
            30,
        );
        app.reload();
        assert_eq!(visible_names(&app), vec!["alpha", "zeta"]);

        let assert_matches_core = |app: &App| {
            let query = SearchQuery {
                query: app.filter.input.value().to_string(),
                fuzzy: app.filter.fuzzy,
                field: app.filter.field,
                limit: 0,
                sort: app.filter.sort,
                descending: app.filter.descending,
                tag_filter: app.filter.tags.clone(),
            };
            let expected = search(&app.snapshot.aliases, &query)
                .into_iter()
                .map(|result| result.alias.name)
                .collect::<Vec<_>>();
            assert_eq!(visible_names(app), expected);
        };

        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        assert!(!app.filter.descending);
        assert!(app.status.text.contains("updated_at (ascending)"));
        assert_eq!(visible_names(&app), vec!["zeta", "alpha"]);
        assert_matches_core(&app);

        app.handle_key(key(KeyCode::Char('O')));
        assert!(app.filter.descending);
        assert_eq!(visible_names(&app), vec!["alpha", "zeta"]);
        assert_matches_core(&app);

        // Cycling keeps the user's descending choice and reflects it in status.
        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::CreatedAt);
        assert!(app.filter.descending);
        assert!(app.status.text.contains("created_at (descending)"));
        assert_eq!(visible_names(&app), vec!["alpha", "zeta"]);
        assert_matches_core(&app);

        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::TargetType);
        assert_eq!(visible_names(&app), vec!["zeta", "alpha"]);
        assert_matches_core(&app);

        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::Enabled);
        assert_eq!(visible_names(&app), vec!["zeta", "alpha"]);
        assert_matches_core(&app);

        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::Name);
        assert_eq!(visible_names(&app), vec!["zeta", "alpha"]);
        assert_matches_core(&app);

        app.handle_key(key(KeyCode::Char('o')));
        assert_eq!(app.filter.sort, SortField::UpdatedAt);
        assert_matches_core(&app);

        let summary = filter_summary_with_counts_in(Language::En, &app.filter, &app.tag_counts);
        assert!(summary.contains("sort: updated_at desc"), "{summary}");
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.filter.sort, SortField::Name);
        assert!(!app.filter.descending);
        assert_eq!(visible_names(&app), vec!["alpha", "zeta"]);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn multi_select_marks_toggles_selects_visible_and_esc_clears() {
        let root = temp_root("bulk-select");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            0,
        );
        seed_full(
            &app,
            "beta",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            1,
        );
        seed_full(&app, "gamma", vec![ShellKind::Bash], &[], true, target, 2);
        app.reload();

        app.handle_key(key(KeyCode::Char('v')));
        assert!(app.selection_mode);
        assert!(app.marked.is_empty());
        assert!(app.status.text.contains("multi-select"));

        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(marked_names(&app), vec!["alpha"]);
        assert!(
            app.database
                .get_alias_by_name("alpha")
                .unwrap()
                .unwrap()
                .enabled
        );

        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);
        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(marked_names(&app), vec!["alpha"]);
        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);

        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta", "gamma"]);
        assert!(app.status.text.contains("selected 3"));

        // v toggles the mode off and clears marks.
        app.handle_key(key(KeyCode::Char('v')));
        assert!(!app.selection_mode);
        assert!(app.marked.is_empty());
        assert!(app.status.text.contains("exited"));

        // Single-item Space still toggles enable/disable outside selection mode.
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char(' ')));
        wait_for_jobs(&mut app);
        assert!(
            !app.database
                .get_alias_by_name("alpha")
                .unwrap()
                .unwrap()
                .enabled
        );

        // `a` selects only rows visible under the current filter.
        app.handle_key(key(KeyCode::Char('v')));
        app.filter.input = TextInput::new("gamma");
        app.recompute_visible();
        assert_eq!(visible_names(&app), vec!["gamma"]);
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(marked_names(&app), vec!["gamma"]);
        // Esc exits multi-select without clearing the search filter.
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.selection_mode);
        assert!(app.marked.is_empty());
        assert_eq!(app.filter.input.value(), "gamma");
        assert_eq!(visible_names(&app), vec!["gamma"]);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn selection_prunes_deleted_records_on_refresh_and_editors_ignore_v() {
        let root = temp_root("bulk-select-refresh");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            0,
        );
        seed_full(&app, "beta", vec![ShellKind::Bash], &[], true, target, 1);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);

        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other).delete("beta").unwrap();
        drop(other);
        app.reload();
        assert_eq!(marked_names(&app), vec!["alpha"]);
        assert!(app.selection_mode);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.selection_mode);

        // `v` is plain text inside a dirty editor and does not clear the draft.
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(key(KeyCode::Char('v')));
        assert!(!app.selection_mode);
        assert!(matches!(app.screen, Screen::Editor(_)));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "unsaved".into();
        }
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.modal, Some(Modal::ConfirmDiscard)));
        app.handle_key(key(KeyCode::Char('n')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor kept");
        };
        assert_eq!(editor.draft.description, "unsaved");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_enable_disable_results_skip_and_start_one_auto_sync() {
        let root = temp_root("bulk-enable");
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        let alpha = seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            false,
            target.clone(),
            0,
        );
        let beta = seed_full(
            &app,
            "beta",
            vec![ShellKind::Zsh],
            &[],
            false,
            target.clone(),
            1,
        );
        let gamma = seed_full(
            &app,
            "gamma",
            vec![ShellKind::Bash, ShellKind::Zsh],
            &[],
            true,
            target,
            2,
        );
        app.reload();

        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        app.handle_key(key(KeyCode::Char('e')));
        assert!(!app.selection_mode);
        assert!(app.marked.is_empty());
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].name, "alpha");
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[0].shells, vec![ShellKind::Bash]);
        assert_eq!(results[1].name, "beta");
        assert_eq!(results[1].outcome, BulkOutcome::Updated);
        assert_eq!(results[1].shells, vec![ShellKind::Zsh]);
        assert_eq!(results[2].name, "gamma");
        assert_eq!(
            results[2].outcome,
            BulkOutcome::Skipped(BulkSkipReason::AlreadyEnabled)
        );
        assert!(results[2].shells.is_empty());
        assert!(app.status.text.contains("updated 2, skipped 1, failed 0"));
        assert!(app.status.text.contains("Bulk enable"));
        assert!(app.database.get_alias(alpha.id).unwrap().unwrap().enabled);
        assert_eq!(
            app.database.get_alias(alpha.id).unwrap().unwrap().revision,
            alpha.revision + 1
        );
        assert_eq!(
            app.database.get_alias(beta.id).unwrap().unwrap().revision,
            beta.revision + 1
        );
        assert_eq!(
            app.database.get_alias(gamma.id).unwrap().unwrap().revision,
            gamma.revision,
            "skipped item must not bump its revision"
        );
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { shells, reason })
                if shells == &vec![ShellKind::Bash, ShellKind::Zsh]
                    && reason == "bulk_enable"
        ));
        wait_for_jobs(&mut app);
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk results stay visible while auto-sync completes");
        };
        assert!(state.sync.contains("synced 2 shell(s)"), "{}", state.sync);
        assert!(!app.jobs.is_busy());
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // Disable all three: every item changes this time.
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        app.handle_key(key(KeyCode::Char('u')));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 3);
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { shells, reason })
                if shells == &vec![ShellKind::Bash, ShellKind::Zsh]
                    && reason == "bulk_disable"
        ));
        wait_for_jobs(&mut app);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // No marks: warn and do not write or start a job.
        app.handle_key(key(KeyCode::Char('v')));
        let before = app.snapshot.fingerprint.clone();
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.selection_mode);
        assert!(app.status.text.contains("no aliases marked"));
        assert_eq!(app.snapshot.fingerprint, before);
        assert!(!app.jobs.is_busy());

        // A busy background job refuses the bulk write before touching the DB.
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char(' ')));
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Char('u')));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.status.text.contains("background job"));
        assert!(!app.database.get_alias(alpha.id).unwrap().unwrap().enabled);
        assert!(app.selection_mode);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_enable_reports_stale_conflicts_without_overwriting() {
        let root = temp_root("bulk-enable-conflict");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            false,
            target.clone(),
            0,
        );
        seed_full(&app, "beta", vec![ShellKind::Bash], &[], false, target, 1);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));

        let other = Database::open(root.join("aliases.db")).unwrap();
        let beta = app.database.get_alias_by_name("beta").unwrap().unwrap();
        let mut external = beta.clone();
        external.description = "external edit".into();
        let external = AliasService::new(&other)
            .update_checked(external, beta.revision)
            .unwrap();
        drop(other);

        app.handle_key(key(KeyCode::Char('e')));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results[0].name, "alpha");
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[1].name, "beta");
        assert!(matches!(results[1].outcome, BulkOutcome::Conflict(_)));
        assert!(app.status.text.contains("updated 1, skipped 0, failed 1"));
        assert_eq!(app.status.kind, StatusKind::Warning);
        let stored = app.database.get_alias_by_name("beta").unwrap().unwrap();
        assert!(!stored.enabled, "conflict must not write the enable");
        assert_eq!(stored.description, "external edit");
        assert_eq!(stored.revision, external.revision);
        assert!(!app.jobs.is_busy(), "auto-sync is off in temp_root");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_delete_requires_confirmation_and_retires_tombstones_once() {
        let root = temp_root("bulk-delete");
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash, ShellKind::Zsh],
            &[],
            true,
            target.clone(),
            0,
        );
        seed_full(
            &app,
            "beta",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            1,
        );
        seed_full(&app, "gamma", vec![ShellKind::Zsh], &[], true, target, 2);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char(' ')));
        select_name(&mut app, "beta");
        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);

        app.handle_key(key(KeyCode::Char('d')));
        let Some(Modal::ConfirmBulkDelete { aliases }) = &app.modal else {
            panic!("bulk delete confirm modal");
        };
        assert_eq!(
            aliases
                .iter()
                .map(|alias| alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        app.handle_key(key(KeyCode::Char('n')));
        assert!(app.modal.is_none());
        assert!(app.selection_mode);
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);
        assert!(app.database.get_alias_by_name("alpha").unwrap().is_some());
        assert!(app.status.text.contains("cancelled"));

        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(app.selection_mode);
        assert!(app.database.get_alias_by_name("beta").unwrap().is_some());

        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!app.selection_mode);
        assert!(app.marked.is_empty());
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[0].shells, vec![ShellKind::Bash, ShellKind::Zsh]);
        assert_eq!(results[1].outcome, BulkOutcome::Updated);
        assert_eq!(results[1].shells, vec![ShellKind::Bash]);
        assert!(app.status.text.contains("updated 2, skipped 0, failed 0"));
        assert!(app.database.get_alias_by_name("alpha").unwrap().is_none());
        assert!(app.database.get_alias_by_name("beta").unwrap().is_none());
        assert!(app.database.get_alias_by_name("gamma").unwrap().is_some());
        let mut bash_retired = app
            .database
            .managed_name_set(&ShellKind::Bash)
            .unwrap()
            .retired;
        bash_retired.sort();
        assert_eq!(bash_retired, vec!["alpha", "beta"]);
        assert_eq!(
            app.database
                .managed_name_set(&ShellKind::Zsh)
                .unwrap()
                .retired,
            vec!["alpha"]
        );
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::AutoSync { shells, reason })
                if shells == &vec![ShellKind::Bash, ShellKind::Zsh]
                    && reason == "bulk_delete"
        ));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::BulkResult(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_delete_reports_stale_and_missing_items_without_rollback() {
        let root = temp_root("bulk-delete-partial");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            0,
        );
        seed_full(
            &app,
            "beta",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            1,
        );
        seed_full(&app, "gamma", vec![ShellKind::Bash], &[], true, target, 2);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));

        let other = Database::open(root.join("aliases.db")).unwrap();
        let beta = app.database.get_alias_by_name("beta").unwrap().unwrap();
        let mut external = beta.clone();
        external.description = "external edit".into();
        AliasService::new(&other)
            .update_checked(external, beta.revision)
            .unwrap();
        AliasService::new(&other).delete("gamma").unwrap();
        drop(other);

        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].name, "alpha");
        assert_eq!(results[0].outcome, BulkOutcome::Updated);
        assert_eq!(results[1].name, "beta");
        assert!(matches!(results[1].outcome, BulkOutcome::Conflict(_)));
        assert_eq!(results[2].name, "gamma");
        assert_eq!(results[2].outcome, BulkOutcome::NotFound);
        assert!(app.status.text.contains("updated 1, skipped 0, failed 2"));
        assert_eq!(app.status.kind, StatusKind::Warning);
        assert!(app.database.get_alias_by_name("alpha").unwrap().is_none());
        let stored = app.database.get_alias_by_name("beta").unwrap().unwrap();
        assert_eq!(stored.description, "external edit");
        assert!(app.database.get_alias_by_name("gamma").unwrap().is_none());
        let retired = app
            .database
            .managed_name_set(&ShellKind::Bash)
            .unwrap()
            .retired;
        assert!(retired.contains(&"alpha".to_string()));
        assert!(
            !retired.contains(&"beta".to_string()),
            "a conflicted delete must not write a tombstone for beta"
        );
        assert!(!app.jobs.is_busy(), "auto-sync is off in temp_root");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_tag_modal_normalizes_adds_removes_skips_cancels_and_reports_conflicts() {
        assert_eq!(
            parse_tag_input(" work , ops , work , "),
            vec!["work", "ops"]
        );
        assert!(parse_tag_input(" , ").is_empty());
        let root = temp_root("bulk-tag");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        let alpha = seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &["git"],
            true,
            target.clone(),
            0,
        );
        let beta = seed_full(
            &app,
            "beta",
            vec![ShellKind::Bash],
            &["git"],
            true,
            target.clone(),
            1,
        );
        let gamma = seed_full(
            &app,
            "gamma",
            vec![ShellKind::Bash],
            &["base"],
            true,
            target,
            2,
        );
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));

        app.handle_key(key(KeyCode::Char('t')));
        assert!(matches!(
            app.modal,
            Some(Modal::BulkTag {
                operation: BulkOperation::AddTag,
                ..
            })
        ));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.modal.is_some());
        assert!(app.status.text.contains("at least one non-empty tag"));
        assert_eq!(
            app.database.get_alias(alpha.id).unwrap().unwrap().tags,
            vec!["git"]
        );

        type_chars(&mut app, " work , ops , work ,");
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.selection_mode);
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 3);
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert!(app.status.text.contains("updated 3, skipped 0, failed 0"));
        assert_eq!(
            app.database.get_alias(alpha.id).unwrap().unwrap().tags,
            vec!["git", "work", "ops"]
        );
        assert_eq!(
            app.database.get_alias(beta.id).unwrap().unwrap().tags,
            vec!["git", "work", "ops"]
        );
        assert_eq!(
            app.database.get_alias(gamma.id).unwrap().unwrap().tags,
            vec!["base", "work", "ops"]
        );
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result");
        };
        assert!(state.sync.contains("auto-sync is off"), "{}", state.sync);
        assert!(!app.jobs.is_busy());
        app.handle_key(key(KeyCode::Esc));

        // Remove from two aliases; then remove an absent tag -> skip.
        app.handle_key(key(KeyCode::Char('v')));
        select_name(&mut app, "beta");
        app.handle_key(key(KeyCode::Char(' ')));
        select_name(&mut app, "gamma");
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('T')));
        type_chars(&mut app, " work , nope ");
        app.handle_key(key(KeyCode::Enter));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 2);
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert_eq!(
            app.database.get_alias(beta.id).unwrap().unwrap().tags,
            vec!["git", "ops"]
        );
        assert_eq!(
            app.database.get_alias(gamma.id).unwrap().unwrap().tags,
            vec!["base", "ops"]
        );
        app.handle_key(key(KeyCode::Esc));

        app.handle_key(key(KeyCode::Char('v')));
        select_name(&mut app, "beta");
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('T')));
        type_chars(&mut app, "work");
        app.handle_key(key(KeyCode::Enter));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].outcome,
            BulkOutcome::Skipped(BulkSkipReason::TagNotPresent)
        );
        assert!(app.status.text.contains("updated 0, skipped 1, failed 0"));
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result");
        };
        assert!(state.sync.contains("no successful changes"));
        assert!(!app.jobs.is_busy());
        app.handle_key(key(KeyCode::Esc));

        // Esc cancels the tag modal and keeps marks and data untouched.
        app.handle_key(key(KeyCode::Char('v')));
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('T')));
        type_chars(&mut app, "git");
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(app.selection_mode);
        assert_eq!(marked_names(&app), vec!["alpha"]);
        assert_eq!(
            app.database.get_alias(alpha.id).unwrap().unwrap().tags,
            vec!["git", "work", "ops"]
        );
        assert!(app.status.text.contains("cancelled"));
        app.handle_key(key(KeyCode::Esc));

        // A stale target reports a conflict and is not silently overwritten.
        app.handle_key(key(KeyCode::Char('v')));
        select_name(&mut app, "alpha");
        app.handle_key(key(KeyCode::Char(' ')));
        let other = Database::open(root.join("aliases.db")).unwrap();
        let stored = app.database.get_alias(alpha.id).unwrap().unwrap();
        let mut external = stored.clone();
        external.description = "external edit".into();
        let external = AliasService::new(&other)
            .update_checked(external, stored.revision)
            .unwrap();
        drop(other);
        app.handle_key(key(KeyCode::Char('t')));
        type_chars(&mut app, "fresh");
        app.handle_key(key(KeyCode::Enter));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 1);
        assert!(matches!(results[0].outcome, BulkOutcome::Conflict(_)));
        let stored = app.database.get_alias(alpha.id).unwrap().unwrap();
        assert_eq!(stored.description, "external edit");
        assert_eq!(stored.revision, external.revision);
        assert_eq!(stored.tags, vec!["git", "work", "ops"]);
        assert!(app.status.text.contains("failed 1"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_actions_include_marks_hidden_by_filter() {
        let root = temp_root("bulk-hidden-marks");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        let alpha = seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            true,
            target.clone(),
            0,
        );
        let beta = seed_full(&app, "beta", vec![ShellKind::Bash], &[], true, target, 1);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);

        // The filter hides beta from the list, but the mark is retained and
        // bulk enable/disable must still act on both marked records.
        app.filter.input = TextInput::new("alpha");
        app.recompute_visible();
        assert_eq!(visible_names(&app), vec!["alpha"]);
        assert_eq!(marked_names(&app), vec!["alpha", "beta"]);

        app.handle_key(key(KeyCode::Char('u')));
        let results = bulk_results(&app).to_vec();
        assert_eq!(
            results
                .iter()
                .map(|result| result.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert!(!app.database.get_alias(alpha.id).unwrap().unwrap().enabled);
        assert!(!app.database.get_alias(beta.id).unwrap().unwrap().enabled);
        assert!(app.status.text.contains("updated 2, skipped 0, failed 0"));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // Tag add with a hidden mark updates both records too.
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(visible_names(&app), vec!["alpha", "beta"]);
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        app.filter.input = TextInput::new("alpha");
        app.recompute_visible();
        assert_eq!(visible_names(&app), vec!["alpha"]);
        app.handle_key(key(KeyCode::Char('t')));
        type_chars(&mut app, "hidden");
        app.handle_key(key(KeyCode::Enter));
        let results = bulk_results(&app).to_vec();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].name, "alpha");
        assert_eq!(results[1].name, "beta");
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert_eq!(
            app.database.get_alias(alpha.id).unwrap().unwrap().tags,
            vec!["hidden"]
        );
        assert_eq!(
            app.database.get_alias(beta.id).unwrap().unwrap().tags,
            vec!["hidden"]
        );
        app.handle_key(key(KeyCode::Esc));

        // Delete confirmation and execution include the hidden mark as well.
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(visible_names(&app), vec!["alpha", "beta"]);
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char('a')));
        app.filter.input = TextInput::new("alpha");
        app.recompute_visible();
        assert_eq!(visible_names(&app), vec!["alpha"]);
        app.handle_key(key(KeyCode::Char('d')));
        let Some(Modal::ConfirmBulkDelete { aliases }) = &app.modal else {
            panic!("bulk delete confirm");
        };
        assert_eq!(
            aliases
                .iter()
                .map(|alias| alias.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        app.handle_key(key(KeyCode::Char('y')));
        let results = bulk_results(&app).to_vec();
        assert_eq!(
            results
                .iter()
                .map(|result| result.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        assert!(results
            .iter()
            .all(|result| result.outcome == BulkOutcome::Updated));
        assert!(app.database.get_alias(alpha.id).unwrap().is_none());
        assert!(app.database.get_alias(beta.id).unwrap().is_none());
        let mut retired = app
            .database
            .managed_name_set(&ShellKind::Bash)
            .unwrap()
            .retired;
        retired.sort();
        assert_eq!(retired, vec!["alpha", "beta"]);
        assert!(app.status.text.contains("updated 2, skipped 0, failed 0"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_result_s_starts_sync_and_auto_sync_failures_update_state() {
        // End-to-end: auto-sync off leaves a "press s to sync" instruction,
        // and `s` on the BulkResult screen actually starts a sync job.
        let root = temp_root("bulk-result-s-off");
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(
            &app,
            "alpha",
            vec![ShellKind::Bash],
            &[],
            false,
            target.clone(),
            0,
        );
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('e')));
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result");
        };
        assert_eq!(state.sync, "auto-sync is off; press s to sync");
        assert!(app
            .status
            .text
            .contains("auto-sync is off; press s to sync"));
        assert!(!app.jobs.is_busy());
        app.handle_key(key(KeyCode::Char('s')));
        assert!(
            matches!(app.jobs.running(), Some(JobKind::Sync)),
            "s on BulkResult must start a sync job, got {:?}",
            app.jobs.running()
        );
        assert!(app.status.text.contains("syncing in the background"));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(!app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Partial auto-sync failure updates the BulkResult sync line and `s`
        // starts a sync job instead of being a dead key.
        let root = temp_root("bulk-result-s-failed");
        let mut app = App::new(root.clone()).unwrap();
        app.screen = Screen::BulkResult(BulkResultState {
            operation: BulkOperation::Enable,
            results: vec![BulkItemResult {
                id: Uuid::new_v4(),
                name: "alpha".into(),
                outcome: BulkOutcome::Updated,
                shells: vec![ShellKind::Bash],
            }],
            sync: "auto-syncing 1 shell(s) in the background; the database is already committed"
                .into(),
            scroll: 0,
        });
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "bulk_enable".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 2,
                results: vec![sync_outcome(
                    &root,
                    ShellKind::Bash,
                    ShellStatus::Failed,
                    true,
                )],
            })),
        });
        app.poll_jobs();
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result kept");
        };
        assert_eq!(
            state.sync,
            "auto-sync finished with failures; press s to retry"
        );
        assert!(app.status.text.contains("press s to retry"));
        assert!(!app.jobs.is_busy());
        app.handle_key(key(KeyCode::Char('s')));
        assert!(matches!(app.jobs.running(), Some(JobKind::Sync)));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(!app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // An orchestration error also updates the result line and `s` works.
        let root = temp_root("bulk-result-s-error");
        let mut app = App::new(root.clone()).unwrap();
        app.screen = Screen::BulkResult(BulkResultState {
            operation: BulkOperation::Delete,
            results: vec![BulkItemResult {
                id: Uuid::new_v4(),
                name: "alpha".into(),
                outcome: BulkOutcome::Updated,
                shells: vec![ShellKind::Bash],
            }],
            sync: "auto-syncing 1 shell(s) in the background; the database is already committed"
                .into(),
            scroll: 0,
        });
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "bulk_delete".into(),
            },
            result: JobResult::Sync(Err("lock busy".into())),
        });
        app.poll_jobs();
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result kept");
        };
        assert_eq!(state.sync, "auto-sync failed: lock busy; press s to retry");
        assert!(app.status.text.contains("press s to retry"));
        app.handle_key(key(KeyCode::Char('s')));
        assert!(matches!(app.jobs.running(), Some(JobKind::Sync)));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(!app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sync_report_s_retries_failed_shells_or_starts_a_full_sync() {
        let root = temp_root("sync-report-s");
        let mut app = App::new(root.clone()).unwrap();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 3,
                results: vec![
                    sync_outcome(&root, ShellKind::Bash, ShellStatus::Failed, true),
                    sync_outcome(&root, ShellKind::Zsh, ShellStatus::Ok, true),
                ],
            },
            scroll: 0,
            retry: false,
            auto: Some("save".into()),
        });
        app.handle_key(key(KeyCode::Char('s')));
        assert!(
            matches!(
                app.jobs.running(),
                Some(JobKind::SyncRetry(shells)) if shells == &vec![ShellKind::Bash]
            ),
            "s on a report with failures retries only failed shells, got {:?}",
            app.jobs.running()
        );
        assert!(app.status.text.contains("retrying 1 failed shell"));
        wait_for_jobs(&mut app);
        assert!(!app.jobs.is_busy());

        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 4,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.handle_key(key(KeyCode::Char('s')));
        assert!(
            matches!(app.jobs.running(), Some(JobKind::Sync)),
            "s on an all-ok report starts a full sync, got {:?}",
            app.jobs.running()
        );
        assert!(app.status.text.contains("syncing in the background"));
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(!app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn prepare_uninstall_files(root: &std::path::Path) -> PathBuf {
        std::fs::write(root.join("generated/bash.sh"), "generated\n").unwrap();
        std::fs::write(root.join("operation.journal"), "state=completed\n").unwrap();
        std::fs::create_dir_all(root.join("backups/rc")).unwrap();
        std::fs::write(root.join("backups/rc/old.bak"), "old backup\n").unwrap();
        let target = root.join("target.py");
        std::fs::write(&target, "print(1)\n").unwrap();
        target
    }

    #[test]
    fn tui_uninstall_retain_runs_in_background_and_keeps_data() {
        let _home = crate::test_support::HomeGuard::new("retain");
        let root = temp_root("uninstall-retain");
        let target = prepare_uninstall_files(&root);
        let profile = root.join("bashrc");
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        let names_before: Vec<String> = app
            .snapshot
            .aliases
            .iter()
            .map(|alias| alias.name.clone())
            .collect();

        app.handle_key(key(KeyCode::Char('U')));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("U must open the uninstall screen");
        };
        assert_eq!(state.phase, UninstallPhase::Choose);
        assert_eq!(state.mode, aliasmgr_core::uninstall::UninstallMode::Retain);
        assert!(state
            .plan
            .loaders
            .iter()
            .any(|loader| loader.target == profile
                && !loader.state.is_blocked()
                && loader.will_remove_block));

        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Confirm
        ));
        app.handle_key(key(KeyCode::Char('y')));
        // The worker is spawned; the UI does not block and the DB handle is
        // released until the result arrives.
        assert!(app.database_detached);
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Running
        ));
        wait_for_jobs(&mut app);
        assert!(!app.jobs.is_busy());
        assert!(!app.database_detached);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("aliases.db.open.lock").exists());
        assert!(root.join("generated/bash.sh").exists());
        assert!(root.join("operation.journal").exists());
        assert!(root.join("backups/rc/old.bak").exists());
        assert!(root.join("config.toml").exists());
        assert!(target.exists());
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(!content.contains(aliasmgr_core::shells::common::START_MARKER));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("result screen must stay open");
        };
        assert_eq!(state.phase, UninstallPhase::Result);
        let report = state.report.as_ref().expect("result report");
        assert!(report.is_success());
        assert!(report.loader_removed);
        assert_eq!(report.removed_loader_blocks, vec![profile.clone()]);
        assert!(!report.profile_backups.is_empty());
        assert!(report.removed_files.is_empty());
        assert_eq!(report.retained_files.len(), 4);
        assert!(app.status.text.contains("Uninstall completed"));

        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        let names_after: Vec<String> = app
            .snapshot
            .aliases
            .iter()
            .map(|alias| alias.name.clone())
            .collect();
        assert_eq!(names_before, names_after);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tui_uninstall_purge_needs_second_confirm_and_refreshes_state() {
        let _home = crate::test_support::HomeGuard::new("purge");
        let root = temp_root("uninstall-purge");
        let target = prepare_uninstall_files(&root);
        let profile = root.join("bashrc");
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        assert!(!app.snapshot.aliases.is_empty());

        app.handle_key(key(KeyCode::Char('U')));
        app.handle_key(key(KeyCode::Char('p')));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("uninstall screen expected");
        };
        assert_eq!(state.mode, aliasmgr_core::uninstall::UninstallMode::Purge);
        assert!(state.plan.purge_deletions.len() >= 3);
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Confirm
        ));
        // First y only opens the extra purge confirmation.
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::ConfirmPurge
        ));
        assert!(!app.jobs.is_busy());
        assert!(!app.database_detached);
        // n/Esc cancels safely; reopening goes through both confirmations.
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(root.join("aliases.db").exists());
        app.handle_key(key(KeyCode::Char('U')));
        app.handle_key(key(KeyCode::Char('p')));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.database_detached);
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Running
        ));
        wait_for_jobs(&mut app);
        assert!(!app.jobs.is_busy());
        assert!(app.database_detached, "purged DB stays detached on result");
        assert!(!root.join("aliases.db").exists());
        assert!(!root.join("aliases.db.open.lock").exists());
        assert!(!root.join("generated/bash.sh").exists());
        assert!(!root.join("operation.journal").exists());
        assert!(target.exists(), "target files are never deleted");
        assert!(root.join("backups/rc/old.bak").exists());
        assert!(root.join("config.toml").exists());
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(!content.contains(aliasmgr_core::shells::common::START_MARKER));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("result screen expected");
        };
        assert_eq!(state.phase, UninstallPhase::Result);
        let report = state.report.as_ref().expect("report");
        assert_eq!(report.mode, aliasmgr_core::uninstall::UninstallMode::Purge);
        assert!(report.is_success());
        assert!(report
            .removed_files
            .iter()
            .any(|p| p.ends_with("aliases.db")));
        assert!(app.snapshot.aliases.is_empty());

        // Returning to Browse creates a fresh empty DB so the TUI stays usable.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!app.database_detached);
        assert!(root.join("aliases.db").exists());
        assert!(app.snapshot.aliases.is_empty());
        assert!(app.status.text.contains("fresh empty database"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tui_uninstall_purge_quit_from_result_leaves_data_purged() {
        let _home = crate::test_support::HomeGuard::new("purge-quit");
        let root = temp_root("uninstall-purge-quit");
        prepare_uninstall_files(&root);
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        app.handle_key(key(KeyCode::Char('U')));
        app.handle_key(key(KeyCode::Char('p')));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        assert!(!root.join("aliases.db").exists());
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
        assert!(!root.join("aliases.db").exists());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tui_uninstall_purge_reopen_failure_stays_on_result_until_retry_succeeds() {
        let _home = crate::test_support::HomeGuard::new("purge-reopen-failure");
        let root = temp_root("uninstall-purge-reopen-failure");
        prepare_uninstall_files(&root);
        let mut app = App::new(root.clone()).unwrap();
        seed(&app, "gs", "git");
        app.reload();
        app.handle_key(key(KeyCode::Char('U')));
        app.handle_key(key(KeyCode::Char('p')));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        assert!(app.database_detached);
        assert!(!root.join("aliases.db").exists());
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Result
        ));

        // Block reopening aliases.db with a directory: leaving must keep the
        // user on the result screen with the placeholder detached and the
        // error visible, never silently switch to Browse.
        std::fs::create_dir_all(root.join("aliases.db")).unwrap();
        app.handle_key(key(KeyCode::Esc));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("failed reopen must stay on the uninstall result screen");
        };
        assert_eq!(state.phase, UninstallPhase::Result);
        assert!(state.report.is_some(), "result report must be kept");
        assert!(state.error.is_some());
        assert!(app.database_detached);
        assert!(app.status.kind == StatusKind::Error);
        // No write path is reachable from the result screen: `n` must not
        // open the editor or let a draft target the placeholder DB.
        app.handle_key(key(KeyCode::Char('n')));
        assert!(matches!(app.screen, Screen::Uninstall(_)));

        // Once the obstacle is gone, Enter retries the reopen and returns to
        // Browse with a real fresh empty database.
        std::fs::remove_dir_all(root.join("aliases.db")).unwrap();
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!app.database_detached);
        assert!(root.join("aliases.db").is_file());
        assert!(app.snapshot.aliases.is_empty());
        assert!(app.status.text.contains("fresh empty database"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tui_uninstall_blocked_profile_refuses_and_writes_nothing() {
        let _home = crate::test_support::HomeGuard::new("blocked");
        let root = temp_root("uninstall-blocked");
        let profile = root.join("bashrc");
        let malformed = format!(
            "before\n{}\nuser middle\n{}\nafter\n",
            aliasmgr_core::shells::common::END_MARKER,
            aliasmgr_core::shells::common::START_MARKER
        );
        std::fs::write(&profile, &malformed).unwrap();
        std::fs::write(root.join("generated/bash.sh"), "generated\n").unwrap();
        let mut app = App::new(root.clone()).unwrap();
        app.handle_key(key(KeyCode::Char('U')));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("uninstall screen expected");
        };
        assert!(state.is_blocked());
        assert!(state
            .plan
            .blockers
            .iter()
            .any(|blocker| blocker.code == "loader_unsafe"));
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Choose
        ));
        let Screen::Uninstall(state) = &app.screen else {
            panic!("still on uninstall screen");
        };
        assert!(state.error.is_some());
        assert!(!app.jobs.is_busy());
        assert!(app.status.text.is_empty() || !app.status.text.contains("completed"));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), malformed);
        assert!(root.join("aliases.db").exists());
        assert!(root.join("generated/bash.sh").exists());
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn u_key_is_text_inside_editor_and_filter_and_refused_while_job_busy() {
        let _home = crate::test_support::HomeGuard::new("u-key");
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        let before = match &app.screen {
            Screen::Editor(editor) => editor.draft.name.clone(),
            _ => panic!("editor expected"),
        };
        app.handle_key(key(KeyCode::Char('U')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("U must not leave the editor");
        };
        assert_eq!(editor.draft.name, format!("{before}U"));

        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('n')));
        if let Some(Modal::ConfirmDiscard) = &app.modal {
            app.handle_key(key(KeyCode::Char('y')));
        }
        if !matches!(app.screen, Screen::Browse) {
            app.screen = Screen::Browse;
        }
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_key(key(KeyCode::Char('U')));
        assert_eq!(app.filter.input.value(), "U");
        assert!(matches!(app.screen, Screen::Browse));
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Esc));

        // A busy background job refuses to start an uninstall without
        // detaching the database.
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('U')));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!app.database_detached);
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == UninstallPhase::Confirm && state.error.is_some()
        ));
        assert!(app.status.text.to_lowercase().contains("background"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    fn ctrl_alt(character: char) -> KeyEvent {
        KeyEvent::new(
            KeyCode::Char(character),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        )
    }

    #[test]
    fn bracketed_paste_is_sanitized_and_routed_only_to_text_inputs() {
        // Browse list (no text target): paste is ignored and cannot trigger q.
        let (root, mut app) = app_with_two();
        app.handle_paste("q\n".into());
        assert!(!app.should_quit);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!app.filter.active);
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_paste("alpha\r\nbeta\tq".into());
        assert!(app.filter.active, "paste must not submit the filter");
        assert_eq!(app.filter.input.value(), "alpha  beta q");
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.filter.active);

        // Rename modal: paste lands in the input; newline/`y` never confirm.
        app.handle_key(key(KeyCode::Char('r')));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.clear();
        } else {
            panic!("rename modal");
        }
        app.handle_paste("renamed\ny".into());
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert_eq!(input.value(), "renamed y"),
            other => panic!("rename modal must stay open: {other:?}"),
        }
        assert!(matches!(app.screen, Screen::Browse));
        app.handle_key(key(KeyCode::Esc));

        // Non-text modal (delete confirm) ignores paste entirely.
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_paste("y".into());
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        assert_eq!(app.snapshot.aliases.len(), 2);
        app.handle_key(key(KeyCode::Esc));

        // Editor text field and list sub-input keep focus and receive text.
        app.handle_key(key(KeyCode::Char('n')));
        app.handle_paste("新建\n alias".into());
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.field, Field::Name);
            assert_eq!(editor.input.value(), "新建  alias");
        } else {
            panic!("editor");
        }
        if let Screen::Editor(editor) = &mut app.screen {
            editor.field = Field::FixedArgs;
            editor.list_input = Some(TextInput::default());
        }
        app.handle_paste("one\ntwo".into());
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.field, Field::FixedArgs);
            assert_eq!(
                editor.list_input.as_ref().map(|input| input.value()),
                Some("one two")
            );
        } else {
            panic!("editor");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Import and export path inputs: paste never starts a preview/export.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('I')));
        app.handle_paste("C:\\data\\in.json\n".into());
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.path_input.value(), "C:\\data\\in.json ");
                assert!(state.path.is_none());
            }
            _ => panic!("import screen"),
        }
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('X')));
        app.handle_paste("out\n.json".into());
        match &app.screen {
            Screen::Export(state) => {
                assert_eq!(state.phase, ExportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.path_input.value(), "out .json");
            }
            _ => panic!("export screen"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Settings text field receives sanitized paste and commits the draft.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Tab));
        }
        app.handle_paste("12\n34".into());
        if let Screen::Settings(state) = &app.screen {
            assert_eq!(state.field, SettingsField::RcKeep);
            assert_eq!(state.input.value(), "1012 34");
            assert_eq!(state.draft.rc_keep, "1012 34");
        } else {
            panic!("settings screen");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn altgr_characters_reach_search_rename_editor_settings_import_export_and_setup() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_key(ctrl_alt('@'));
        assert_eq!(app.filter.input.value(), "@");
        app.handle_key(key(KeyCode::Esc));

        app.handle_key(key(KeyCode::Char('r')));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.clear();
        }
        app.handle_key(ctrl_alt('['));
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert_eq!(input.value(), "["),
            other => panic!("rename modal: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));

        app.handle_key(key(KeyCode::Char('n')));
        app.handle_key(ctrl_alt('{'));
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "{");
        } else {
            panic!("editor");
        }
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(app.screen, Screen::Browse));

        app.handle_key(key(KeyCode::Char('S')));
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Tab));
        }
        app.handle_key(ctrl_alt('@'));
        if let Screen::Settings(state) = &app.screen {
            assert_eq!(state.field, SettingsField::RcKeep);
            assert_eq!(state.input.value(), "10@");
            assert!(state.draft.rc_keep.ends_with('@'));
        } else {
            panic!("settings");
        }
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('y')));

        app.handle_key(key(KeyCode::Char('I')));
        app.handle_key(ctrl_alt('~'));
        match &app.screen {
            Screen::Import(state) => assert_eq!(state.path_input.value(), "~"),
            _ => panic!("import"),
        }
        app.handle_key(key(KeyCode::Esc));

        app.handle_key(key(KeyCode::Char('X')));
        app.handle_key(ctrl_alt('\\'));
        match &app.screen {
            Screen::Export(state) => assert_eq!(state.path_input.value(), "\\"),
            _ => panic!("export"),
        }
        app.handle_key(key(KeyCode::Esc));

        // Shell setup path input uses the same TextInput rules.
        let paths = AppPaths { root: root.clone() };
        let mut setup =
            crate::shell_setup_ui::SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[])
                .unwrap();
        setup.inject_rows_for_test(vec![aliasmgr_core::detection::ShellInstallation {
            kind: ShellKind::Bash,
            executable: None,
            detected: false,
            source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
            version: None,
            wsl: false,
        }]);
        app.screen = Screen::ShellSetup(Box::new(setup));
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(ctrl_alt('@'));
        match &app.screen {
            Screen::ShellSetup(state) => {
                let (executable, _, _) = state.path_input_values_for_test().expect("path input");
                assert_eq!(executable, "@");
            }
            _ => panic!("shell setup"),
        }
        // Ctrl+Alt+S stays the explicit save shortcut, not an input character.
        app.handle_key(ctrl_alt('s'));
        match &app.screen {
            Screen::ShellSetup(state) => {
                let (executable, _, _) = state.path_input_values_for_test().expect("path input");
                assert_eq!(executable, "@");
            }
            _ => panic!("shell setup"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn ctrl_c_and_q_during_a_running_job_ask_and_wait_for_write_jobs() {
        let (root, mut app) = app_with_two();
        // A write job (sync writes generated files) requires confirmation and
        // the TUI must wait for it before exiting.
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        match &app.modal {
            Some(Modal::ConfirmQuitBusy { job, read_only }) => {
                assert!(!read_only, "sync writes generated files");
                assert!(job.contains("sync"), "{job}");
            }
            other => panic!("expected busy quit modal, got {other:?}"),
        }
        assert!(!app.should_quit);
        assert!(!app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('n')));
        assert!(app.modal.is_none());
        assert!(!app.should_quit);
        // q follows the same path.
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: false,
                ..
            })
        ));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.modal.is_none());
        assert!(app.quit_after_jobs);
        assert!(
            !app.should_quit,
            "must wait for the write job before exiting"
        );
        assert!(
            app.status.text.contains("Waiting for"),
            "{}",
            app.status.text
        );
        // The job completes; only then does the TUI exit.
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(!app.jobs.is_busy());
        assert!(app.should_quit, "pending quit completes after the job");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Read-only job: quitting discards its result immediately after
        // confirmation and never reports it.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Char('q')));
        match &app.modal {
            Some(Modal::ConfirmQuitBusy { read_only, .. }) => assert!(read_only),
            other => panic!("expected read-only busy modal, got {other:?}"),
        }
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.should_quit);
        assert!(!app.quit_after_jobs);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn confirmed_draft_quit_waits_for_a_running_write_job() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('x')));
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: false,
                ..
            })
        ));
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn uninstall_running_q_and_ctrl_c_open_the_safe_quit_modal() {
        let _home = crate::test_support::HomeGuard::new("uninstall-busy-quit");
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Uninstall {
            mode: aliasmgr_core::uninstall::UninstallMode::Retain,
        });
        let mut state = UninstallState::new(&root, Language::En);
        state.begin_running();
        app.screen = Screen::Uninstall(Box::new(state));
        // Ordinary keys stay ignored while running.
        app.handle_key(key(KeyCode::Char('j')));
        assert!(matches!(app.screen, Screen::Uninstall(_)));
        // q opens the safe quit dialog instead of silently doing nothing.
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: false,
                ..
            })
        ));
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: false,
                ..
            })
        ));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn too_small_quit_waits_for_write_jobs_but_drops_read_only_jobs() {
        let (root, mut app) = app_with_two();
        app.too_small = true;
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.quit_after_jobs);
        assert!(!app.should_quit);
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        app.too_small = true;
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
        assert!(!app.quit_after_jobs);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_on_import_keeps_the_input_draft_and_offers_the_report_via_f6() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::AutoSync {
            shells: vec![ShellKind::Bash],
            reason: "save".into(),
        });
        app.set_sync_origin_current_for_test(); // started on Browse
        app.handle_key(key(KeyCode::Char('I')));
        if let Screen::Import(state) = &mut app.screen {
            state.path_input = TextInput::new("draft-path.json");
        }
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "save".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            })),
        });
        app.poll_jobs();
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert_eq!(state.path_input.value(), "draft-path.json");
            }
            other => panic!("auto-sync must not replace the Import screen: {other:?}"),
        }
        assert!(!app.jobs.is_busy());
        assert!(app.has_stashed_sync_report());
        assert!(app.status.text.contains("F6"), "{}", app.status.text);
        // F6 opens the report; Esc restores the Import draft.
        app.handle_key(key(KeyCode::F(6)));
        match &app.screen {
            Screen::SyncReport(state) => assert_eq!(state.auto.as_deref(), Some("save")),
            other => panic!("expected stashed sync report, got {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Import(state) => assert_eq!(state.path_input.value(), "draft-path.json"),
            other => panic!("Esc must restore the Import screen: {other:?}"),
        }
        assert!(!app.has_stashed_sync_report());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn manual_sync_replaces_only_the_same_view_and_deduplicates_requests() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.set_sync_origin_current_for_test();
        // A duplicate start is refused while the first job runs.
        app.start_sync();
        assert!(
            app.status.text.contains("another background job"),
            "{}",
            app.status.text
        );
        assert!(matches!(app.jobs.running(), Some(JobKind::Sync)));
        // The user moves to Settings before completion.
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.set_field(crate::settings::SettingsField::RcKeep);
            state.input.set_value("42");
        }
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            })),
        });
        app.poll_jobs();
        match &app.screen {
            Screen::Settings(state) => assert_eq!(state.input.value(), "42"),
            other => panic!("sync completion must not replace Settings: {other:?}"),
        }
        assert!(app.has_stashed_sync_report());
        assert!(app.status.text.contains("F6"), "{}", app.status.text);
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => assert_eq!(state.input.value(), "42"),
            other => panic!("Esc returns to the original Settings screen: {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Same view: the report opens in place, as before.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.set_sync_origin_current_for_test();
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(!app.has_stashed_sync_report());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Failure away keeps the screen and reports the error (no report to
        // stash), and a failed job never replaces the view.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.set_sync_origin_current_for_test();
        app.handle_key(key(KeyCode::Char('S')));
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Err("lock busy".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Settings(_)));
        assert!(app.status.text.contains("lock busy"), "{}", app.status.text);
        assert!(!app.has_stashed_sync_report());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_away_from_browse_keeps_screen_and_stashes_report() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::AutoSync {
            shells: vec![ShellKind::Bash],
            reason: "delete".into(),
        });
        app.set_sync_origin_current_for_test();
        app.handle_key(key(KeyCode::Char('S')));
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "delete".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: vec![sync_outcome(
                    &root,
                    ShellKind::Bash,
                    ShellStatus::Failed,
                    true,
                )],
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Settings(_)));
        assert!(app.has_stashed_sync_report());
        assert!(app.status.text.contains("F6"), "{}", app.status.text);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn slow_database_lock_does_not_block_the_ui_thread() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "pending edit".into();
        }
        // Another connection holds the SQLite write lock.
        let other = Database::open(root.join("aliases.db")).unwrap();
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        let started = Instant::now();
        app.save_editor();
        let spawn_time = started.elapsed();
        assert!(
            spawn_time < Duration::from_millis(500),
            "save_editor blocked the event loop for {spawn_time:?}"
        );
        assert!(app.jobs.is_busy());
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert!(app.status.text.contains("saving"), "{}", app.status.text);
        assert!(app.busy_label().is_some());

        // Key handling stays responsive and the draft is frozen while the
        // background save owns it.
        let dialog_before = match &app.screen {
            Screen::Editor(editor) => editor.draft.description.clone(),
            _ => unreachable!(),
        };
        let key_started = Instant::now();
        app.handle_key(key(KeyCode::Char('z')));
        assert!(
            key_started.elapsed() < Duration::from_millis(500),
            "event handling blocked during save"
        );
        match &app.screen {
            Screen::Editor(editor) => {
                assert_eq!(editor.draft.description, dialog_before);
                assert!(editor.saving);
            }
            _ => panic!("editor stays open while saving"),
        }
        // Paste is frozen too (including list sub-inputs); nothing is lost
        // silently when the save completes.
        let input_before = match &app.screen {
            Screen::Editor(editor) => editor.input.value().to_string(),
            _ => unreachable!(),
        };
        app.handle_paste("PASTED".into());
        match &app.screen {
            Screen::Editor(editor) => {
                assert_eq!(editor.draft.description, dialog_before);
                assert_eq!(editor.input.value(), input_before);
            }
            _ => panic!("editor stays open while saving"),
        }
        // A duplicate Ctrl+S is refused with feedback, not a second write.
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(
            app.status.text.contains("save already in progress"),
            "{}",
            app.status.text
        );
        assert!(matches!(
            app.jobs.running(),
            Some(JobKind::WriteSave { .. })
        ));

        // Release the lock shortly after; the worker retries within SQLite's
        // busy timeout and the result is applied on the UI thread.
        std::thread::sleep(Duration::from_millis(150));
        other.conn.execute_batch("COMMIT").unwrap();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        let stored = AliasService::new(&app.database)
            .get_by_name("gs")
            .unwrap()
            .unwrap();
        assert_eq!(stored.description, "pending edit");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stale_write_results_are_dropped_and_failures_keep_the_editor_recoverable() {
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        // A stale result (seq mismatch) must not mutate the newer UI state.
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::WriteDelete {
                seq: 99,
                alias: Box::new(alias.clone()),
            },
            result: JobResult::Write(Box::new(crate::data::WriteJobOutcome {
                seq: 99,
                outcome: crate::data::WriteOutcome::DeleteDone {
                    name: "gs".into(),
                    affected: vec![ShellKind::Bash],
                },
                snapshot: None,
            })),
        });
        app.poll_jobs();
        assert_eq!(app.snapshot.aliases.len(), 2, "stale result dropped");
        assert!(!app.status.text.contains("deleted"));

        // A generic write failure restores editable state and reports the
        // field error; the draft is kept.
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "draft kept".into();
            editor.saving = true;
        }
        app.saving = true;
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::WriteSave {
                seq: app.write_seq,
                record: Box::new(alias.clone()),
                is_new: false,
                base_revision: alias.revision,
                base: Box::new(alias.clone()),
            },
            result: JobResult::Write(Box::new(crate::data::WriteJobOutcome {
                seq: app.write_seq,
                outcome: crate::data::WriteOutcome::SaveError {
                    field: Some(Field::Executable),
                    message: "disk full".into(),
                },
                snapshot: None,
            })),
        });
        app.poll_jobs();
        assert!(!app.saving);
        match &app.screen {
            Screen::Editor(editor) => {
                assert!(!editor.saving);
                assert_eq!(editor.draft.description, "draft kept");
                assert_eq!(
                    editor.error.as_ref().map(|error| error.field),
                    Some(Some(Field::Executable))
                );
                assert!(editor.error.as_ref().unwrap().message.contains("disk full"));
            }
            _ => panic!("editor kept after failure"),
        }
        assert!(app.status.text.contains("not saved"), "{}", app.status.text);

        // A worker panic during a write clears the saving indicators.
        if let Screen::Editor(editor) = &mut app.screen {
            editor.saving = true;
        }
        app.saving = true;
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::WriteSave {
                seq: app.write_seq,
                record: Box::new(alias.clone()),
                is_new: false,
                base_revision: alias.revision,
                base: Box::new(alias.clone()),
            },
            result: JobResult::WorkerFailed("worker panicked".into()),
        });
        app.poll_jobs();
        assert!(!app.saving);
        match &app.screen {
            Screen::Editor(editor) => assert!(!editor.saving, "panic must clear saving"),
            _ => panic!("editor"),
        }
        assert!(
            app.status.text.contains("worker panicked"),
            "{}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn conflict_esc_keeps_the_draft_and_unknown_keys_keep_the_modal() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));

        // Unknown keys keep the conflict modal open with the key hint.
        app.handle_key(key(KeyCode::Char('z')));
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        assert!(
            app.status.text.contains("Choose r reload"),
            "{}",
            app.status.text
        );

        // Esc closes the modal, keeps the local draft and returns to editing.
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        assert!(matches!(app.screen, Screen::Editor(_)));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.draft.description, "local edit");
        assert!(editor.is_dirty());
        assert!(!editor.saving);
        assert!(!app.saving);
        assert!(
            app.status.text.contains("draft kept"),
            "{}",
            app.status.text
        );
        assert_eq!(
            AliasService::new(&other)
                .get(original.id)
                .unwrap()
                .unwrap()
                .description,
            "external edit"
        );
        // The editor accepts input again after keeping the draft.
        let before = editor.input.value().to_string();
        app.handle_key(key(KeyCode::Char('X')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_ne!(editor.input.value(), before);
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn background_writes_and_external_refresh_do_not_create_or_rotate_backups() {
        let (root, mut app) = app_with_two();
        // Establish one baseline backup with a normal application open.
        drop(Database::open(root.join("aliases.db")).unwrap());
        let backup_dir = root.join("backups/db");
        let backup_count = || {
            std::fs::read_dir(&backup_dir)
                .map(|entries| entries.count())
                .unwrap_or(0)
        };
        let before = backup_count();
        assert!(before >= 1, "baseline backup expected");

        // Toggle.
        select_name(&mut app, "gs");
        app.handle_key(key(KeyCode::Char(' ')));
        wait_for_jobs(&mut app);
        assert_eq!(backup_count(), before, "toggle must not back up");

        // Rename.
        app.handle_key(key(KeyCode::Char('r')));
        set_rename_input(&mut app, "gs2");
        app.handle_key(key(KeyCode::Enter));
        wait_for_jobs(&mut app);
        assert_eq!(backup_count(), before, "rename must not back up");

        // Save.
        select_name(&mut app, "gs2");
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "changed".into();
        }
        app.save_editor();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        assert_eq!(backup_count(), before, "save must not back up");

        // Delete.
        select_name(&mut app, "gs2");
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('y')));
        wait_for_jobs(&mut app);
        assert_eq!(backup_count(), before, "delete must not back up");

        // External refresh: the synthetic external writer must not back up
        // either, so any backup would come from the refresh worker.
        let external = Database::open_without_backup(root.join("aliases.db")).unwrap();
        AliasService::new(&external)
            .create(AliasRecord {
                name: "external".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        drop(external);
        app.last_external_check = Instant::now() - Duration::from_secs(5);
        app.poll_external_changes();
        assert!(
            matches!(app.jobs.running(), Some(JobKind::ExternalRefresh)),
            "external refresh runs on a worker"
        );
        wait_for_jobs(&mut app);
        assert!(app.external_pending);
        assert!(app
            .snapshot
            .aliases
            .iter()
            .any(|alias| alias.name == "external"));
        assert_eq!(backup_count(), before, "external refresh must not back up");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn paste_while_editor_save_is_in_flight_is_frozen() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "pending".into();
            editor.field = Field::FixedArgs;
            editor.list_input = Some(TextInput::new("orig"));
            editor.saving = true;
        }
        app.handle_paste("PASTED".into());
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.list_input.as_ref().unwrap().value(), "orig");
        assert_eq!(editor.draft.description, "pending");
        assert!(
            app.status.text.contains("save already in progress"),
            "{}",
            app.status.text
        );

        if let Screen::Editor(editor) = &mut app.screen {
            editor.list_input = None;
            editor.field = Field::Name;
            editor.input = TextInput::new("gs");
        }
        app.handle_paste("PASTED".into());
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.input.value(), "gs");

        // Model-level defense mirrors the app-level freeze.
        let mut editor = Editor::new(None);
        editor.saving = true;
        editor.field = Field::Name;
        editor.input = TextInput::new("orig");
        assert!(!editor.handle_paste("PASTED"));
        assert_eq!(editor.input.value(), "orig");
        assert_eq!(
            editor.handle_key(key(KeyCode::Char('x'))),
            EditorOutcome::None
        );
        assert_eq!(editor.input.value(), "orig");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn cancelling_a_reopened_busy_quit_clears_the_pending_quit() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);

        // Reopening the dialog and choosing keep working cancels the pending
        // quit so job completion does not exit.
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuitBusy { .. })));
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.quit_after_jobs);
        assert!(app.modal.is_none());
        assert!(app.status.text.contains("quit cancelled"));
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(!app.jobs.is_busy());
        assert!(
            !app.should_quit,
            "a cancelled pending quit must not exit when the job completes"
        );

        // The n branch cancels as well.
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('n')));
        assert!(!app.quit_after_jobs);
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn f6_is_ignored_during_save_and_success_closes_the_editor_cleanly() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local".into();
        }
        // A sync result arriving while the editor is open stashes a report.
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(app.has_stashed_sync_report());
        assert!(matches!(app.screen, Screen::Editor(_)));

        let other = Database::open(root.join("aliases.db")).unwrap();
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        app.save_editor();
        assert!(matches!(
            &app.screen,
            Screen::Editor(editor) if editor.saving
        ));
        // F6 must not suspend the saving editor behind a sync report.
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert!(app.sync_report_returns.is_empty());
        assert!(app.has_stashed_sync_report());

        other.conn.execute_batch("COMMIT").unwrap();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.sync_report_returns.is_empty());
        // F6 from Browse opens the report; Esc returns to Browse (no frozen
        // editor can be restored).
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn f6_during_conflicting_save_keeps_modal_on_the_editor_and_esc_restores_editing() {
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(app.has_stashed_sync_report());

        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        app.save_editor();
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(
            &app.screen,
            Screen::Editor(editor) if editor.saving
        ));
        assert!(app.sync_report_returns.is_empty());
        other.conn.execute_batch("COMMIT").unwrap();
        wait_for_jobs(&mut app);

        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        assert!(matches!(app.screen, Screen::Editor(_)));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert!(!editor.saving);
        assert_eq!(editor.draft.description, "local edit");
        assert_eq!(editor.conflict_revision, Some(original.revision + 1));
        assert!(app.sync_report_returns.is_empty());

        // Unknown key keeps the modal; Esc closes it and leaves the draft
        // editable (not frozen).
        app.handle_key(key(KeyCode::Char('z')));
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_eq!(editor.draft.description, "local edit");
        assert!(editor.is_dirty());
        assert!(!editor.saving);
        let before = editor.input.value().to_string();
        app.handle_key(key(KeyCode::Char('X')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor");
        };
        assert_ne!(editor.input.value(), before);
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn f6_report_quit_asks_before_discarding_hidden_drafts() {
        // Hidden dirty Settings behind a stashed report.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.set_sync_origin_current_for_test(); // started on Browse
        app.handle_key(key(KeyCode::Char('S')));
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Tab));
        }
        app.handle_key(key(KeyCode::Char('9')));
        if let Screen::Settings(state) = &app.screen {
            assert_eq!(state.field, SettingsField::RcKeep);
            assert_eq!(state.input.value(), "109");
            assert!(state.is_dirty());
        } else {
            panic!("settings");
        }
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Settings(_)));
        assert!(app.has_stashed_sync_report());
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));

        // q on the report must ask before discarding the hidden Settings draft.
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Char('n')));
        assert!(app.modal.is_none());
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        // Ctrl+C follows the same rule.
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        app.handle_key(key(KeyCode::Char('n')));
        // Esc returns to the dirty Settings screen with the draft intact.
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.input.value(), "109");
                assert!(state.is_dirty());
            }
            other => panic!("settings restored, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Hidden dirty Editor behind a stashed report.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "unsaved".into();
        }
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert!(app.has_stashed_sync_report());
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        app.handle_key(key(KeyCode::Char('n')));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Editor(editor) => assert_eq!(editor.draft.description, "unsaved"),
            other => panic!("editor restored, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // With no hidden draft, q on the report quits directly.
        let (root, mut app) = app_with_two();
        app.stashed_sync_report = Some(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
        assert!(app.modal.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn typing_and_paste_in_text_modals_reset_modal_scroll() {
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.modal = Some(Modal::BulkTag {
            operation: BulkOperation::AddTag,
            targets: vec![alias.clone()],
            input: TextInput::new("a"),
        });
        app.modal_scroll = 5;
        app.handle_key(key(KeyCode::Char('b')));
        assert_eq!(app.modal_scroll, 0);
        match &app.modal {
            Some(Modal::BulkTag { input, .. }) => assert_eq!(input.value(), "ab"),
            other => panic!("bulk tag modal: {other:?}"),
        }
        app.modal_scroll = 5;
        app.handle_paste("c".into());
        assert_eq!(app.modal_scroll, 0);
        match &app.modal {
            Some(Modal::BulkTag { input, .. }) => assert_eq!(input.value(), "abc"),
            other => panic!("bulk tag modal: {other:?}"),
        }

        app.modal = Some(Modal::Rename {
            alias: Box::new(alias),
            input: TextInput::new("r"),
            error: Some("long error ".repeat(80)),
        });
        app.modal_scroll = 4;
        app.handle_paste("s".into());
        assert_eq!(app.modal_scroll, 0);
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert_eq!(input.value(), "rs"),
            other => panic!("rename modal: {other:?}"),
        }
        app.modal_scroll = 4;
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.modal_scroll, 0);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_suspended_editor_receives_save_success_or_conflict_without_staying_frozen() {
        // Success while an editor was forced behind a report screen.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        app.save_editor();
        assert!(matches!(
            &app.screen,
            Screen::Editor(editor) if editor.saving
        ));
        let editor_screen = std::mem::replace(
            &mut app.screen,
            Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: Vec::new(),
                },
                scroll: 0,
                retry: false,
                auto: None,
            }),
        );
        app.sync_report_returns.push(editor_screen);
        other.conn.execute_batch("COMMIT").unwrap();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.sync_report_returns.is_empty());
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Conflict restores that editor and attaches the conflict modal to it.
        let (root, mut app) = app_with_two();
        let original = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "local edit".into();
        }
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = original.clone();
        external.description = "external edit".into();
        AliasService::new(&other).update(external).unwrap();
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        app.save_editor();
        let editor_screen = std::mem::replace(
            &mut app.screen,
            Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: Vec::new(),
                },
                scroll: 0,
                retry: false,
                auto: None,
            }),
        );
        app.sync_report_returns.push(editor_screen);
        other.conn.execute_batch("COMMIT").unwrap();
        wait_for_jobs(&mut app);
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert!(app.sync_report_returns.is_empty());
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor restored");
        };
        assert!(!editor.saving, "suspended editor must not return frozen");
        assert_eq!(editor.draft.description, "local edit");
        assert_eq!(editor.conflict_revision, Some(original.revision + 1));
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn non_save_worker_failure_does_not_close_an_open_sync_report() {
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.stashed_sync_report = Some(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.jobs.mark_running_for_test(JobKind::WriteDelete {
            seq: app.write_seq,
            alias: Box::new(alias.clone()),
        });
        // The user opens an editor and then views the stashed report via F6.
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Editor(_))
        ));

        // The unrelated delete worker fails; the open report and suspended
        // editor must stay untouched.
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::WriteDelete {
                seq: app.write_seq,
                alias: Box::new(alias),
            },
            result: JobResult::WorkerFailed("delete worker panicked".into()),
        });
        app.poll_jobs();
        assert!(
            matches!(app.screen, Screen::SyncReport(_)),
            "non-save failure must keep the open report: {:?}",
            screen_token(&app.screen)
        );
        assert!(
            matches!(app.sync_report_returns.last(), Some(Screen::Editor(_))),
            "the suspended editor must remain behind the report"
        );
        assert!(
            app.status.text.contains("delete worker panicked"),
            "{}",
            app.status.text
        );
        // Esc still returns to the editor.
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Editor(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // A WriteSave worker failure still restores a suspended editor and
        // clears its saving indicator.
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.saving = true;
        }
        let editor_screen = std::mem::replace(
            &mut app.screen,
            Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: Vec::new(),
                },
                scroll: 0,
                retry: false,
                auto: None,
            }),
        );
        app.sync_report_returns.push(editor_screen);
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::WriteSave {
                seq: app.write_seq,
                record: Box::new(alias.clone()),
                is_new: false,
                base_revision: alias.revision,
                base: Box::new(alias),
            },
            result: JobResult::WorkerFailed("save worker panicked".into()),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Editor(_)));
        assert!(app.sync_report_returns.is_empty());
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor restored");
        };
        assert!(!editor.saving, "save failure must clear editor.saving");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_opens_from_non_text_screens_and_esc_restores_state() {
        let (root, mut app) = app_with_two();
        let alias = app
            .snapshot
            .aliases
            .iter()
            .find(|alias| alias.name == "gs")
            .cloned()
            .unwrap();

        // Settings on a non-text field keeps draft, field and scroll.
        app.handle_key(key(KeyCode::Char('S')));
        {
            let Screen::Settings(state) = &mut app.screen else {
                panic!("settings screen");
            };
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.set_field(SettingsField::DefaultShell);
            state.scroll = 4;
        }
        let draft_before = match &app.screen {
            Screen::Settings(state) => state.draft.clone(),
            _ => unreachable!(),
        };
        app.handle_key(key(KeyCode::Char('?')));
        assert!(
            matches!(app.screen, Screen::Help(_)),
            "? must open Help from Settings"
        );
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.draft, draft_before);
                assert_eq!(state.field, SettingsField::DefaultShell);
                assert_eq!(state.scroll, 4);
            }
            other => panic!("Esc must return to Settings: {other:?}"),
        }

        // Preview
        app.screen = Screen::Preview(PreviewState {
            alias: Box::new(alias.clone()),
            shells: vec![ShellKind::Bash],
            index: 0,
            body: "body".into(),
            error: None,
            scroll: 7,
            mode: PreviewMode::Alias,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Preview(state) => {
                assert_eq!(state.scroll, 7);
                assert_eq!(state.alias.name, "gs");
            }
            other => panic!("Esc must return to Preview: {other:?}"),
        }

        // Doctor
        app.screen = Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 3,
            busy: false,
            error: None,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Doctor(state) => assert_eq!(state.scroll, 3),
            other => panic!("Esc must return to Doctor: {other:?}"),
        }

        // Sync report (retains its own return stack underneath Help)
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 3,
                results: Vec::new(),
            },
            scroll: 2,
            retry: true,
            auto: None,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::SyncReport(state) => {
                assert_eq!(state.scroll, 2);
                assert!(state.retry);
                assert_eq!(state.run.revision, 3);
            }
            other => panic!("Esc must return to SyncReport: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // Bulk result
        app.screen = Screen::BulkResult(BulkResultState {
            operation: BulkOperation::Delete,
            results: Vec::new(),
            sync: "off".into(),
            scroll: 1,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::BulkResult(state) => assert_eq!(state.scroll, 1),
            other => panic!("Esc must return to BulkResult: {other:?}"),
        }

        // Import preview (non-input phase)
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: false,
            scroll: 3,
            height: 0,
            max_scroll: 10,
            lang: Language::En,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Preview);
                assert_eq!(state.scroll, 3);
                assert_eq!(state.path, Some(PathBuf::from("in.json")));
            }
            other => panic!("Esc must return to Import: {other:?}"),
        }

        // Export overwrite confirmation
        app.screen = Screen::Export(ExportState {
            path_input: TextInput::new("out.json"),
            path: Some(PathBuf::from("out.json")),
            phase: ExportPhase::ConfirmOverwrite,
            summary: None,
            error: None,
            busy: false,
            scroll: 2,
            height: 0,
            max_scroll: 5,
            lang: Language::En,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Export(state) => {
                assert_eq!(state.phase, ExportPhase::ConfirmOverwrite);
                assert_eq!(state.scroll, 2);
                assert_eq!(state.path, Some(PathBuf::from("out.json")));
            }
            other => panic!("Esc must return to Export: {other:?}"),
        }

        // Uninstall
        let mut uninstall = UninstallState::new(&root, Language::En);
        uninstall.phase = UninstallPhase::Confirm;
        uninstall.scroll = 2;
        app.screen = Screen::Uninstall(Box::new(uninstall));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Uninstall(state) => {
                assert_eq!(state.phase, UninstallPhase::Confirm);
                assert_eq!(state.scroll, 2);
            }
            other => panic!("Esc must return to Uninstall: {other:?}"),
        }

        // Shell setup (non-text mode)
        let paths = AppPaths { root: root.clone() };
        let mut setup = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        setup.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: None,
            detected: false,
            source: detection::ShellDetectionSource::NotFound,
            version: None,
            wsl: false,
        }]);
        setup.set_confirm_mode_for_test();
        let labels_before = |setup: &SetupApp| -> Vec<String> {
            setup
                .key_groups_for_mode()
                .into_iter()
                .flat_map(|group| group.hints)
                .map(|hint| hint.label)
                .collect()
        };
        let before = labels_before(&setup);
        app.screen = Screen::ShellSetup(Box::new(setup));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::ShellSetup(state) => assert_eq!(labels_before(state), before),
            other => panic!("Esc must return to ShellSetup: {other:?}"),
        }
        assert!(app.help_returns.is_empty());

        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_keeps_an_unsaved_settings_draft_protected_on_ctrl_c() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.set_field(SettingsField::DefaultShell);
        }
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(
            matches!(app.modal, Some(Modal::ConfirmQuit)),
            "an unsaved Settings draft behind Help must prompt before quitting"
        );
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_shortcut_stays_a_character_in_text_inputs_and_modals() {
        let (root, mut app) = app_with_two();

        // Filter editing keeps `?` as a search character.
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(app.filter.active);
        assert_eq!(app.filter.input.value(), "?");
        assert!(matches!(app.screen, Screen::Browse));
        app.handle_key(key(KeyCode::Esc));

        // Editor text field.
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Editor(editor) => assert!(editor.input.value().ends_with('?')),
            other => panic!("editor must keep `?` as text: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        if matches!(app.modal, Some(Modal::ConfirmDiscard)) {
            app.handle_key(key(KeyCode::Char('y')));
        }
        assert!(matches!(app.screen, Screen::Browse));

        // Import and export path inputs.
        app.handle_key(key(KeyCode::Char('I')));
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert_eq!(state.path_input.value(), "?");
            }
            other => panic!("import input must keep `?`: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('X')));
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Export(state) => {
                assert_eq!(state.phase, ExportPhase::Input);
                assert_eq!(state.path_input.value(), "?");
            }
            other => panic!("export input must keep `?`: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));

        // Settings text field.
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.set_field(SettingsField::RcKeep);
            state.input = TextInput::default();
        }
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.field, SettingsField::RcKeep);
                assert_eq!(state.input.value(), "?");
            }
            other => panic!("settings text field must keep `?`: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        if matches!(app.modal, Some(Modal::ConfirmDiscard)) {
            app.handle_key(key(KeyCode::Char('y')));
        }
        assert!(matches!(app.screen, Screen::Browse));

        // Rename modal text field.
        app.handle_key(key(KeyCode::Char('r')));
        app.handle_key(key(KeyCode::Char('?')));
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert!(input.value().ends_with('?')),
            other => panic!("rename modal must keep `?`: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));

        // A non-text modal never turns `?` into Help and stays open.
        app.handle_key(key(KeyCode::Char('d')));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        assert!(matches!(app.screen, Screen::Browse));
        app.handle_key(key(KeyCode::Esc));

        // Shell setup path input.
        let paths = AppPaths { root: root.clone() };
        let mut setup = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        setup.inject_rows_for_test(Vec::new());
        setup.set_path_input_for_test(ShellKind::Bash);
        app.screen = Screen::ShellSetup(Box::new(setup));
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::ShellSetup(state) => {
                assert_eq!(state.path_input_values_for_test().unwrap().0, "?");
            }
            other => panic!("shell path input must keep `?`: {other:?}"),
        }

        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn read_only_esc_abandons_preview_or_doctor_and_late_results_are_ignored() {
        // Import preview succeeds late: ignored entirely.
        let (root, mut app) = app_with_two();
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportPreview {
            path: path.clone(),
            strategy,
        });
        app.handle_key(key(KeyCode::Esc));
        assert!(
            matches!(app.screen, Screen::Browse),
            "Esc abandons the read-only preview and leaves the screen"
        );
        assert!(app.abandoned_read_only);
        assert!(app.status.text.contains("abandoned"), "{}", app.status.text);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Ok(crate::data::ImportReportSummary {
                imported: vec!["late".into()],
                skipped: vec![],
                unsupported: vec![],
                warnings: vec![],
                strategy,
                path: path.clone(),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Browse));
        assert_eq!(
            app.status.text, status_before,
            "late preview result must not pop a status or switch screens"
        );
        assert!(!app.jobs.is_busy());
        assert!(!app.abandoned_read_only);
        assert!(app.modal.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Import preview failure late: also ignored.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportPreview {
            path: path.clone(),
            strategy,
        });
        app.handle_key(key(KeyCode::Esc));
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Err("late preview failure".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Browse));
        assert_eq!(app.status.text, status_before);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Doctor scan abandoned with Esc: late findings never appear.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 0,
            busy: true,
            error: None,
        });
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(app.abandoned_read_only);
        assert!(app.status.text.contains("abandoned"), "{}", app.status.text);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "sync_failed",
                message: "late finding".into(),
                action: None,
                detail: None,
            }])),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Browse));
        assert_eq!(app.status.text, status_before);
        assert!(!app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn write_jobs_ignore_esc_and_are_never_abandoned() {
        let (root, mut app) = app_with_two();
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;

        // Import confirming is a write job and cannot be cancelled with Esc.
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Confirming,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportConfirm {
            path: path.clone(),
            strategy,
            overwrite_existing: Default::default(),
            file_fingerprint: Default::default(),
        });
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Import(state) => {
                assert!(state.busy);
                assert_eq!(state.phase, ImportPhase::Confirming);
            }
            other => panic!("Esc must not abandon import confirmation: {other:?}"),
        }
        assert!(!app.abandoned_read_only);
        assert!(app.jobs.is_busy());

        // Export while busy stays put.
        app.screen = Screen::Export(ExportState {
            path_input: TextInput::new("out.json"),
            path: Some(PathBuf::from("out.json")),
            phase: ExportPhase::Input,
            summary: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::Export {
            path: PathBuf::from("out.json"),
            overwrite: false,
        });
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Export(state) => assert!(state.busy),
            other => panic!("Esc must not abandon export: {other:?}"),
        }
        assert!(!app.abandoned_read_only);
        assert!(app.jobs.is_busy());

        // Uninstall running stays running.
        let mut uninstall = UninstallState::new(&root, Language::En);
        uninstall.begin_running();
        app.screen = Screen::Uninstall(Box::new(uninstall));
        app.jobs.mark_running_for_test(JobKind::Uninstall {
            mode: aliasmgr_core::uninstall::UninstallMode::Retain,
        });
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Uninstall(state) => assert!(state.is_running()),
            other => panic!("Esc must not abandon running uninstall: {other:?}"),
        }
        assert!(!app.abandoned_read_only);
        assert!(app.jobs.is_busy());

        // A background alias write on Browse is equally non-cancellable.
        app.screen = Screen::Browse;
        let alias = app.snapshot.aliases[0].clone();
        let seq = app.write_seq;
        app.jobs.mark_running_for_test(JobKind::WriteToggle {
            seq,
            alias: Box::new(alias),
            enabled: true,
        });
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!app.abandoned_read_only);
        assert!(app.jobs.is_busy());

        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_over_a_running_read_only_job_keeps_help_and_applies_the_result_behind_it() {
        // Doctor result arrives while Help is open over the busy Doctor screen.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 0,
            busy: true,
            error: None,
        });
        app.jobs.mark_running_for_test(JobKind::Doctor);
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "sync_failed",
                message: "finding behind help".into(),
                action: None,
                detail: None,
            }])),
        });
        app.poll_jobs();
        assert!(
            matches!(app.screen, Screen::Help(_)),
            "a late job result must not yank the user out of Help"
        );
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Doctor(state) => {
                assert_eq!(state.findings.len(), 1);
                assert!(!state.busy);
            }
            other => panic!("Esc must return to the Doctor screen with results: {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Import preview result arrives while Help is open over Import preview.
        let (root, mut app) = app_with_two();
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportPreview {
            path: path.clone(),
            strategy,
        });
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Ok(crate::data::ImportReportSummary {
                imported: vec!["behind-help".into()],
                skipped: vec![],
                unsupported: vec![],
                warnings: vec![],
                strategy,
                path,
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Preview);
                assert!(!state.busy);
                assert_eq!(
                    state.report.as_ref().map(|report| report.imported.clone()),
                    Some(vec!["behind-help".to_string()])
                );
            }
            other => panic!("Esc must return to Import with the preview: {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn late_read_only_result_for_a_suspended_screen_never_switches_or_overwrites() {
        let (root, mut app) = app_with_two();
        app.screen = Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 0,
            busy: true,
            error: None,
        });
        let doctor_screen = std::mem::replace(
            &mut app.screen,
            Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: Vec::new(),
                },
                scroll: 0,
                retry: false,
                auto: None,
            }),
        );
        app.sync_report_returns.push(doctor_screen);
        app.jobs.mark_running_for_test(JobKind::Doctor);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "sync_failed",
                message: "late finding".into(),
                action: None,
                detail: None,
            }])),
        });
        app.poll_jobs();
        assert!(
            matches!(app.screen, Screen::SyncReport(_)),
            "a late read-only result must not switch the active screen"
        );
        assert_eq!(
            app.status.text, status_before,
            "a late read-only result must not pop a status over another screen"
        );
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Doctor(state)) if !state.busy
        ));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nested_help_chain_restores_dirty_settings_and_protects_quit() {
        let stash_report = || SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        };

        // Dirty Settings -> Help1 -> F6 SyncReport -> Help2 -> Esc x3 -> Settings.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        let draft = {
            let Screen::Settings(state) = &mut app.screen else {
                panic!("settings");
            };
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.set_field(SettingsField::DefaultShell);
            state.draft.clone()
        };
        app.stashed_sync_report = Some(stash_report());
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        assert_eq!(app.help_returns.len(), 1);
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Help(_))
        ));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        assert_eq!(app.help_returns.len(), 2);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.draft, draft);
                assert_eq!(state.field, SettingsField::DefaultShell);
            }
            other => panic!("Esc x3 must restore dirty Settings, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Same chain: Ctrl+C on Help2 sees the dirty Settings behind both
        // Help layers and the stashed report.
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.set_field(SettingsField::DefaultShell);
        }
        app.stashed_sync_report = Some(stash_report());
        app.handle_key(key(KeyCode::Char('?')));
        app.handle_key(key(KeyCode::F(6)));
        app.handle_key(key(KeyCode::Char('?')));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(
            matches!(app.modal, Some(Modal::ConfirmQuit)),
            "nested Help chain must still protect the unsaved Settings draft"
        );
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn language_switch_updates_help_and_report_layers_across_the_chain() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        if let Screen::Settings(state) = &mut app.screen {
            state.set_field(SettingsField::DefaultShell);
        }
        app.stashed_sync_report = Some(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.handle_key(key(KeyCode::Char('?')));
        app.handle_key(key(KeyCode::F(6)));
        app.handle_key(key(KeyCode::Char('?')));
        app.apply_language(Language::Zh);
        assert_eq!(app.lang, Language::Zh);
        match &app.screen {
            Screen::Help(state) => {
                assert_eq!(state.title, tr!(Language::Zh, Key::HelpTitle));
                assert!(state.lines.iter().any(|line| line.contains("浏览")));
            }
            other => panic!("current Help2 expected, got {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Help(state) => {
                assert_eq!(state.title, tr!(Language::Zh, Key::HelpTitle));
                assert!(state.lines.iter().any(|line| line.contains("浏览")));
            }
            other => panic!("suspended Help1 must follow the language switch: {other:?}"),
        }
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.lang, Language::Zh);
                assert_eq!(state.field, SettingsField::DefaultShell);
            }
            other => panic!("suspended Settings must follow the language switch: {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn suspended_doctor(app: &mut App) {
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns.push(Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 1,
            scroll: 3,
            busy: true,
            error: Some("stale".into()),
        }));
    }

    fn suspended_import(app: &mut App, phase: ImportPhase) {
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns.push(Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        }));
    }

    #[test]
    fn suspended_doctor_and_import_results_update_hidden_screens_without_switching() {
        let finding = || DoctorFinding {
            shell: Some(ShellKind::Bash),
            severity: "warning",
            code: "sync_failed",
            message: "late finding".into(),
            action: None,
            detail: None,
        };

        // Suspended Doctor: Ok writes findings, Err writes the error; neither
        // switches the active report or overwrites its status.
        let (root, mut app) = app_with_two();
        suspended_doctor(&mut app);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(vec![finding()])),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.status.text, status_before);
        match app.sync_report_returns.last() {
            Some(Screen::Doctor(state)) => {
                assert_eq!(state.findings.len(), 1);
                assert_eq!(state.selected, 0);
                assert_eq!(state.scroll, 0);
                assert!(!state.busy);
                assert!(state.error.is_none());
            }
            other => panic!("suspended Doctor expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        suspended_doctor(&mut app);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Err("scan exploded".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.status.text, status_before);
        match app.sync_report_returns.last() {
            Some(Screen::Doctor(state)) => {
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("scan exploded"));
                assert!(state.findings.is_empty());
            }
            other => panic!("suspended Doctor expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Suspended Import preview: Ok/Err both update its phase/state only.
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;
        let (root, mut app) = app_with_two();
        suspended_import(&mut app, ImportPhase::Preview);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Ok(crate::data::ImportReportSummary {
                imported: vec!["late".into()],
                skipped: vec![],
                unsupported: vec![],
                warnings: vec![],
                strategy,
                path: path.clone(),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.status.text, status_before);
        match app.sync_report_returns.last() {
            Some(Screen::Import(state)) => {
                assert_eq!(state.phase, ImportPhase::Preview);
                assert!(!state.busy);
                assert_eq!(
                    state.report.as_ref().map(|report| report.imported.clone()),
                    Some(vec!["late".to_string()])
                );
            }
            other => panic!("suspended Import expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        suspended_import(&mut app, ImportPhase::Preview);
        let status_before = app.status.text.clone();
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Err("preview exploded".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.status.text, status_before);
        match app.sync_report_returns.last() {
            Some(Screen::Import(state)) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("preview exploded"));
                assert!(state.report.is_none());
            }
            other => panic!("suspended Import expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn worker_failure_clears_busy_on_current_and_suspended_screens() {
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;

        // Active Doctor.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 0,
            busy: true,
            error: None,
        });
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::WorkerFailed("doctor panicked".into()),
        });
        app.poll_jobs();
        match &app.screen {
            Screen::Doctor(state) => {
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("doctor panicked"));
            }
            other => panic!("Doctor expected, got {other:?}"),
        }
        assert!(app.status.text.contains("doctor panicked"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Suspended Doctor behind a sync report.
        let (root, mut app) = app_with_two();
        suspended_doctor(&mut app);
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::WorkerFailed("hidden doctor panicked".into()),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        match app.sync_report_returns.last() {
            Some(Screen::Doctor(state)) => {
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("hidden doctor panicked"));
            }
            other => panic!("suspended Doctor expected, got {other:?}"),
        }
        assert!(app.status.text.contains("hidden doctor panicked"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Active Import preview worker failure.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::WorkerFailed("preview worker panicked".into()),
        });
        app.poll_jobs();
        match &app.screen {
            Screen::Import(state) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("preview worker panicked"));
                assert!(state.report.is_none());
            }
            other => panic!("Import expected, got {other:?}"),
        }
        assert!(app.status.text.contains("preview worker panicked"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Suspended Import confirm worker failure.
        let (root, mut app) = app_with_two();
        suspended_import(&mut app, ImportPhase::Confirming);
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportConfirm {
                path: path.clone(),
                strategy,
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            },
            result: JobResult::WorkerFailed("import worker panicked".into()),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        match app.sync_report_returns.last() {
            Some(Screen::Import(state)) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("import worker panicked"));
            }
            other => panic!("suspended Import expected, got {other:?}"),
        }
        assert!(app.status.text.contains("import worker panicked"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bare_q_during_busy_jobs_reaches_the_quit_ladder_outside_text_inputs() {
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;

        // Import confirming (write job): q asks instead of being swallowed.
        let (root, mut app) = app_with_two();
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Confirming,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportConfirm {
            path: path.clone(),
            strategy,
            overwrite_existing: Default::default(),
            file_fingerprint: Default::default(),
        });
        app.handle_key(key(KeyCode::Char('q')));
        assert!(
            matches!(
                app.modal,
                Some(Modal::ConfirmQuitBusy {
                    read_only: false,
                    ..
                })
            ),
            "Import confirming q must open the write-job quit dialog: {:?}",
            app.modal
        );
        assert!(matches!(app.screen, Screen::Import(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());

        // Export busy (write job).
        app.screen = Screen::Export(ExportState {
            path_input: TextInput::new("out.json"),
            path: Some(PathBuf::from("out.json")),
            phase: ExportPhase::Input,
            summary: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::Export {
            path: PathBuf::from("out.json"),
            overwrite: false,
        });
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: false,
                ..
            })
        ));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());

        // Import preview (read-only job): q offers discarding the result.
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportPreview {
            path: path.clone(),
            strategy,
        });
        app.handle_key(key(KeyCode::Char('q')));
        assert!(matches!(
            app.modal,
            Some(Modal::ConfirmQuitBusy {
                read_only: true,
                ..
            })
        ));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // While a job runs, text inputs still receive q as a character.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.filter.active);
        assert_eq!(app.filter.input.value(), "q");
        assert!(app.modal.is_none());
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.filter.active);
        app.handle_key(key(KeyCode::Char('e')));
        app.handle_key(key(KeyCode::Char('q')));
        match &app.screen {
            Screen::Editor(editor) => assert!(editor.input.value().ends_with('q')),
            other => panic!("editor text field must keep q: {other:?}"),
        }
        assert!(app.modal.is_none());
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.screen = Screen::Export(ExportState {
            path_input: TextInput::new("out.json"),
            path: None,
            phase: ExportPhase::Input,
            summary: None,
            error: None,
            busy: false,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.handle_key(key(KeyCode::Char('q')));
        match &app.screen {
            Screen::Export(state) => assert!(state.path_input.value().ends_with('q')),
            other => panic!("export path input must keep q: {other:?}"),
        }
        assert!(app.modal.is_none());
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nested_sync_report_stack_preserves_dirty_settings_and_protects_quit() {
        let stash_report = || SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        };

        // Repro 1: stashed S1, Sync running from Browse -> Settings (dirty) ->
        // F6(S1) -> ? Help -> Sync finishes (stashes S2) -> F6(S2) on Help.
        let (root, mut app) = app_with_two();
        app.stashed_sync_report = Some(stash_report());
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.set_sync_origin_current_for_test(); // sync_origin = Browse
        app.handle_key(key(KeyCode::Char('S')));
        let draft = {
            let Screen::Settings(state) = &mut app.screen else {
                panic!("settings");
            };
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.set_field(SettingsField::DefaultShell);
            state.draft.clone()
        };
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.sync_report_returns.len(), 1);
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Settings(_))
        ));
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Help(_)));
        assert_eq!(app.help_returns.len(), 1);
        assert!(matches!(
            app.help_returns.last(),
            Some(Screen::SyncReport(_))
        ));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Help(_)));
        assert!(
            app.stashed_sync_report.is_some(),
            "sync finishing away from its origin must stash S2"
        );
        assert!(app.sync_origin.is_none());
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Settings(_))
        ));
        // F6 on Help must push Help onto the sync-report stack, keeping the
        // Settings screen underneath.
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.sync_report_returns.len(), 2);
        assert!(matches!(
            app.sync_report_returns.last(),
            Some(Screen::Help(_))
        ));
        assert!(
            app.sync_report_returns
                .iter()
                .any(|screen| matches!(screen, Screen::Settings(_))),
            "Settings must remain in the sync-report stack"
        );
        // Ctrl+C on the SyncReport still sees the hidden dirty Settings.
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(
            matches!(app.modal, Some(Modal::ConfirmQuit)),
            "nested F6 chain must protect the hidden dirty Settings draft"
        );
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.modal.is_none());
        // Esc x3: SyncReport(S2) -> Help -> SyncReport(S1) -> Settings.
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => {
                assert_eq!(state.draft, draft);
                assert_eq!(state.field, SettingsField::DefaultShell);
            }
            other => panic!("Esc x3 must restore Settings, got {other:?}"),
        }
        assert!(app.sync_report_returns.is_empty());
        assert!(app.help_returns.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Repro 2: Settings -> Help -> F6 -> Help -> F6 never leaves an orphan
        // help_returns entry; Ctrl+C always prompts; unwind returns Settings.
        let (root, mut app) = app_with_two();
        app.stashed_sync_report = Some(stash_report());
        app.handle_key(key(KeyCode::Char('S')));
        let draft = {
            let Screen::Settings(state) = &mut app.screen else {
                panic!("settings");
            };
            state.draft.allow_relative_paths = !state.draft.allow_relative_paths;
            state.draft.clone()
        };
        app.handle_key(key(KeyCode::Char('?')));
        app.handle_key(key(KeyCode::F(6)));
        app.handle_key(key(KeyCode::Char('?')));
        assert_eq!(app.help_returns.len(), 2);
        assert_eq!(app.sync_report_returns.len(), 1);
        // Stash another report while the second Help is open, then F6 again.
        app.stashed_sync_report = Some(stash_report());
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        assert_eq!(app.sync_report_returns.len(), 2);
        assert_eq!(app.help_returns.len(), 2);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Help(_)));
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Settings(state) => assert_eq!(state.draft, draft),
            other => panic!("nested F6 chain must unwind to Settings, got {other:?}"),
        }
        assert!(app.help_returns.is_empty());
        assert!(app.sync_report_returns.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn busy_bare_q_does_not_steal_shell_setup_skip_or_back() {
        for kind in [JobKind::Sync, JobKind::ExternalRefresh] {
            let (root, mut app) = app_with_two();
            app.handle_key(key(KeyCode::Char('S')));
            let Screen::Settings(state) = &mut app.screen else {
                panic!("settings");
            };
            state.set_field(crate::settings::SettingsField::ShellIntegration);
            app.handle_key(key(KeyCode::Enter));
            assert!(matches!(app.screen, Screen::ShellSetup(_)));
            app.jobs.mark_running_for_test(kind);
            // q is the Shell setup Skip/Back key; it must return to Settings
            // instead of being intercepted by the busy quit ladder.
            app.handle_key(key(KeyCode::Char('q')));
            assert!(
                matches!(app.screen, Screen::Settings(_)),
                "q in ShellSetup must return to the suspended Settings screen"
            );
            assert!(
                app.modal.is_none(),
                "q in ShellSetup must not open ConfirmQuitBusy"
            );
            assert!(!app.should_quit);
            drop(app);
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn suspended_write_job_results_update_hidden_screens_and_clear_busy() {
        let path = PathBuf::from("out.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;

        // Suspended ImportConfirm Ok/Err.
        let (root, mut app) = app_with_two();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns.push(Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy,
            phase: ImportPhase::Confirming,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        }));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportConfirm {
                path: PathBuf::from("in.json"),
                strategy,
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            },
            result: JobResult::ImportConfirm(Ok(crate::data::ImportReportSummary {
                imported: vec!["imported".into()],
                skipped: vec![],
                unsupported: vec![],
                warnings: vec![],
                strategy,
                path: PathBuf::from("in.json"),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        match app.sync_report_returns.last() {
            Some(Screen::Import(state)) => {
                assert_eq!(state.phase, ImportPhase::Result);
                assert!(!state.busy);
                assert_eq!(
                    state.report.as_ref().map(|report| report.imported.clone()),
                    Some(vec!["imported".to_string()])
                );
            }
            other => panic!("suspended Import expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns.push(Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy,
            phase: ImportPhase::Confirming,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        }));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportConfirm {
                path: PathBuf::from("in.json"),
                strategy,
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            },
            result: JobResult::ImportConfirm(Err("import exploded".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        match app.sync_report_returns.last() {
            Some(Screen::Import(state)) => {
                assert_eq!(state.phase, ImportPhase::Input);
                assert!(!state.busy);
                assert_eq!(state.error.as_deref(), Some("import exploded"));
            }
            other => panic!("suspended Import expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Suspended Export Ok/Err.
        for result in [
            JobResult::Export(Ok(crate::data::ExportSummary {
                count: 2,
                path: path.clone(),
                format: "JSON",
            })),
            JobResult::Export(Err("export exploded".into())),
        ] {
            let (root, mut app) = app_with_two();
            app.screen = Screen::SyncReport(SyncReportState {
                run: SyncRun {
                    revision: 1,
                    results: Vec::new(),
                },
                scroll: 0,
                retry: false,
                auto: None,
            });
            app.sync_report_returns.push(Screen::Export(ExportState {
                path_input: TextInput::new("out.json"),
                path: Some(path.clone()),
                phase: ExportPhase::Input,
                summary: None,
                error: None,
                busy: true,
                scroll: 0,
                height: 0,
                max_scroll: 0,
                lang: Language::En,
            }));
            app.jobs.inject(data::JobOutcome {
                kind: JobKind::Export {
                    path: path.clone(),
                    overwrite: false,
                },
                result,
            });
            app.poll_jobs();
            assert!(matches!(app.screen, Screen::SyncReport(_)));
            match app.sync_report_returns.last() {
                Some(Screen::Export(state)) => {
                    assert!(!state.busy);
                    if state.error.is_some() {
                        assert_eq!(state.error.as_deref(), Some("export exploded"));
                    } else {
                        assert_eq!(state.phase, ExportPhase::Result);
                        assert_eq!(state.summary.as_ref().map(|s| s.count), Some(2));
                    }
                }
                other => panic!("suspended Export expected, got {other:?}"),
            }
            drop(app);
            let _ = std::fs::remove_dir_all(root);
        }

        // Suspended Uninstall Err clears busy and records the failure.
        let (root, mut app) = app_with_two();
        let mut uninstall = UninstallState::new(&root, Language::En);
        uninstall.begin_running();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns
            .push(Screen::Uninstall(Box::new(uninstall)));
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Uninstall {
                mode: aliasmgr_core::uninstall::UninstallMode::Retain,
            },
            result: JobResult::Uninstall(Err("uninstall exploded".into())),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        match app.sync_report_returns.last() {
            Some(Screen::Uninstall(state)) => {
                assert!(!state.is_running());
                assert!(state
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("uninstall exploded")));
            }
            other => panic!("suspended Uninstall expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bulk_auto_sync_origin_is_bulk_result_and_leaving_stashes_the_report() {
        let root = temp_root("bulk-origin");
        set_runtime(&root, |config| config.runtime.auto_sync = true);
        let mut app = App::new(root.clone()).unwrap();
        let target = aliasmgr_core::model::TargetType::NativeExecutable;
        seed_full(&app, "alpha", vec![ShellKind::Bash], &[], false, target, 0);
        app.reload();
        app.handle_key(key(KeyCode::Char('v')));
        app.handle_key(key(KeyCode::Char(' ')));
        app.handle_key(key(KeyCode::Char('e')));
        assert!(matches!(app.screen, Screen::BulkResult(_)));
        assert!(
            matches!(app.sync_origin, Some(ScreenToken::BulkResult)),
            "bulk auto-sync must belong to the BulkResult screen, got {:?}",
            app.sync_origin
        );
        assert!(app.jobs.is_busy());
        wait_for_jobs(&mut app);
        let Screen::BulkResult(state) = &app.screen else {
            panic!("bulk result kept");
        };
        assert!(state.sync.contains("synced 1 shell(s)"), "{}", state.sync);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));

        // Deterministic completion of a bulk-origin auto-sync after leaving
        // the result screen: Browse stays put, report is stashed for F6.
        app.screen = Screen::BulkResult(BulkResultState {
            operation: BulkOperation::Enable,
            results: vec![BulkItemResult {
                id: Uuid::new_v4(),
                name: "alpha".into(),
                outcome: BulkOutcome::Updated,
                shells: vec![ShellKind::Bash],
            }],
            sync: "auto-syncing 1 shell(s) in the background; the database is already committed"
                .into(),
            scroll: 0,
        });
        app.sync_origin = Some(ScreenToken::BulkResult);
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::AutoSync {
                shells: vec![ShellKind::Bash],
                reason: "bulk_enable".into(),
            },
            result: JobResult::Sync(Ok(SyncRun {
                revision: 2,
                results: vec![sync_outcome(&root, ShellKind::Bash, ShellStatus::Ok, true)],
            })),
        });
        app.poll_jobs();
        assert!(
            matches!(app.screen, Screen::Browse),
            "late bulk auto-sync must not replace Browse"
        );
        assert!(app.stashed_sync_report.is_some());
        assert!(
            app.status.text.contains("F6"),
            "late bulk auto-sync must point at F6: {}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pending_quit_is_cancelled_by_new_work_and_never_discards_it() {
        // New editor/input after confirming a wait cancels the pending quit.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('n')));
        assert!(!app.quit_after_jobs, "new editor must cancel pending quit");
        app.handle_key(key(KeyCode::Char('x')));
        let Screen::Editor(editor) = &app.screen else {
            panic!("new editor expected");
        };
        assert_eq!(editor.draft.name, "x");
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(
            !app.should_quit,
            "a new draft must not be discarded when the job completes"
        );
        assert!(matches!(app.screen, Screen::Editor(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Opening a modal while waiting also cancels pending quit.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('d')));
        assert!(!app.quit_after_jobs);
        assert!(matches!(app.modal, Some(Modal::ConfirmDelete { .. })));
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(!app.should_quit);
        assert!(
            matches!(app.modal, Some(Modal::ConfirmDelete { .. })),
            "the open modal must stay visible"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Programmatic new state at completion time re-runs the quit ladder
        // instead of exiting without confirmation.
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "unsaved".into();
            editor.input = TextInput::new("unsaved");
        }
        // Put the pending flag back as if a stale quit request raced the edit.
        app.quit_after_jobs = true;
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(!app.should_quit);
        assert!(
            matches!(app.modal, Some(Modal::ConfirmQuit)),
            "finishing the job with a dirty draft must ask again"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pending_quit_cancels_on_paste() {
        let (root, mut app) = app_with_two();
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('q')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.quit_after_jobs);
        app.handle_key(key(KeyCode::Char('/')));
        app.handle_paste("abc".into());
        assert!(!app.quit_after_jobs);
        assert_eq!(app.filter.input.value(), "abc");
        app.jobs.inject(crate::data::JobOutcome {
            kind: JobKind::Sync,
            result: JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(!app.should_quit);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn uncommitted_editor_list_input_is_dirty_protects_quit_and_f6() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(Field::FixedArgs);
            editor.cursor = 0;
            editor.list_input = Some(TextInput::new("status-edited"));
        }
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor expected");
        };
        assert!(editor.has_uncommitted_changes());
        assert!(editor.is_dirty());

        // Ctrl+C asks instead of discarding the uncommitted list input.
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(app.modal, Some(Modal::ConfirmQuit)));
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));

        // F6 suspends the editor; the hidden uncommitted input still protects
        // quit, and returning restores it intact.
        app.stashed_sync_report = Some(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.handle_key(key(KeyCode::F(6)));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(
            matches!(app.modal, Some(Modal::ConfirmQuit)),
            "hidden editor with uncommitted list input must be protected"
        );
        assert!(!app.should_quit);
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Esc));
        let Screen::Editor(editor) = &app.screen else {
            panic!("editor restored");
        };
        assert!(editor.has_uncommitted_changes());
        assert_eq!(
            editor.list_input.as_ref().map(|input| input.value()),
            Some("status-edited")
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_setup_panel_and_apply_are_blocked_while_a_job_runs() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        let Screen::Settings(state) = &mut app.screen else {
            panic!("settings expected");
        };
        state.set_field(crate::settings::SettingsField::ShellIntegration);
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Enter));
        assert!(
            matches!(app.screen, Screen::Settings(_)),
            "Shell panel must not open while a background job runs"
        );
        assert!(
            app.status.text.contains("background job"),
            "{}",
            app.status.text
        );
        assert!(app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn render_app_string(app: &mut App, width: u16, height: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| crate::ui::render(frame, app))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut output = String::new();
        for y in 0..height {
            let mut continuation = 0usize;
            for x in 0..width {
                if continuation > 0 {
                    continuation -= 1;
                    continue;
                }
                let symbol = buffer[(x, y)].symbol();
                output.push_str(symbol);
                if symbol.chars().count() == 1 && crate::text::display_width(symbol) == 2 {
                    continuation = 1;
                }
            }
            output.push('\n');
        }
        output
    }

    #[test]
    fn early_job_outcome_returns_mark_dirty_and_clear_busy() {
        let (root, mut app) = app_with_two();
        let path = PathBuf::from("in.json");
        let strategy = aliasmgr_core::transfer::ConflictStrategy::Ask;
        app.screen = Screen::Import(ImportState {
            path_input: TextInput::new("in.json"),
            path: Some(path.clone()),
            strategy,
            phase: ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: Language::En,
        });
        app.jobs.mark_running_for_test(JobKind::ImportPreview {
            path: path.clone(),
            strategy,
        });
        let busy = render_app_string(&mut app, 80, 24);
        assert!(busy.contains("busy:"), "busy header expected: {busy}");
        app.handle_key(key(KeyCode::Esc));
        assert!(matches!(app.screen, Screen::Browse));
        app.dirty = false;
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::ImportPreview {
                path: path.clone(),
                strategy,
            },
            result: JobResult::ImportPreview(Ok(crate::data::ImportReportSummary {
                imported: vec!["late".into()],
                skipped: vec![],
                unsupported: vec![],
                warnings: vec![],
                strategy,
                path,
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            })),
        });
        app.poll_jobs();
        assert!(
            app.dirty,
            "an ignored/abandoned outcome must still request a repaint"
        );
        let after = render_app_string(&mut app, 80, 24);
        assert!(!after.contains("busy:"), "busy indicator stuck: {after}");
        assert!(!after.contains("[error]"), "late result leaked: {after}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        app.sync_report_returns.push(Screen::Doctor(DoctorState {
            findings: Vec::new(),
            selected: 0,
            scroll: 0,
            busy: true,
            error: None,
        }));
        app.jobs.mark_running_for_test(JobKind::Doctor);
        let _ = render_app_string(&mut app, 80, 24);
        app.dirty = false;
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "sync_failed",
                message: "hidden finding".into(),
                action: None,
                detail: None,
            }])),
        });
        app.poll_jobs();
        assert!(
            app.dirty,
            "a non-origin Doctor result must request a repaint"
        );
        let after = render_app_string(&mut app, 80, 24);
        assert!(!after.contains("busy:"), "busy indicator stuck: {after}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_shell_setup_message_view_uses_setup_status_not_stale_app_status() {
        let (root, mut app) = app_with_two();
        app.set_status(StatusKind::Error, "old app failure");
        app.status_history.push(Status {
            kind: StatusKind::Error,
            text: "old history failure".into(),
        });
        let paths = AppPaths { root: root.clone() };
        let mut setup = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        setup.inject_rows_for_test(Vec::new());
        let setup_status = setup.status_text().to_string();
        assert!(!setup_status.is_empty());
        app.screen = Screen::ShellSetup(Box::new(setup));
        app.handle_key(key(KeyCode::Char('m')));
        match &app.modal {
            Some(Modal::Message { lines, .. }) => {
                assert_eq!(lines.len(), 1, "{lines:?}");
                assert!(lines[0].starts_with("[info] "), "{lines:?}");
                assert!(lines[0].contains(&setup_status), "{lines:?}");
                assert!(!lines[0].contains("old app failure"), "{lines:?}");
                assert!(
                    !lines
                        .iter()
                        .any(|line| line.contains("old history failure")),
                    "hidden App status history must not leak: {lines:?}"
                );
            }
            other => panic!("setup message modal expected, got {other:?}"),
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_non_text_fields_route_help_but_text_and_list_inputs_keep_question_mark() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('e')));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(Field::FixedArgs);
        }
        app.handle_key(key(KeyCode::Char('?')));
        assert!(
            matches!(app.screen, Screen::Help(_)),
            "non-text editor field must open Help"
        );
        app.handle_key(key(KeyCode::Esc));
        match &app.screen {
            Screen::Editor(editor) => assert_eq!(editor.field, Field::FixedArgs),
            other => panic!("Esc must restore the editor: {other:?}"),
        }

        // A list sub-editor owns `?` as text.
        if let Screen::Editor(editor) = &mut app.screen {
            editor.list_input = Some(TextInput::new("value"));
        }
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Editor(editor) => {
                assert_eq!(
                    editor.list_input.as_ref().map(|input| input.value()),
                    Some("value?")
                );
            }
            other => panic!("list input must keep `?`: {other:?}"),
        }

        // A text field also keeps `?` as a character.
        if let Screen::Editor(editor) = &mut app.screen {
            editor.list_input = None;
            editor.set_field(Field::Name);
        }
        app.handle_key(key(KeyCode::Char('?')));
        match &app.screen {
            Screen::Editor(editor) => assert!(editor.input.value().ends_with('?')),
            other => panic!("text field must keep `?`: {other:?}"),
        }

        // A saving non-text editor keeps its keys (no Help while saving).
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(Field::FixedArgs);
            editor.saving = true;
        }
        app.handle_key(key(KeyCode::Char('?')));
        assert!(matches!(app.screen, Screen::Editor(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn app_propagates_busy_jobs_to_shell_setup_confirmation() {
        let (root, mut app) = app_with_two();
        app.handle_key(key(KeyCode::Char('S')));
        let Screen::Settings(state) = &mut app.screen else {
            panic!("settings expected");
        };
        state.set_field(crate::settings::SettingsField::ShellIntegration);
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.set_confirm_mode_for_test();
        }
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Char('y')));
        match &app.screen {
            Screen::ShellSetup(state) => {
                assert!(
                    state.status_text().contains("background job"),
                    "{}",
                    state.status_text()
                );
                let labels: Vec<String> = state
                    .key_groups_for_mode()
                    .into_iter()
                    .flat_map(|group| group.hints)
                    .map(|hint| hint.label)
                    .collect();
                assert!(
                    labels.iter().any(|label| label == "apply"),
                    "blocked confirm must remain in Confirm mode: {labels:?}"
                );
            }
            other => panic!("shell setup expected, got {other:?}"),
        }
        assert!(app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn busy_shell_notice_and_preflight_modals_are_preserved_with_refusal_status() {
        let (root, mut app) = app_with_two();
        let notices = vec![
            ShellNotice {
                kind: ShellNoticeKind::NewlyDetected,
                shell: ShellKind::Zsh,
            },
            ShellNotice {
                kind: ShellNoticeKind::InvalidEnabled,
                shell: ShellKind::Bash,
            },
        ];
        app.modal = Some(Modal::ShellNotice {
            notices: notices.clone(),
            cursor: 1,
        });
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Enter));
        match &app.modal {
            Some(Modal::ShellNotice {
                notices: kept,
                cursor,
            }) => {
                assert_eq!(kept.len(), 2, "current notice must not be dropped");
                assert_eq!(kept[0].shell, ShellKind::Zsh);
                assert_eq!(*cursor, 1);
            }
            other => panic!("ShellNotice must stay open on busy refusal: {other:?}"),
        }
        assert!(app.pending_shell_notices.is_empty());
        assert!(
            app.status.text.contains("background job"),
            "{}",
            app.status.text
        );
        assert_eq!(app.status.kind, StatusKind::Warning);
        assert!(app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = app_with_two();
        let problems = vec![aliasmgr_core::shell_setup::ShellReadinessProblem {
            kind: ShellKind::Bash,
            code: "shell_disabled",
            message: "Bash integration is not enabled".into(),
            loader_target: None,
        }];
        app.modal = Some(Modal::ShellPreflight {
            problems,
            shells: vec![ShellKind::Bash],
        });
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.handle_key(key(KeyCode::Enter));
        assert!(
            matches!(app.modal, Some(Modal::ShellPreflight { .. })),
            "preflight modal must stay open on busy refusal: {:?}",
            app.modal
        );
        assert!(
            app.status.text.contains("background job"),
            "{}",
            app.status.text
        );
        assert_eq!(app.status.kind, StatusKind::Warning);
        assert!(
            !app.status.text.contains("Ctrl+S"),
            "refusal must not be overwritten with the success prompt: {}",
            app.status.text
        );
        assert!(app.jobs.is_busy());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn deferred_shell_notice_appears_after_the_running_job_finishes() {
        let (root, mut app) = app_with_two();
        app.pending_shell_notices.push(ShellNotice {
            kind: ShellNoticeKind::NewlyDetected,
            shell: ShellKind::Zsh,
        });
        app.jobs.mark_running_for_test(JobKind::Sync);
        app.poll_jobs();
        assert!(
            app.modal.is_none(),
            "notices must wait while a background job is running"
        );
        assert_eq!(app.pending_shell_notices.len(), 1);
        app.jobs.inject(data::JobOutcome {
            kind: JobKind::Doctor,
            result: JobResult::Doctor(Ok(Vec::new())),
        });
        app.poll_jobs();
        assert!(
            matches!(app.modal, Some(Modal::ShellNotice { ref notices, .. }) if notices.len() == 1),
            "deferred notice should show once the job finishes: {:?}",
            app.modal
        );
        assert!(app.pending_shell_notices.is_empty());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
}
