//! Interactive Shell integration screen for `aliasmgr doctor`.
//!
//! This is a CLI diagnostic screen that happens to live in the TUI crate so a
//! `--no-default-features` CLI does not link crossterm. It uses the shared
//! `shell_setup` API for detection, planning and apply; no loader or sync
//! logic is duplicated here.

use crate::{
    i18n::{Key, Language},
    input::{is_actionable, is_ctrl, TextInput},
    keybar::{self, Group, Hint},
    terminal::{self, TerminalSession},
    theme::Theme,
    tr,
};
use aliasmgr_core::{
    config::AppPaths,
    detection::{self, ShellInstallation},
    error::AliasError,
    model::{ShellKind, SUPPORTED_SHELLS},
    shell_setup::{
        self, LoaderAction, LoaderActionBlocker, LoaderActionPlan, LoaderBlockChange,
        LoaderBlockState, LoaderPreview, SetupAction, ShellSetupOptions, ShellSetupPlan,
    },
    sync,
};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::Style,
    text::{Line, Span, Text},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::IsTerminal,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

/// Why the setup screen was opened. The TUI keeps the same state machine for
/// first-run, startup repair, the settings panel and the add/edit preflight so
/// loader/marker/sync policy is never reimplemented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupOrigin {
    /// Interactive `aliasmgr doctor`; `q` exits without writing anything.
    Doctor,
    /// Brand-new configuration; `q`/skip persists an empty `shells.enabled`.
    FirstRun,
    /// Repair an enabled shell whose loader went missing.
    Repair,
    /// Blocked add/edit save; the caller restores the draft afterwards.
    Preflight,
    /// Shell integration panel opened from the settings screen.
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathFocus {
    Executable,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewEntry {
    kind: ShellKind,
    preview: LoaderPreview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    List,
    PathInput {
        kind: ShellKind,
        executable: TextInput,
        profile: TextInput,
        focus: PathFocus,
    },
    Confirm {
        previews: Vec<PreviewEntry>,
        scroll: u16,
    },
    /// R2.2 settings-panel loader action: impact preview awaiting y/n.
    LoaderConfirm {
        kind: ShellKind,
        action: LoaderAction,
        plan: Box<LoaderActionPlan>,
        scroll: u16,
    },
    NeedsPathChoice {
        kind: ShellKind,
    },
    Result,
}

/// Wrapped-row geometry for scrollable setup panels (Confirm/LoaderConfirm).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SetupScrollMetrics {
    pub height: usize,
    pub rows: usize,
    pub max_scroll: u16,
}

#[derive(Debug)]
pub struct SetupApp {
    paths: AppPaths,
    config: aliasmgr_core::config::AppConfig,
    rows: Vec<ShellInstallation>,
    plans: Vec<Option<ShellSetupPlan>>,
    checked: BTreeSet<ShellKind>,
    selected: usize,
    mode: Mode,
    detecting: bool,
    receiver: Option<Receiver<ShellInstallation>>,
    pending_overrides: BTreeMap<ShellKind, (Option<PathBuf>, Option<PathBuf>)>,
    /// Shells the user has explicitly selected/deselected. Rebuilds never
    /// re-add a deselected shell from detection or an existing loader.
    user_touched: BTreeSet<ShellKind>,
    status: String,
    summary: Vec<String>,
    /// Outcomes of the last confirmed apply: attempted vs fully successful.
    /// A loader/sync failure counts as a failure even though the enabled
    /// intent may have been persisted.
    apply_attempts: usize,
    apply_successes: usize,
    quit: bool,
    dirty: bool,
    origin: SetupOrigin,
    /// Shared `runtime.language` read from the config and refreshed on reload.
    pub(crate) lang: Language,
    /// Set by the standalone renderer when the terminal is below the shared
    /// minimum size; only `q`/Ctrl+C are accepted until it grows.
    too_small: bool,
    /// Mirrors `App::jobs.is_busy()`. Writes performed synchronously by the
    /// setup flow (disable, apply, loader actions) are refused while a
    /// background job is running so SQLite/lock waits never race a worker.
    jobs_busy: bool,
    /// Renderer-computed scroll bounds for Confirm/LoaderConfirm/Result panels.
    scroll_metrics: SetupScrollMetrics,
    /// Scroll offset for the Result summary body (not part of `Mode`).
    result_scroll: u16,
}

impl SetupApp {
    fn new(paths: AppPaths) -> Result<Self, AliasError> {
        Self::new_with_origin(paths, SetupOrigin::Doctor, &[])
    }

    /// True while keys are typed into a path field rather than handled as
    /// shortcuts (used to avoid stealing `!`/`m` for the status message view).
    pub(crate) fn accepts_text_input(&self) -> bool {
        matches!(self.mode, Mode::PathInput { .. })
    }

    /// Routes a paste event into the focused path field. Newlines/tabs are
    /// collapsed to spaces; pasted text never acts as Enter or a shortcut.
    pub(crate) fn handle_paste(&mut self, text: &str) -> bool {
        if self.too_small {
            return false;
        }
        let sanitized = crate::text::one_line(text);
        if let Mode::PathInput {
            executable,
            profile,
            focus,
            ..
        } = &mut self.mode
        {
            match focus {
                PathFocus::Executable => executable.insert_str(&sanitized),
                PathFocus::Profile => profile.insert_str(&sanitized),
            }
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Builds the shared setup state and starts detection in the background.
    /// `checked` preselects shells for repair/preflight flows; first-run and
    /// settings still default to persisted intent or an already valid loader.
    pub(crate) fn new_with_origin(
        paths: AppPaths,
        origin: SetupOrigin,
        checked: &[ShellKind],
    ) -> Result<Self, AliasError> {
        let config = paths.load_config()?;
        let lang = Language::from_config_value(&config.runtime.language);
        let mut app = Self {
            paths,
            config,
            rows: Vec::new(),
            plans: Vec::new(),
            checked: checked.iter().cloned().collect(),
            selected: 0,
            mode: Mode::List,
            detecting: false,
            receiver: None,
            pending_overrides: BTreeMap::new(),
            user_touched: checked.iter().cloned().collect(),
            status: tr!(lang, Key::SetupDetecting).to_string(),
            summary: Vec::new(),
            apply_attempts: 0,
            apply_successes: 0,
            quit: false,
            dirty: true,
            origin,
            lang,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        app.start_detection(false);
        Ok(app)
    }

    pub(crate) fn origin(&self) -> SetupOrigin {
        self.origin
    }

    pub(crate) fn set_jobs_busy(&mut self, busy: bool) {
        self.jobs_busy = busy;
    }

    pub(crate) fn set_language(&mut self, language: Language) {
        if self.lang != language {
            self.lang = language;
            self.dirty = true;
        }
    }

    pub(crate) fn is_quit(&self) -> bool {
        self.quit
    }

    /// Current setup prompt/status line. Used by the embedded TUI footer so
    /// the setup status has one visible source instead of a duplicate panel.
    pub(crate) fn status_text(&self) -> &str {
        &self.status
    }

    /// True while the setup screen shows the final Result summary panel.
    pub(crate) fn is_result(&self) -> bool {
        matches!(self.mode, Mode::Result)
    }

    /// Test hook: enter Result with an arbitrary multi-line summary.
    #[cfg(test)]
    pub(crate) fn set_result_for_test(
        &mut self,
        status: String,
        attempts: usize,
        successes: usize,
    ) {
        self.mode = Mode::Result;
        self.status = status.clone();
        self.summary = status.lines().map(str::to_string).collect();
        self.apply_attempts = attempts;
        self.apply_successes = successes;
        self.scroll_metrics = SetupScrollMetrics::default();
        self.result_scroll = 0;
        self.dirty = true;
    }

    /// Footer key groups for the current sub-mode (List, PathInput,
    /// NeedsPathChoice, Confirm, LoaderConfirm, Result). The embedded TUI
    /// footer uses this so its hints always match what the keys do now.
    pub(crate) fn key_groups_for_mode(&self) -> Vec<Group> {
        let language = self.lang;
        match &self.mode {
            Mode::List => key_groups(self.origin, language),
            Mode::PathInput { .. } => vec![
                Group::new(
                    100,
                    vec![Hint::new("Tab/Up/Down", tr!(language, Key::KeySwitchField))],
                ),
                Group::new(
                    95,
                    vec![Hint::new("Enter", tr!(language, Key::KeyNextOrConfirm))],
                ),
                Group::new(90, vec![Hint::new("Esc", tr!(language, Key::KeyCancel))]),
            ],
            Mode::NeedsPathChoice { .. } => vec![
                Group::new(
                    100,
                    vec![
                        Hint::new("1", tr!(language, Key::SetupOptionInstall)),
                        Hint::new("2", tr!(language, Key::SetupOptionManual)),
                    ],
                ),
                Group::new(90, vec![Hint::new("3/Esc", tr!(language, Key::KeyCancel))]),
            ],
            Mode::Confirm { .. } | Mode::LoaderConfirm { .. } => vec![
                Group::new(
                    100,
                    vec![
                        Hint::new("y", tr!(language, Key::KeyApply)),
                        Hint::new("Up/Down", tr!(language, Key::KeyScroll)),
                        Hint::new("PgUp/PgDn", tr!(language, Key::KeyPage)),
                        Hint::new("Home/End", tr!(language, Key::KeyEnds)),
                    ],
                ),
                Group::new(90, vec![Hint::new("n/Esc", tr!(language, Key::KeyCancel))]),
            ],
            Mode::Result => {
                let mut groups = if self.origin == SetupOrigin::Doctor {
                    vec![
                        Group::new(100, vec![Hint::new("Enter", tr!(language, Key::KeyRescan))]),
                        Group::new(90, vec![Hint::new("q/Esc", tr!(language, Key::KeyQuit))]),
                    ]
                } else if self.has_failures() {
                    vec![
                        Group::new(
                            100,
                            vec![Hint::new("Enter", tr!(language, Key::KeyRetryAction))],
                        ),
                        Group::new(90, vec![Hint::new("q/Esc", tr!(language, Key::KeyClose))]),
                    ]
                } else {
                    vec![Group::new(
                        100,
                        vec![Hint::new("Enter/Esc", tr!(language, Key::KeyContinue))],
                    )]
                };
                groups.push(Group::new(
                    80,
                    vec![Hint::new("m", tr!(language, Key::KeyMessages))],
                ));
                groups
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_detecting(&self) -> bool {
        self.detecting
    }

    /// True when the last apply produced at least one fully successful shell
    /// (enabled intent, loader and sync all healthy).
    pub(crate) fn has_success(&self) -> bool {
        self.apply_successes > 0
    }

    /// True when an apply was confirmed, even if every shell failed.
    pub(crate) fn attempted_apply(&self) -> bool {
        self.apply_attempts > 0
    }

    pub(crate) fn has_failures(&self) -> bool {
        self.apply_attempts > self.apply_successes
    }

    pub(crate) fn summary_text(&self) -> String {
        self.summary.join("\n")
    }

    /// Current installed rows and plans, used by the TUI to refresh shell
    /// selector labels after the panel closes.
    pub(crate) fn installations(&self) -> &[ShellInstallation] {
        &self.rows
    }

    pub(crate) fn setup_plans(&self) -> &[Option<ShellSetupPlan>] {
        &self.plans
    }

    /// Deterministic row injection for state/render tests: cancels the probe
    /// thread and rebuilds plans exactly as if detection had finished.
    #[cfg(test)]
    pub(crate) fn inject_rows_for_test(&mut self, rows: Vec<ShellInstallation>) {
        self.receiver = None;
        self.detecting = false;
        self.rows = rows;
        self.rebuild_plans();
        self.dirty = true;
    }

    /// Lines and focused-line index for the PathInput panel (used by the main
    /// TUI to place the terminal cursor over the active field).
    pub(crate) fn cursor_lines(
        &self,
        theme: Theme,
        embedded: bool,
    ) -> Option<(Vec<Line<'static>>, usize)> {
        match &self.mode {
            Mode::PathInput {
                kind,
                executable,
                profile,
                focus,
            } => Some(path_input_lines(
                self.lang, kind, executable, profile, focus, theme, embedded,
            )),
            _ => None,
        }
    }

    /// Test hook: current path-input field values and focus (profile when true).
    #[cfg(test)]
    pub(crate) fn path_input_values_for_test(&self) -> Option<(String, String, bool)> {
        match &self.mode {
            Mode::PathInput {
                executable,
                profile,
                focus,
                ..
            } => Some((
                executable.value().to_string(),
                profile.value().to_string(),
                *focus == PathFocus::Profile,
            )),
            _ => None,
        }
    }

    /// Test hook: force the confirmation mode to check mode-specific footers.
    #[cfg(test)]
    pub(crate) fn set_confirm_mode_for_test(&mut self) {
        self.mode = Mode::Confirm {
            previews: Vec::new(),
            scroll: 0,
        };
        self.dirty = true;
    }

    /// Test hook: enter the editable path-input mode with empty fields.
    #[cfg(test)]
    pub(crate) fn set_path_input_for_test(&mut self, kind: ShellKind) {
        self.mode = Mode::PathInput {
            kind,
            executable: TextInput::default(),
            profile: TextInput::default(),
            focus: PathFocus::Executable,
        };
        self.dirty = true;
    }

    /// Test hook: force the needs-path choice mode.
    #[cfg(test)]
    pub(crate) fn set_needs_path_choice_for_test(&mut self, kind: ShellKind) {
        self.mode = Mode::NeedsPathChoice { kind };
        self.dirty = true;
    }

    /// Test hook: force the result mode.
    #[cfg(test)]
    pub(crate) fn set_result_mode_for_test(&mut self) {
        self.mode = Mode::Result;
        self.result_scroll = 0;
        self.dirty = true;
    }

    /// Test hook: force a failed Result state with retry/close footer keys.
    #[cfg(test)]
    pub(crate) fn set_failure_result_for_test(&mut self) {
        self.mode = Mode::Result;
        self.apply_attempts = 1;
        self.apply_successes = 0;
        self.status = tr!(self.lang, Key::SetupSomeFailed).to_string();
        self.summary = vec![self.status.clone()];
        self.scroll_metrics = SetupScrollMetrics::default();
        self.result_scroll = 0;
        self.dirty = true;
    }

    /// Test hook: replace the probe receiver with a caller-controlled channel
    /// so an App test can drive `poll_detection` without real shell probing.
    #[cfg(test)]
    pub(crate) fn set_detection_receiver_for_test(
        &mut self,
        receiver: Receiver<ShellInstallation>,
    ) {
        self.receiver = Some(receiver);
        self.detecting = true;
        self.rows.clear();
        self.plans.clear();
        self.dirty = true;
    }

    /// Observes and clears the state's redraw flag. The App must copy this to
    /// its own dirty flag: background detection finishing is not an input
    /// event, so otherwise the terminal is not repainted until a key/resize.
    pub(crate) fn take_dirty(&mut self) -> bool {
        let dirty = self.dirty;
        self.dirty = false;
        dirty
    }

    /// Re-reads the shared configuration so a change made by the CLI/GUI while
    /// this screen is open is reflected by the next detection/plan/preview.
    fn reload_config(&mut self) {
        if let Ok(config) = self.paths.load_config() {
            self.lang = Language::from_config_value(&config.runtime.language);
            self.config = config;
        }
    }

    fn start_detection(&mut self, reset_checked: bool) {
        if reset_checked {
            self.checked.clear();
        }
        self.reload_config();
        self.detecting = true;
        self.rows.clear();
        self.plans.clear();
        self.pending_overrides.clear();
        self.status = tr!(self.lang, Key::SetupDetecting).to_string();
        let config = self.config.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            // Send each row as soon as its version probe finishes, so slow
            // probes show per-item progress instead of one long block.
            for kind in SUPPORTED_SHELLS {
                let row = detection::detect_shell(&config, &kind);
                if sender.send(row).is_err() {
                    break;
                }
            }
        });
        self.receiver = Some(receiver);
        self.dirty = true;
    }

    pub(crate) fn poll_detection(&mut self) {
        let Some(receiver) = &self.receiver else {
            return;
        };
        let mut changed = false;
        loop {
            match receiver.try_recv() {
                Ok(row) => {
                    self.rows.push(row);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.detecting = false;
                    changed = true;
                    break;
                }
            }
        }
        if changed {
            self.rebuild_plans();
            if self.detecting {
                self.status = tr!(self.lang, Key::SetupDetectedProgress, self.rows.len());
            } else if self.rows.len() == SUPPORTED_SHELLS.len() {
                self.status = tr!(self.lang, Key::SetupReadyKeys).to_string();
            } else {
                self.status = tr!(self.lang, Key::SetupDetectionStopped, self.rows.len());
            }
            self.dirty = true;
        }
    }

    fn rebuild_plans(&mut self) {
        self.reload_config();
        self.plans = self
            .rows
            .iter()
            .map(|row| {
                let (executable, profile) = self
                    .pending_overrides
                    .get(&row.kind)
                    .cloned()
                    .unwrap_or((None, None));
                if executable.is_none() && profile.is_none() {
                    shell_setup::plan_shell_setup_with_installation(
                        &self.config,
                        &self.paths,
                        &row.kind,
                        row,
                        None,
                        None,
                    )
                    .ok()
                } else {
                    // Overrides (including the clear sentinel) change detection
                    // itself, so re-plan instead of reusing the probed row.
                    shell_setup::plan_shell_setup(
                        &self.config,
                        &self.paths,
                        &row.kind,
                        executable.as_deref(),
                        profile.as_deref(),
                    )
                    .ok()
                }
            })
            .collect();
        let enabled = shell_setup::enabled_shells(&self.config);
        // Defaults are applied only to shells the user has not touched. This
        // keeps an explicit deselect (or a persisted disable) from being
        // undone by a rescan, a config reload or a refresh after applying.
        for (row, plan) in self.rows.iter().zip(self.plans.iter()) {
            // Use the effective plan: a WSL launcher row with a native
            // executable override is no longer a WSL integration target.
            let effective_wsl = plan.as_ref().map(|plan| plan.wsl).unwrap_or(row.wsl);
            if effective_wsl {
                self.checked.remove(&row.kind);
                continue;
            }
            if self.user_touched.contains(&row.kind) {
                continue;
            }
            let default_checked = match self.origin {
                // First-run and the standalone doctor keep their historical
                // default: persisted intent or an already valid loader.
                SetupOrigin::FirstRun | SetupOrigin::Doctor => {
                    enabled.contains(&row.kind)
                        || plan
                            .as_ref()
                            .map(|plan| plan.loader_status.is_installed())
                            .unwrap_or(false)
                }
                // Settings/repair only preselect enabled intent; a disabled
                // shell with a leftover loader is not silently applied.
                SetupOrigin::Settings | SetupOrigin::Repair => enabled.contains(&row.kind),
                // Preflight starts from the exact problem set passed in by the
                // caller (already marked touched).
                SetupOrigin::Preflight => false,
            };
            if default_checked {
                self.checked.insert(row.kind.clone());
            } else {
                self.checked.remove(&row.kind);
            }
        }
        if self.selected >= self.rows.len() {
            self.selected = self.rows.len().saturating_sub(1);
        }
    }

    fn current_row(&self) -> Option<&ShellInstallation> {
        self.rows.get(self.selected)
    }

    fn current_plan(&self) -> Option<&ShellSetupPlan> {
        self.plans.get(self.selected).and_then(|plan| plan.as_ref())
    }

    fn plan_for(&self, kind: &ShellKind) -> Option<&ShellSetupPlan> {
        self.rows
            .iter()
            .position(|row| &row.kind == kind)
            .and_then(|index| self.plans.get(index).and_then(|plan| plan.as_ref()))
    }

    fn apply_kinds(&self) -> Vec<ShellKind> {
        let present: Vec<ShellKind> = self
            .checked
            .iter()
            .filter(|kind| self.rows.iter().any(|row| &row.kind == *kind))
            .cloned()
            .collect();
        if present.is_empty() && self.origin == SetupOrigin::Doctor {
            // The standalone doctor keeps its "Enter previews the cursor row"
            // convenience; TUI flows never apply a shell the user deselected.
            return self
                .current_row()
                .map(|row| vec![row.kind.clone()])
                .unwrap_or_default();
        }
        present
    }

    fn begin_path_input(&mut self) {
        let Some(row) = self.current_row() else {
            return;
        };
        let kind = row.kind.clone();
        let is_wsl = row.wsl;
        let executable = if is_wsl {
            // Never offer the WSL launcher as the integration executable.
            String::new()
        } else {
            self.current_plan()
                .and_then(|plan| plan.executable.clone())
                .filter(|path| path.is_file())
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        };
        let profile = self
            .current_plan()
            .and_then(|plan| plan.loader_target.clone())
            .or_else(|| shell_setup::default_profile_path(&self.config, &self.paths, &kind))
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.mode = Mode::PathInput {
            kind,
            executable: TextInput::new(executable),
            profile: TextInput::new(profile),
            focus: PathFocus::Executable,
        };
        self.status = if is_wsl {
            tr!(self.lang, Key::SetupWslPathStatus).to_string()
        } else {
            tr!(self.lang, Key::SetupPathStatus).to_string()
        };
        self.dirty = true;
    }

    fn confirm_ready_row(&mut self) {
        let kinds = self.apply_kinds();
        self.build_confirm(kinds);
    }

    /// Builds a preview for every shell that will be applied. Nothing is
    /// written until the user confirms this exact set; a shell that cannot be
    /// previewed blocks the action instead of being silently applied.
    fn build_confirm(&mut self, kinds: Vec<ShellKind>) {
        // A CLI/GUI edit may have changed enabled intent or path overrides
        // since this screen opened; preview against the current shared config.
        self.reload_config();
        self.rebuild_plans();
        // The reload/rebuild may have removed a shell from the selection (for
        // example an external disable). Apply only shells still selected; the
        // doctor's cursor-row fallback remains the one exception.
        let kinds = if self.origin == SetupOrigin::Doctor && self.checked.is_empty() {
            kinds
        } else {
            kinds
                .into_iter()
                .filter(|kind| self.checked.contains(kind))
                .collect()
        };
        if kinds.is_empty() {
            self.status = tr!(self.lang, Key::SetupSelectAtLeastOne).to_string();
            self.mode = Mode::List;
            self.dirty = true;
            return;
        }
        let mut previews = Vec::new();
        let mut seen = Vec::new();
        for kind in kinds {
            if seen.contains(&kind) {
                continue;
            }
            seen.push(kind.clone());
            let Some(plan) = self.plan_for(&kind) else {
                self.status = tr!(self.lang, Key::SetupNoPlan, kind.label());
                self.mode = Mode::List;
                self.dirty = true;
                return;
            };
            match plan.action {
                SetupAction::WslManual if !self.pending_overrides.contains_key(&kind) => {
                    self.status = tr!(self.lang, Key::SetupWslChooseNative, kind.label());
                    self.mode = Mode::List;
                    self.dirty = true;
                    return;
                }
                SetupAction::NeedsPath if !plan.detected => {
                    self.status = tr!(self.lang, Key::SetupNeedsExistingExe, kind.label());
                    self.mode = Mode::List;
                    self.dirty = true;
                    return;
                }
                SetupAction::NeedsPath if !self.pending_overrides.contains_key(&kind) => {
                    self.status = tr!(self.lang, Key::SetupNeedsPathsFirst, kind.label());
                    self.mode = Mode::List;
                    self.dirty = true;
                    return;
                }
                SetupAction::WslManual
                | SetupAction::NeedsPath
                | SetupAction::Enable
                | SetupAction::InstallLoader => {}
            }
            let (executable, profile) = self
                .pending_overrides
                .get(&kind)
                .cloned()
                .unwrap_or((None, None));
            let preview = match shell_setup::preview_loader(
                &self.config,
                &self.paths,
                &kind,
                executable.as_deref(),
                profile.as_deref(),
            ) {
                Ok(Some(preview)) => preview,
                Ok(None) => {
                    self.status = tr!(self.lang, Key::SetupNoProfileTarget, kind.label());
                    self.mode = Mode::List;
                    self.dirty = true;
                    return;
                }
                Err(error) => {
                    self.status = tr!(self.lang, Key::SetupShellError, kind.label(), error);
                    self.mode = Mode::List;
                    self.dirty = true;
                    return;
                }
            };
            previews.push(PreviewEntry {
                kind: kind.clone(),
                preview,
            });
        }
        if previews.is_empty() {
            self.status = tr!(self.lang, Key::SetupSelectAtLeastOne).to_string();
            self.mode = Mode::List;
            self.dirty = true;
            return;
        }
        self.mode = Mode::Confirm {
            previews,
            scroll: 0,
        };
        self.scroll_metrics = SetupScrollMetrics::default();
        self.status = tr!(self.lang, Key::SetupReviewConfirm).to_string();
        self.dirty = true;
    }

    fn finish_path_input(&mut self) {
        let Mode::PathInput {
            kind,
            executable,
            profile,
            ..
        } = self.mode.clone()
        else {
            return;
        };
        let executable_path =
            aliasmgr_core::config::expand_home_path(Path::new(executable.value().trim()));
        if !executable_path.is_absolute() {
            self.status = tr!(
                self.lang,
                Key::SetupExecutableMustBeAbsolute,
                executable_path.display()
            );
            self.dirty = true;
            return;
        }
        if !executable_path.is_file() {
            self.status = tr!(
                self.lang,
                Key::SetupExecutableNotFound,
                executable_path.display()
            );
            self.dirty = true;
            return;
        }
        let profile_path = profile.value().trim();
        let profile_override = if profile_path.is_empty() {
            None
        } else {
            let path = aliasmgr_core::config::expand_home_path(Path::new(profile_path));
            if !path.is_absolute() {
                self.status = tr!(self.lang, Key::SetupProfileMustBeAbsolute, path.display());
                self.dirty = true;
                return;
            }
            Some(path)
        };
        let plan = match shell_setup::plan_shell_setup(
            &self.config,
            &self.paths,
            &kind,
            Some(&executable_path),
            profile_override.as_deref(),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.status = tr!(self.lang, Key::SetupShellError, kind.label(), error);
                self.dirty = true;
                return;
            }
        };
        if !plan.detected {
            self.status = tr!(self.lang, Key::SetupExecutableNotDetected, kind.label());
            self.dirty = true;
            return;
        }
        // A native executable supplied for a WSL launcher row changes what the
        // row represents. Update the cached installation so rendering, Space
        // and selection rebuilds see a native row instead of the launcher.
        if let Some(row) = self.rows.iter_mut().find(|row| row.kind == kind) {
            row.executable = plan.executable.clone();
            row.detected = plan.detected;
            row.source = plan.source;
            row.wsl = plan.wsl;
        }
        self.pending_overrides
            .insert(kind.clone(), (Some(executable_path), profile_override));
        self.user_touched.insert(kind.clone());
        self.checked.insert(kind);
        // The manual paths change detection itself, so rebuild before reading
        // plans for the confirmation screen (otherwise the old NeedsPath plan
        // would reject the just-entered executable forever).
        self.rebuild_plans();
        let kinds = self.apply_kinds();
        self.build_confirm(kinds);
    }

    fn apply_confirmed(&mut self) {
        let Mode::Confirm { previews, .. } = self.mode.clone() else {
            return;
        };
        if self.jobs_busy {
            self.status = tr!(self.lang, Key::JobRunningBeforeWrite).to_string();
            self.dirty = true;
            return;
        }
        let mut summary = Vec::new();
        let mut applied = Vec::new();
        self.apply_attempts = previews.len();
        self.apply_successes = 0;
        // Apply exactly the previewed set: build_confirm refuses to produce a
        // confirmation screen that omits any shell about to be written.
        for entry in previews {
            let kind = entry.kind;
            let (executable, profile) = self
                .pending_overrides
                .get(&kind)
                .cloned()
                .unwrap_or((None, None));
            let options = ShellSetupOptions {
                executable,
                profile,
                sync: true,
            };
            match shell_setup::apply_shell_setup(&self.paths, &kind, &options) {
                Ok(outcome) => {
                    let mut facts = vec![tr!(self.lang, Key::SetupResultEnabled).to_string()];
                    if outcome.loader_changed {
                        facts.push(tr!(self.lang, Key::SetupLoaderInstalledWord).to_string());
                    } else if outcome.loader_installed {
                        facts.push(tr!(self.lang, Key::SetupLoaderPresentWord).to_string());
                    }
                    if let Some(error) = &outcome.loader_error {
                        facts.push(tr!(self.lang, Key::SetupLoaderErrorWord, error));
                    }
                    if let Some(error) = &outcome.sync_error {
                        facts.push(tr!(self.lang, Key::SetupSyncErrorWord, error));
                    } else if let Some(run) = &outcome.sync {
                        if run.failed() {
                            facts.push(tr!(
                                self.lang,
                                Key::SetupSyncFailedWord,
                                run.failure_summary().join("; ")
                            ));
                        } else {
                            facts.push(tr!(self.lang, Key::SetupSyncOkWord).to_string());
                        }
                    }
                    if !outcome.has_errors() {
                        self.apply_successes += 1;
                        // Keep failed overrides for a retry; a healthy shell
                        // no longer needs its pending manual paths.
                        self.pending_overrides.remove(&kind);
                    }
                    applied.push((kind.clone(), outcome.executable.clone()));
                    let line = tr!(
                        self.lang,
                        Key::SetupShellLine,
                        kind.label(),
                        facts.join(tr!(self.lang, Key::SetupListSeparator))
                    );
                    summary.push(line);
                    if outcome.loader_installed {
                        summary.push(tr!(
                            self.lang,
                            Key::SetupReloadLine,
                            sync::reload_command(&self.paths.root, &kind)
                        ));
                    }
                }
                Err(error) => {
                    summary.push(tr!(self.lang, Key::SetupShellLine, kind.label(), error))
                }
            }
        }
        self.summary = summary.clone();
        self.status = if summary.is_empty() {
            tr!(self.lang, Key::SetupNoChanges).to_string()
        } else {
            summary.join("\n")
        };
        self.mode = Mode::Result;
        self.result_scroll = 0;
        // Refresh the rows/plans for the shells that were applied so the TUI
        // selector and a reopen of this panel see the new loader state instead
        // of the pre-apply cache. This uses the outcome executable, not another
        // version probe.
        self.reload_config();
        for (kind, executable) in applied {
            let detected = executable.as_ref().is_some_and(|path| path.is_file());
            let row = ShellInstallation {
                kind: kind.clone(),
                executable,
                detected,
                source: if detected {
                    detection::ShellDetectionSource::Manual
                } else {
                    detection::ShellDetectionSource::NotFound
                },
                version: None,
                wsl: false,
            };
            if let Some(existing) = self.rows.iter_mut().find(|row| row.kind == kind) {
                *existing = row;
            } else {
                self.rows.push(row);
            }
        }
        self.rebuild_plans();
        self.dirty = true;
    }

    /// Settings panel action: persist `enabled=false` for the current shell.
    /// The loader block is left alone (removing it is the advanced
    /// `shell uninstall` operation) and the executable is recorded in
    /// `shells.seen` by core so startup does not immediately re-offer it.
    fn disable_current(&mut self) {
        if self.jobs_busy {
            self.status = tr!(self.lang, Key::JobRunningBeforeWrite).to_string();
            self.dirty = true;
            return;
        }
        let Some(row) = self.current_row() else {
            return;
        };
        if row.wsl {
            self.status = tr!(self.lang, Key::SetupWslCannotDisable).to_string();
            self.dirty = true;
            return;
        }
        let kind = row.kind.clone();
        match shell_setup::set_shell_enabled(&self.paths, &kind, false) {
            Ok(config) => {
                self.config = config;
                self.user_touched.insert(kind.clone());
                self.checked.remove(&kind);
                self.pending_overrides.remove(&kind);
                self.rebuild_plans();
                self.status = tr!(self.lang, Key::SetupDisabledNote, kind.label());
            }
            Err(error) => self.status = tr!(self.lang, Key::SetupShellError, kind.label(), error),
        }
        self.dirty = true;
    }

    /// Settings panel action: preview platform defaults for executable and
    /// profile. Nothing is persisted until the previewed set is confirmed;
    /// core recognises the sentinel and removes the stored overrides.
    fn clear_overrides_current(&mut self) {
        let Some(row) = self.current_row() else {
            return;
        };
        if row.wsl {
            self.status = tr!(self.lang, Key::SetupWslCannotOverride).to_string();
            self.dirty = true;
            return;
        }
        let kind = row.kind.clone();
        self.pending_overrides.insert(
            kind.clone(),
            (
                Some(PathBuf::from(shell_setup::CLEAR_OVERRIDE)),
                Some(PathBuf::from(shell_setup::CLEAR_OVERRIDE)),
            ),
        );
        self.user_touched.insert(kind.clone());
        self.checked.insert(kind.clone());
        self.rebuild_plans();
        self.status = tr!(self.lang, Key::SetupOverridesCleared, kind.label());
        self.dirty = true;
    }

    fn loader_action_blocker_text(
        &self,
        kind: &ShellKind,
        blocker: &LoaderActionBlocker,
    ) -> String {
        match blocker.code.as_str() {
            "wsl_manual" => tr!(self.lang, Key::SetupLoaderActionBlockedWsl).to_string(),
            "loader_unavailable" => tr!(
                self.lang,
                Key::SetupLoaderActionBlockedUnavailable,
                kind.label()
            ),
            "loader_unsafe" => tr!(self.lang, Key::SetupLoaderActionBlockedUnsafe).to_string(),
            "loader_unreadable" | "loader_permission" | "loader_io" => tr!(
                self.lang,
                Key::SetupLoaderActionBlockedUnreadable,
                blocker.code,
                blocker.detail
            ),
            "loader_config" => tr!(
                self.lang,
                Key::SetupLoaderActionBlockedConfig,
                blocker.detail
            ),
            _ => tr!(
                self.lang,
                Key::SetupLoaderActionBlockedGeneric,
                kind.label(),
                blocker.code
            ),
        }
    }

    /// Settings panel: build a read-only impact preview for the current row.
    /// Nothing is written until the user confirms in `Mode::LoaderConfirm`.
    fn begin_loader_action(&mut self, action: LoaderAction) {
        let Some(kind) = self.current_row().map(|row| row.kind.clone()) else {
            return;
        };
        self.reload_config();
        // Always plan against the current shared config with a fresh
        // detection pass: the cached row may be stale after an external config
        // change, and this is the persisted state apply will act on.
        let plan = match shell_setup::plan_loader_action(&self.config, &self.paths, &kind, action) {
            Ok(plan) => plan,
            Err(error) => {
                self.mode = Mode::List;
                self.status = tr!(self.lang, Key::SetupShellError, kind.label(), error).to_string();
                self.dirty = true;
                return;
            }
        };
        if let Some(blocker) = &plan.blocked {
            self.mode = Mode::List;
            self.status = self.loader_action_blocker_text(&kind, blocker);
            self.dirty = true;
            return;
        }
        self.mode = Mode::LoaderConfirm {
            kind,
            action,
            plan: Box::new(plan),
            scroll: 0,
        };
        self.scroll_metrics = SetupScrollMetrics::default();
        self.status = tr!(self.lang, Key::SetupLoaderActionReview).to_string();
        self.dirty = true;
    }

    /// Confirmed loader install/repair or removal. Applies exactly the
    /// previewed single-shell action through the shared `shell_setup` API,
    /// then refreshes rows/plans from the shared configuration.
    fn apply_loader_confirmed(&mut self) {
        let Mode::LoaderConfirm { kind, action, .. } = self.mode.clone() else {
            return;
        };
        if self.jobs_busy {
            self.status = tr!(self.lang, Key::JobRunningBeforeWrite).to_string();
            self.dirty = true;
            return;
        }
        self.apply_attempts = 1;
        self.apply_successes = 0;
        let mut summary = Vec::new();
        match shell_setup::apply_loader_action(&self.paths, &kind, action) {
            Ok(outcome) => {
                let change_word = match outcome.block_change {
                    LoaderBlockChange::Write => tr!(self.lang, Key::SetupLoaderResultWritten),
                    LoaderBlockChange::Replace => tr!(self.lang, Key::SetupLoaderResultReplaced),
                    LoaderBlockChange::Remove => tr!(self.lang, Key::SetupLoaderResultRemoved),
                    LoaderBlockChange::None => tr!(self.lang, Key::SetupLoaderResultUnchanged),
                };
                let intent_word = if outcome.enabled_changed {
                    if outcome.enabled {
                        tr!(self.lang, Key::SetupResultEnabled)
                    } else {
                        tr!(self.lang, Key::SetupLoaderResultDisabled)
                    }
                } else if outcome.enabled {
                    tr!(self.lang, Key::SetupLoaderResultEnabledUnchanged)
                } else {
                    tr!(self.lang, Key::SetupLoaderResultDisabledUnchanged)
                };
                let mut facts = vec![change_word.to_string(), intent_word.to_string()];
                if outcome.backup_created {
                    if let Some(directory) = &outcome.backup_dir {
                        facts.push(
                            tr!(self.lang, Key::SetupLoaderResultBackup, directory.display())
                                .to_string(),
                        );
                    }
                }
                summary.push(tr!(
                    self.lang,
                    Key::SetupShellLine,
                    kind.label(),
                    facts.join(tr!(self.lang, Key::SetupListSeparator))
                ));
                if outcome.loader_installed {
                    summary.push(tr!(
                        self.lang,
                        Key::SetupReloadLine,
                        sync::reload_command(&self.paths.root, &kind)
                    ));
                }
                self.apply_successes = 1;
            }
            Err(error) => {
                summary.push(tr!(self.lang, Key::SetupShellLine, kind.label(), error));
            }
        }
        self.summary = summary.clone();
        self.status = summary.join("\n");
        self.mode = Mode::Result;
        self.result_scroll = 0;
        // Refresh rows/plans from the persisted config so the loader state,
        // targets and TUI shell selector reflect the applied change.
        self.reload_config();
        self.rebuild_plans();
        self.dirty = true;
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) {
        // Release events (and any non-Press/Repeat kind) never act, matching
        // the main TUI and shared text inputs.
        if !is_actionable(&key) {
            return;
        }
        if self.too_small {
            // Same contract as the main TUI: when the frame is below the
            // minimum only q / Ctrl+C are accepted, so invisible actions can
            // never fire.
            let plain_q = !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT)
                && matches!(key.code, KeyCode::Char('q'));
            if is_ctrl(&key, 'c') || plain_q {
                self.quit = true;
            }
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.quit = true;
            return;
        }
        match self.mode.clone() {
            Mode::List => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.selected = self.selected.saturating_sub(1);
                    self.dirty = true;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !self.rows.is_empty() {
                        self.selected = (self.selected + 1).min(self.rows.len() - 1);
                    }
                    self.dirty = true;
                }
                KeyCode::Char(' ') => {
                    if let Some(row) = self.current_row() {
                        let kind = row.kind.clone();
                        let wsl = row.wsl;
                        if wsl {
                            self.status = tr!(self.lang, Key::SetupWslLauncherHint).to_string();
                        } else {
                            self.user_touched.insert(kind.clone());
                            if !self.checked.remove(&kind) {
                                self.checked.insert(kind);
                            }
                        }
                        self.dirty = true;
                    }
                }
                KeyCode::Enter => {
                    if self.detecting {
                        self.status = tr!(self.lang, Key::SetupStillDetecting).to_string();
                        self.dirty = true;
                    } else if let Some(action) = self.current_plan().map(|plan| plan.action) {
                        match action {
                            SetupAction::NeedsPath => {
                                if let Some(row) = self.current_row() {
                                    self.mode = Mode::NeedsPathChoice {
                                        kind: row.kind.clone(),
                                    };
                                    self.status =
                                        tr!(self.lang, Key::SetupNeedsPathChoiceHint).to_string();
                                    self.dirty = true;
                                }
                            }
                            SetupAction::WslManual => {
                                self.begin_path_input();
                            }
                            SetupAction::Enable | SetupAction::InstallLoader => {
                                self.confirm_ready_row()
                            }
                        }
                    }
                }
                KeyCode::Char('r') => self.start_detection(false),
                KeyCode::Char('e') if self.origin != SetupOrigin::Doctor => {
                    self.begin_path_input();
                }
                KeyCode::Char('c') if self.origin != SetupOrigin::Doctor => {
                    self.clear_overrides_current();
                }
                KeyCode::Char('d') if self.origin == SetupOrigin::Settings => {
                    self.disable_current();
                }
                KeyCode::Char('i') if self.origin == SetupOrigin::Settings => {
                    self.begin_loader_action(LoaderAction::InstallRepair);
                }
                KeyCode::Char('u') if self.origin == SetupOrigin::Settings => {
                    self.begin_loader_action(LoaderAction::Uninstall);
                }
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                _ => {}
            },
            Mode::PathInput {
                mut executable,
                mut profile,
                mut focus,
                kind,
            } => match key.code {
                KeyCode::Esc => {
                    self.mode = Mode::List;
                    self.dirty = true;
                }
                KeyCode::Tab | KeyCode::Up | KeyCode::Down => {
                    focus = match focus {
                        PathFocus::Executable => PathFocus::Profile,
                        PathFocus::Profile => PathFocus::Executable,
                    };
                    self.mode = Mode::PathInput {
                        kind,
                        executable,
                        profile,
                        focus,
                    };
                    self.dirty = true;
                }
                KeyCode::Enter => {
                    if focus == PathFocus::Executable {
                        self.mode = Mode::PathInput {
                            kind,
                            executable,
                            profile,
                            focus: PathFocus::Profile,
                        };
                        self.dirty = true;
                    } else {
                        self.mode = Mode::PathInput {
                            kind,
                            executable,
                            profile,
                            focus,
                        };
                        self.finish_path_input();
                    }
                }
                _ => {
                    // Full single-line editing (cursor movement, Home/End,
                    // Delete, Ctrl editing keys, AltGr characters) comes from
                    // the shared TextInput. Cursor-only keys (Left/Right/Home/
                    // End) do not change the value, so always request a redraw
                    // to move the reverse-video cursor, including standalone.
                    match focus {
                        PathFocus::Executable => {
                            executable.handle_key(key);
                        }
                        PathFocus::Profile => {
                            profile.handle_key(key);
                        }
                    }
                    self.mode = Mode::PathInput {
                        kind,
                        executable,
                        profile,
                        focus,
                    };
                    self.dirty = true;
                }
            },
            Mode::NeedsPathChoice { kind } => match key.code {
                KeyCode::Char('1') => {
                    self.status = tr!(self.lang, Key::SetupInstallInstruction, kind.label());
                    self.mode = Mode::List;
                    self.dirty = true;
                }
                KeyCode::Char('2') => self.begin_path_input(),
                KeyCode::Char('3') | KeyCode::Esc => {
                    self.mode = Mode::List;
                    self.status = tr!(self.lang, Key::SetupCancelled).to_string();
                    self.dirty = true;
                }
                _ => {}
            },
            Mode::Confirm { mut scroll, .. } => {
                let metrics = self.scroll_metrics;
                let page = metrics.height.max(1) as u16;
                let max = metrics.max_scroll;
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        scroll = scroll.saturating_sub(1).min(max);
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        scroll = scroll.saturating_add(1).min(max);
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::PageUp => {
                        scroll = scroll.saturating_sub(page).min(max);
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::PageDown => {
                        scroll = scroll.saturating_add(page).min(max);
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Home | KeyCode::Char('g') => {
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = 0;
                        }
                        self.dirty = true;
                    }
                    KeyCode::End | KeyCode::Char('G') => {
                        if let Mode::Confirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = max;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Char('y' | 'Y') => self.apply_confirmed(),
                    KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                        self.mode = Mode::List;
                        self.status = tr!(self.lang, Key::SetupCancelled).to_string();
                        self.dirty = true;
                    }
                    _ => {}
                }
            }
            Mode::LoaderConfirm { mut scroll, .. } => {
                let metrics = self.scroll_metrics;
                let page = metrics.height.max(1) as u16;
                let max = metrics.max_scroll;
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        scroll = scroll.saturating_sub(1).min(max);
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        scroll = scroll.saturating_add(1).min(max);
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::PageUp => {
                        scroll = scroll.saturating_sub(page).min(max);
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::PageDown => {
                        scroll = scroll.saturating_add(page).min(max);
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = scroll;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Home | KeyCode::Char('g') => {
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = 0;
                        }
                        self.dirty = true;
                    }
                    KeyCode::End | KeyCode::Char('G') => {
                        if let Mode::LoaderConfirm {
                            scroll: current, ..
                        } = &mut self.mode
                        {
                            *current = max;
                        }
                        self.dirty = true;
                    }
                    KeyCode::Char('y' | 'Y') => self.apply_loader_confirmed(),
                    KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                        self.mode = Mode::List;
                        self.status = tr!(self.lang, Key::SetupCancelled).to_string();
                        self.dirty = true;
                    }
                    _ => {}
                }
            }
            Mode::Result => {
                let metrics = self.scroll_metrics;
                let page = metrics.height.max(1) as u16;
                let max = metrics.max_scroll;
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.result_scroll = self.result_scroll.saturating_sub(1).min(max);
                        self.dirty = true;
                        return;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.result_scroll = self.result_scroll.saturating_add(1).min(max);
                        self.dirty = true;
                        return;
                    }
                    KeyCode::PageUp => {
                        self.result_scroll = self.result_scroll.saturating_sub(page).min(max);
                        self.dirty = true;
                        return;
                    }
                    KeyCode::PageDown => {
                        self.result_scroll = self.result_scroll.saturating_add(page).min(max);
                        self.dirty = true;
                        return;
                    }
                    KeyCode::Home | KeyCode::Char('g') => {
                        self.result_scroll = 0;
                        self.dirty = true;
                        return;
                    }
                    KeyCode::End | KeyCode::Char('G') => {
                        self.result_scroll = max;
                        self.dirty = true;
                        return;
                    }
                    _ => {}
                }
                if self.origin == SetupOrigin::Doctor {
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                        _ => {
                            self.mode = Mode::List;
                            self.start_detection(false);
                        }
                    }
                } else if self.has_failures() {
                    // Keep failed overrides and let the user retry in place;
                    // q/Esc returns to the caller with the failure reported.
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                        _ => {
                            self.mode = Mode::List;
                            self.rebuild_plans();
                            self.status = tr!(self.lang, Key::SetupSomeFailed).to_string();
                        }
                    }
                } else {
                    // TUI flows return to the suspended screen; only the
                    // standalone doctor screen rescans in place.
                    self.quit = true;
                }
            }
        }
    }
}

fn render(frame: &mut Frame, app: &mut SetupApp) {
    let theme = Theme::detect();
    let area = frame.area();
    app.too_small = area.width < crate::ui::MIN_WIDTH || area.height < crate::ui::MIN_FRAME_HEIGHT;
    if app.too_small {
        crate::ui::render_too_small_message(frame, area, theme, app.lang);
        if theme.ascii {
            crate::text::fold_ascii_buffer(frame.buffer_mut());
        }
        return;
    }
    prepare_scroll_metrics(app, area, false);
    render_in(frame, area, app, theme, false);
}

fn styled_block<'a>(theme: Theme, title: &str) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_set(theme.border_set())
        .border_style(theme.muted())
        .title(Line::from(Span::styled(title.to_string(), theme.title())))
}

fn loader_status_label(language: Language, status: &str) -> &'static str {
    match status {
        "installed" => Key::SetupLoaderStatusInstalled.text(language),
        "missing" => Key::SetupLoaderStatusMissing.text(language),
        "unavailable" => Key::SetupLoaderStatusUnavailable.text(language),
        "error" => Key::SetupLoaderStatusError.text(language),
        _ => "...",
    }
}

fn loader_action_label(language: Language, action: LoaderAction) -> &'static str {
    match action {
        LoaderAction::InstallRepair => Key::SetupLoaderActionInstall.text(language),
        LoaderAction::Uninstall => Key::SetupLoaderActionUninstall.text(language),
    }
}

fn loader_block_state_label(language: Language, state: &LoaderBlockState) -> &'static str {
    match state {
        LoaderBlockState::Missing => Key::SetupLoaderStateMissing.text(language),
        LoaderBlockState::Valid => Key::SetupLoaderStateValid.text(language),
        LoaderBlockState::Stale => Key::SetupLoaderStateStale.text(language),
        LoaderBlockState::OtherConfigRoot => Key::SetupLoaderStateOtherRoot.text(language),
        LoaderBlockState::Unavailable => Key::SetupLoaderStateUnavailable.text(language),
        LoaderBlockState::Unreadable { .. } => Key::SetupLoaderStateUnreadable.text(language),
        LoaderBlockState::Unsafe { .. } => Key::SetupLoaderStateUnsafe.text(language),
        LoaderBlockState::Error { .. } => Key::SetupLoaderStateError.text(language),
    }
}

fn loader_block_change_label(language: Language, change: LoaderBlockChange) -> &'static str {
    match change {
        LoaderBlockChange::None => Key::SetupLoaderChangeNone.text(language),
        LoaderBlockChange::Write => Key::SetupLoaderChangeWrite.text(language),
        LoaderBlockChange::Replace => Key::SetupLoaderChangeReplace.text(language),
        LoaderBlockChange::Remove => Key::SetupLoaderChangeRemove.text(language),
    }
}

fn loader_intent_label(
    language: Language,
    kind: &ShellKind,
    enabled_change: Option<bool>,
) -> String {
    match enabled_change {
        Some(true) => tr!(language, Key::SetupLoaderWillEnable, kind.label()),
        Some(false) => tr!(language, Key::SetupLoaderWillDisable, kind.label()),
        None => tr!(language, Key::SetupLoaderIntentUnchanged).to_string(),
    }
}

fn loader_backup_label(language: Language, plan: &LoaderActionPlan) -> String {
    if plan.backup.will_create {
        let directory = plan
            .backup
            .directory
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        tr!(
            language,
            Key::SetupLoaderBackupCreate,
            directory,
            plan.backup.keep
        )
    } else {
        tr!(language, Key::SetupLoaderBackupNone).to_string()
    }
}

/// Shared key groups for the embedded footer and the standalone setup screen's
/// own Keys block. Doctor advertises only its own keys; other origins include
/// the settings-panel actions.
pub(crate) fn key_groups(origin: SetupOrigin, language: Language) -> Vec<Group> {
    let move_hint = Hint::new("Up/Down", tr!(language, Key::KeyMove));
    if origin == SetupOrigin::Doctor {
        vec![
            Group::new(100, vec![move_hint]),
            Group::new(
                95,
                vec![
                    Hint::new("Space", tr!(language, Key::KeyEnable)),
                    Hint::new("Enter", tr!(language, Key::KeyPreviewApply)),
                ],
            ),
            Group::new(
                90,
                vec![
                    Hint::new("r", tr!(language, Key::KeyRescan)),
                    Hint::new("q", tr!(language, Key::KeyQuit)),
                ],
            ),
        ]
    } else {
        let mut shell_hints = vec![Hint::new("r", tr!(language, Key::KeyRescan))];
        if origin == SetupOrigin::Settings {
            shell_hints.push(Hint::new("d", tr!(language, Key::KeyDisable)));
            shell_hints.push(Hint::new("i", tr!(language, Key::KeyInstallRepair)));
            shell_hints.push(Hint::new("u", tr!(language, Key::KeyRemoveLoader)));
        }
        shell_hints.push(Hint::new("q", tr!(language, Key::KeySkipBack)));
        vec![
            Group::new(
                100,
                vec![move_hint, Hint::new("Space", tr!(language, Key::KeySelect))],
            ),
            Group::new(
                95,
                vec![
                    Hint::new("Enter", tr!(language, Key::KeyPreviewApply)),
                    Hint::new("e", tr!(language, Key::KeyPaths)),
                    Hint::new("c", tr!(language, Key::KeyDefaults)),
                ],
            ),
            Group::new(90, shell_hints),
        ]
    }
}

/// Renders the setup state into an arbitrary area so the TUI can embed it as a
/// screen and the standalone `doctor` flow can use the whole terminal.
///
/// When embedded in the main TUI (`embedded = true`), the surrounding app
/// already owns the footer (mode-specific key groups) and the status line
/// (setup status surfaced there), so the internal Keys/Status panels are
/// omitted and the extra rows go to the shell list and panels. The standalone
/// screen keeps its own panels.
pub(crate) fn render_in(
    frame: &mut Frame,
    area: Rect,
    app: &SetupApp,
    theme: Theme,
    embedded: bool,
) {
    render_inner(frame, area, app, theme, embedded);
    if theme.ascii {
        crate::text::fold_ascii_buffer(frame.buffer_mut());
    }
}

/// Localized PathInput lines with the editable fields and their reverse-video
/// cursor spans, plus the source-line index of the focused field (used for the
/// terminal cursor position).
fn path_input_lines(
    language: Language,
    kind: &ShellKind,
    executable: &TextInput,
    profile: &TextInput,
    focus: &PathFocus,
    theme: Theme,
    embedded: bool,
) -> (Vec<Line<'static>>, usize) {
    let marker = |is_focus: bool| if is_focus { ">" } else { " " };
    let body_key = if embedded {
        Key::SetupPathInputBodyEmbedded
    } else {
        Key::SetupPathInputBody
    };
    let base = tr!(
        language,
        body_key,
        kind.label(),
        marker(*focus == PathFocus::Executable),
        "",
        marker(*focus == PathFocus::Profile),
        ""
    );
    let mut lines = base
        .split('\n')
        .map(|row| Line::from(row.to_string()))
        .collect::<Vec<_>>();
    let mut cursor_line = 0;
    if lines.len() >= 3 {
        match focus {
            PathFocus::Executable => {
                lines[1]
                    .spans
                    .extend(crate::ui::input_spans(executable, theme));
                lines[2].spans.push(Span::styled(
                    crate::text::one_line(profile.value()),
                    Style::default(),
                ));
                cursor_line = 1;
            }
            PathFocus::Profile => {
                lines[1].spans.push(Span::styled(
                    crate::text::one_line(executable.value()),
                    Style::default(),
                ));
                lines[2]
                    .spans
                    .extend(crate::ui::input_spans(profile, theme));
                cursor_line = 2;
            }
        }
    }
    (lines, cursor_line)
}

fn wrapped_text_rows_count(text: &str, width: usize) -> usize {
    if width == 0 {
        return text.split('\n').count().max(1);
    }
    Paragraph::new(Text::from(text.to_string()))
        .wrap(Wrap { trim: false })
        .line_count(width.min(u16::MAX as usize) as u16)
}

fn confirm_panel_text(app: &SetupApp, embedded: bool) -> String {
    let Mode::Confirm { previews, .. } = &app.mode else {
        return String::new();
    };
    let mut text = String::new();
    for entry in previews {
        text.push_str(&tr!(
            app.lang,
            Key::SetupConfirmHeading,
            entry.kind.label(),
            entry.preview.target.display(),
            entry.preview.block.trim_end()
        ));
    }
    if !embedded {
        text.push_str(tr!(app.lang, Key::SetupConfirmKeys));
    }
    text
}

fn loader_confirm_panel_text(app: &SetupApp, embedded: bool) -> String {
    let Mode::LoaderConfirm {
        kind, action, plan, ..
    } = &app.mode
    else {
        return String::new();
    };
    let target = plan
        .target
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| tr!(app.lang, Key::SetupLoaderActionTargetNone).to_string());
    let mut text = tr!(
        app.lang,
        Key::SetupLoaderActionHeading,
        kind.label(),
        loader_action_label(app.lang, *action),
        target,
        loader_block_state_label(app.lang, &plan.current),
        loader_block_change_label(app.lang, plan.block_change),
        loader_intent_label(app.lang, kind, plan.enabled_change),
        loader_backup_label(app.lang, plan)
    );
    if !plan.shared_with.is_empty() {
        let others = plan
            .shared_with
            .iter()
            .map(|other| other.label())
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&tr!(app.lang, Key::SetupLoaderActionShared, others));
    }
    text.push_str(tr!(app.lang, Key::SetupLoaderActionDataUntouched));
    text.push_str("\n\n");
    if !embedded {
        text.push_str(tr!(app.lang, Key::SetupLoaderActionConfirmKeys));
        text.push_str("\n\n");
    }
    if let Some(current) = &plan.current_block {
        if plan.action == LoaderAction::Uninstall || plan.block_change == LoaderBlockChange::Replace
        {
            text.push_str(&format!(
                "{}\n{}\n\n",
                tr!(app.lang, Key::SetupLoaderActionCurrentBlock),
                current.trim_end()
            ));
        }
    }
    if plan.action == LoaderAction::InstallRepair {
        if let Some(block) = &plan.block {
            text.push_str(&format!(
                "{}\n{}\n\n",
                tr!(app.lang, Key::SetupLoaderActionBlockTitle),
                block.trim_end()
            ));
        }
    }
    text
}

fn mode_scroll(app: &SetupApp) -> Option<u16> {
    match &app.mode {
        Mode::Confirm { scroll, .. } | Mode::LoaderConfirm { scroll, .. } => Some(*scroll),
        Mode::Result => Some(app.result_scroll),
        _ => None,
    }
}

fn panel_title_with_range(app: &SetupApp, base: &str) -> String {
    if app.scroll_metrics.max_scroll > 0 {
        if let Some(scroll) = mode_scroll(app) {
            let scroll = scroll.min(app.scroll_metrics.max_scroll) as usize;
            let first = (scroll + 1).min(app.scroll_metrics.rows);
            let last = (scroll + app.scroll_metrics.height).min(app.scroll_metrics.rows);
            return format!(
                "{}  {}",
                base,
                tr!(
                    app.lang,
                    Key::RowsRange,
                    first,
                    last,
                    app.scroll_metrics.rows
                )
            );
        }
    }
    base.to_string()
}

/// Computes wrapped-row bounds for the Confirm/LoaderConfirm panels and clamps
/// their scroll offsets. Called from the main TUI metrics pass (embedded) and
/// standalone render before drawing.
pub(crate) fn prepare_scroll_metrics(app: &mut SetupApp, area: Rect, embedded: bool) {
    let panel_height = if embedded {
        area.height.saturating_sub(2)
    } else {
        area.height.saturating_sub(6)
    };
    let inner_width = area.width.saturating_sub(2).max(1) as usize;
    let inner_height = panel_height.saturating_sub(2).max(1) as usize;
    let text = match &app.mode {
        Mode::Confirm { .. } => Some(confirm_panel_text(app, embedded)),
        Mode::LoaderConfirm { .. } => Some(loader_confirm_panel_text(app, embedded)),
        Mode::Result => Some(app.status.clone()),
        _ => None,
    };
    let Some(text) = text else {
        app.scroll_metrics = SetupScrollMetrics::default();
        return;
    };
    let rows = wrapped_text_rows_count(&text, inner_width);
    let max_scroll = rows.saturating_sub(inner_height).min(u16::MAX as usize) as u16;
    app.scroll_metrics = SetupScrollMetrics {
        height: inner_height,
        rows,
        max_scroll,
    };
    match &mut app.mode {
        Mode::Confirm { scroll, .. } | Mode::LoaderConfirm { scroll, .. } => {
            *scroll = (*scroll).min(max_scroll);
        }
        Mode::Result => {
            app.result_scroll = app.result_scroll.min(max_scroll);
        }
        _ => {}
    }
}

/// One list row's detail text. A shell whose profile target does not exist on
/// this OS (for example PowerShell 5.1 on Linux) is labeled as unavailable
/// whether or not an executable was detected (M-22).
fn shell_row_detail(
    language: Language,
    row: &ShellInstallation,
    plan: Option<&ShellSetupPlan>,
    loader: &str,
) -> String {
    if row.wsl {
        return tr!(language, Key::SetupWslRowDetail).to_string();
    }
    let unavailable =
        plan.is_some_and(|plan| plan.loader_status == shell_setup::LoaderStatus::Unavailable);
    let executable = || {
        row.executable
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| tr!(language, Key::SetupUnknownPath).to_string())
    };
    if unavailable {
        if row.detected {
            return format!(
                "{} [{}]",
                executable(),
                tr!(language, Key::SetupPlatformUnavailableRow)
            );
        }
        return tr!(language, Key::SetupPlatformUnavailableRow).to_string();
    }
    if row.detected {
        format!(
            "{} [{}]{}",
            executable(),
            loader,
            row.version
                .as_ref()
                .map(|version| tr!(language, Key::SetupVersionSuffix, version))
                .unwrap_or_default()
        )
    } else {
        tr!(language, Key::SetupNotFoundRow, loader).to_string()
    }
}

fn render_inner(frame: &mut Frame, area: Rect, app: &SetupApp, theme: Theme, embedded: bool) {
    let list_mode = matches!(app.mode, Mode::List);
    // Embedded: title + content only; the app footer carries the mode keys and
    // the setup status. Standalone list adds its own Keys and Status panels;
    // other standalone modes add just the Status panel.
    let mut constraints = vec![Constraint::Length(2), Constraint::Min(5)];
    if !embedded {
        if list_mode {
            constraints.push(Constraint::Length(4));
            constraints.push(Constraint::Length(4));
        } else {
            constraints.push(Constraint::Length(4));
        }
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    let title = match app.origin {
        SetupOrigin::FirstRun => tr!(app.lang, Key::SetupTitleFirstRun),
        SetupOrigin::Repair => tr!(app.lang, Key::SetupTitleRepair),
        SetupOrigin::Preflight => tr!(app.lang, Key::SetupTitlePreflight),
        SetupOrigin::Settings => tr!(app.lang, Key::SetupTitleSettings),
        SetupOrigin::Doctor => {
            if app.detecting {
                tr!(app.lang, Key::SetupTitleDoctorDetecting)
            } else {
                tr!(app.lang, Key::SetupTitleDoctor)
            }
        }
    };
    frame.render_widget(Paragraph::new(title).style(theme.title()), chunks[0]);

    if list_mode {
        let items = app
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let checked = app.checked.contains(&row.kind);
                let marker = if row.wsl {
                    "-"
                } else if checked {
                    "x"
                } else {
                    " "
                };
                let plan = app.plans.get(index).and_then(|plan| plan.as_ref());
                let loader = plan
                    .map(|plan| loader_status_label(app.lang, plan.loader_status.as_str()))
                    .unwrap_or("...");
                let detail = shell_row_detail(app.lang, row, plan, loader);
                let mut lines = vec![Line::from(format!(
                    "[{marker}] {:<16} {detail}",
                    row.kind.label()
                ))];
                // Put the target on its own line so a long executable/status
                // cannot push it off an 80-column frame.
                if !row.wsl {
                    if let Some(target) = plan.and_then(|plan| plan.loader_target.as_ref()) {
                        let width = (area.width as usize).saturating_sub(14).max(8);
                        lines.push(Line::from(tr!(
                            app.lang,
                            Key::SetupLoaderTarget,
                            crate::text::truncate_display(
                                &target.display().to_string(),
                                width,
                                theme.ascii
                            )
                        )));
                    }
                }
                ListItem::new(lines)
            })
            .collect::<Vec<_>>();
        let list_title = if app.rows.is_empty() {
            tr!(app.lang, Key::SetupShellsTitle).to_string()
        } else {
            let position = app.selected.min(app.rows.len() - 1) + 1;
            tr!(
                app.lang,
                Key::SetupListTitle,
                tr!(app.lang, Key::SetupShellsTitle),
                position,
                app.rows.len()
            )
        };
        let list = List::new(items)
            .block(styled_block(theme, &list_title))
            .highlight_style(theme.selected());
        let mut state = ListState::default();
        if !app.rows.is_empty() {
            state.select(Some(app.selected.min(app.rows.len() - 1)));
        }
        frame.render_stateful_widget(list, chunks[1], &mut state);
        if embedded {
            return;
        }
        let keys = keybar::render_groups(
            theme,
            &key_groups(app.origin, app.lang),
            chunks[2].width.saturating_sub(2) as usize,
            2,
        );
        frame.render_widget(
            Paragraph::new(ratatui::text::Text::from(keys))
                .block(styled_block(theme, tr!(app.lang, Key::SetupKeysTitle))),
            chunks[2],
        );
        frame.render_widget(status_widget(app, theme), chunks[3]);
        return;
    }

    let panel = match &app.mode {
        Mode::List => Paragraph::new(""),
        Mode::PathInput {
            kind,
            executable,
            profile,
            focus,
        } => {
            let (lines, _) =
                path_input_lines(app.lang, kind, executable, profile, focus, theme, embedded);
            Paragraph::new(Text::from(lines))
                .block(styled_block(theme, tr!(app.lang, Key::SetupPathsTitle)))
                .wrap(Wrap { trim: false })
                .style(Style::default())
        }
        Mode::NeedsPathChoice { kind } => Paragraph::new(tr!(
            app.lang,
            Key::SetupNeedsPathBody,
            kind.label(),
            kind.label()
        ))
        .block(styled_block(theme, tr!(app.lang, Key::SetupOptionsTitle)))
        .wrap(Wrap { trim: false }),
        Mode::Confirm { scroll, .. } => {
            let text = confirm_panel_text(app, embedded);
            let scroll = (*scroll).min(app.scroll_metrics.max_scroll);
            let title = panel_title_with_range(app, tr!(app.lang, Key::SetupPreviewTitle));
            Paragraph::new(text)
                .block(styled_block(theme, &title))
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0))
        }
        Mode::LoaderConfirm { scroll, .. } => {
            let text = loader_confirm_panel_text(app, embedded);
            let scroll = (*scroll).min(app.scroll_metrics.max_scroll);
            let title = panel_title_with_range(app, tr!(app.lang, Key::SetupLoaderActionTitle));
            Paragraph::new(text)
                .block(styled_block(theme, &title))
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0))
        }
        Mode::Result => {
            // Both embedded and standalone show the complete summary in the
            // body; the embedded footer carries only a short pointer so long
            // multi-shell summaries and Reload lines are never truncated.
            let scroll = app.result_scroll.min(app.scroll_metrics.max_scroll);
            let title = panel_title_with_range(app, tr!(app.lang, Key::SetupResultTitle));
            Paragraph::new(app.status.clone())
                .block(styled_block(theme, &title))
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0))
        }
    };
    frame.render_widget(panel, chunks[1]);
    if !embedded {
        frame.render_widget(status_widget(app, theme), chunks[2]);
    }
}

fn status_widget(app: &SetupApp, theme: Theme) -> Paragraph<'_> {
    let status = if app.mode == Mode::Result {
        if app.origin == SetupOrigin::Doctor {
            tr!(app.lang, Key::SetupResultDoctorFooter).to_string()
        } else if app.has_failures() {
            tr!(app.lang, Key::SetupResultFailureFooter).to_string()
        } else {
            tr!(app.lang, Key::SetupResultFooter).to_string()
        }
    } else {
        app.status.clone()
    };
    Paragraph::new(status)
        .block(styled_block(theme, tr!(app.lang, Key::SetupStatusTitle)))
        .wrap(Wrap { trim: true })
}

fn event_loop(
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
    app: &mut SetupApp,
) -> Result<String, AliasError> {
    loop {
        if app.dirty {
            terminal.draw(|frame| render(frame, app))?;
            app.dirty = false;
        }
        if app.quit {
            break;
        }
        if event::poll(Duration::from_millis(150))? {
            match event::read()? {
                Event::Key(key) => app.handle_key(key),
                Event::Paste(text) => {
                    app.handle_paste(&text);
                }
                Event::Resize(columns, rows) => {
                    // Re-evaluate the minimum-size gate immediately so a key
                    // arriving before the next draw already follows it.
                    app.too_small =
                        columns < crate::ui::MIN_WIDTH || rows < crate::ui::MIN_FRAME_HEIGHT;
                    app.dirty = true;
                }
                _ => {}
            }
        }
        app.poll_detection();
    }
    if app.summary.is_empty() {
        Ok(tr!(app.lang, Key::SetupDoctorNoChanges).to_string())
    } else {
        Ok(app.summary.join("\n"))
    }
}

/// Runs the interactive Shell integration screen and returns a plain summary
/// (including reload commands) for the CLI to print after the alternate screen
/// is restored.
pub fn run_shell_setup(config_dir: Option<PathBuf>) -> Result<String, AliasError> {
    let paths = AppPaths::discover(config_dir.as_deref());
    let language = crate::i18n::language_for_root(&paths.root);
    terminal::check_interactive(
        language,
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
    )?;
    let mut app = SetupApp::new(paths)?;
    terminal::install_panic_hook();
    let mut session = match TerminalSession::enter() {
        Ok(session) => session,
        Err(error) => {
            terminal::restore_panic_hook();
            return Err(AliasError::Io(error));
        }
    };
    let result = event_loop(session.terminal_mut(), &mut app);
    drop(session);
    terminal::restore_panic_hook();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_kinds_uses_selection_then_current_row() {
        // The UI behavior is stateful; this test documents the fallback rule
        // without opening a terminal.
        let app = SetupApp {
            paths: AppPaths {
                root: PathBuf::from("config"),
            },
            config: aliasmgr_core::config::AppConfig::default(),
            rows: vec![ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            }],
            plans: vec![None],
            checked: BTreeSet::new(),
            selected: 0,
            mode: Mode::List,
            detecting: false,
            receiver: None,
            pending_overrides: BTreeMap::new(),
            user_touched: BTreeSet::new(),
            apply_attempts: 0,
            apply_successes: 0,
            status: String::new(),
            summary: Vec::new(),
            quit: false,
            dirty: false,
            origin: SetupOrigin::Doctor,
            lang: Language::En,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        assert_eq!(app.apply_kinds(), vec![ShellKind::Bash]);
    }

    #[test]
    fn confirmed_apply_uses_pending_paths_for_a_needs_path_plan() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-shell-setup-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let config = aliasmgr_core::config::AppConfig::default();
        config.save(&paths).unwrap();
        let executable = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        let profile = root.join("bashrc");
        let plan = ShellSetupPlan {
            kind: ShellKind::Bash,
            detected: false,
            executable: None,
            source: detection::ShellDetectionSource::NotFound,
            wsl: false,
            enabled: false,
            loader_target: None,
            loader_status: shell_setup::LoaderStatus::Unavailable,
            action: SetupAction::NeedsPath,
        };
        let mut pending = BTreeMap::new();
        pending.insert(ShellKind::Bash, (Some(executable), Some(profile.clone())));
        let mut app = SetupApp {
            paths,
            config,
            rows: vec![ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            }],
            plans: vec![Some(plan)],
            checked: [ShellKind::Bash].into_iter().collect(),
            selected: 0,
            mode: Mode::Confirm {
                previews: vec![PreviewEntry {
                    kind: ShellKind::Bash,
                    preview: LoaderPreview {
                        target: profile.clone(),
                        powershell: false,
                        block: String::new(),
                    },
                }],
                scroll: 0,
            },
            detecting: false,
            receiver: None,
            pending_overrides: pending,
            user_touched: [ShellKind::Bash].into_iter().collect(),
            apply_attempts: 0,
            apply_successes: 0,
            status: String::new(),
            summary: Vec::new(),
            quit: false,
            dirty: false,
            origin: SetupOrigin::Doctor,
            lang: Language::En,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        app.apply_confirmed();
        let summary = app.summary.join("\n");
        assert!(summary.contains("Bash: enabled"), "{summary}");
        assert!(!summary.contains("path is still required"), "{summary}");
        let config = app.paths.load_config().unwrap();
        assert_eq!(config.shells.enabled, vec!["bash"]);
        assert!(profile.exists(), "loader profile must be written");
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn confirm_previews_exactly_the_checked_set_not_only_the_cursor_row() {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-shell-setup-ui-set-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let paths = AppPaths { root: root.clone() };
        let ps5_profile = root.join("ps5-profile.ps1");
        let ps7_profile = root.join("ps7-profile.ps1");
        let bash_profile = root.join("bashrc");
        let ps5_exe = root.join(if cfg!(windows) {
            "powershell.exe"
        } else {
            "powershell"
        });
        let ps7_exe = root.join(if cfg!(windows) { "pwsh.exe" } else { "pwsh" });
        std::fs::write(&ps5_exe, b"").unwrap();
        std::fs::write(&ps7_exe, b"").unwrap();
        crate::test_support::mark_executable(&ps5_exe);
        crate::test_support::mark_executable(&ps7_exe);
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.powershell5_profile_path = Some(ps5_profile.clone());
        config.shells.powershell7_profile_path = Some(ps7_profile.clone());
        config.shells.bash_rc_path = Some(bash_profile.clone());
        config
            .shells
            .executables
            .insert("powershell5".into(), ps5_exe.clone());
        config
            .shells
            .executables
            .insert("powershell7".into(), ps7_exe.clone());
        config.save(&paths).unwrap();

        let make_plan = |kind: ShellKind, executable: PathBuf, profile: PathBuf| ShellSetupPlan {
            kind,
            detected: true,
            executable: Some(executable),
            source: detection::ShellDetectionSource::Manual,
            wsl: false,
            enabled: false,
            loader_target: Some(profile),
            loader_status: shell_setup::LoaderStatus::Missing,
            action: SetupAction::InstallLoader,
        };
        let rows = vec![
            ShellInstallation {
                kind: ShellKind::PowerShell5,
                executable: Some(ps5_exe.clone()),
                detected: true,
                source: detection::ShellDetectionSource::Manual,
                version: None,
                wsl: false,
            },
            ShellInstallation {
                kind: ShellKind::PowerShell7,
                executable: Some(ps7_exe.clone()),
                detected: true,
                source: detection::ShellDetectionSource::Manual,
                version: None,
                wsl: false,
            },
            ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            },
        ];
        let plans = vec![
            Some(make_plan(
                ShellKind::PowerShell5,
                ps5_exe,
                ps5_profile.clone(),
            )),
            Some(make_plan(
                ShellKind::PowerShell7,
                ps7_exe,
                ps7_profile.clone(),
            )),
            Some(make_plan(
                ShellKind::Bash,
                root.join("missing-bash"),
                bash_profile.clone(),
            )),
        ];
        let mut app = SetupApp {
            paths,
            config,
            rows,
            plans,
            checked: [ShellKind::PowerShell5, ShellKind::PowerShell7]
                .into_iter()
                .collect(),
            // Cursor is on the unchecked Bash row; Enter must still preview and
            // apply only the checked PowerShell shells.
            selected: 2,
            mode: Mode::List,
            detecting: false,
            receiver: None,
            pending_overrides: BTreeMap::new(),
            user_touched: [ShellKind::PowerShell5, ShellKind::PowerShell7]
                .into_iter()
                .collect(),
            apply_attempts: 0,
            apply_successes: 0,
            status: String::new(),
            summary: Vec::new(),
            quit: false,
            dirty: false,
            origin: SetupOrigin::Doctor,
            lang: Language::En,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        app.confirm_ready_row();
        let preview_kinds = match &app.mode {
            Mode::Confirm { previews, .. } => previews
                .iter()
                .map(|entry| entry.kind.clone())
                .collect::<Vec<_>>(),
            other => panic!("expected confirm, got {other:?}"),
        };
        assert_eq!(
            preview_kinds,
            vec![ShellKind::PowerShell5, ShellKind::PowerShell7]
        );
        app.apply_confirmed();
        let summary = app.summary.join("\n");
        assert!(summary.contains("PowerShell 5.1: enabled"), "{summary}");
        assert!(summary.contains("PowerShell 7: enabled"), "{summary}");
        assert!(!summary.contains("Bash: enabled"), "{summary}");
        let config = app.paths.load_config().unwrap();
        assert_eq!(config.shells.enabled, vec!["powershell5", "powershell7"]);
        assert!(ps5_profile.exists());
        assert!(ps7_profile.exists());
        assert!(!bash_profile.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wsl_row_enter_opens_manual_path_input_without_prefilling_the_launcher() {
        let plan = ShellSetupPlan {
            kind: ShellKind::Bash,
            detected: true,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            source: detection::ShellDetectionSource::Wsl,
            wsl: true,
            enabled: false,
            loader_target: None,
            loader_status: shell_setup::LoaderStatus::Unavailable,
            action: SetupAction::WslManual,
        };
        let mut app = SetupApp {
            paths: AppPaths {
                root: PathBuf::from("config"),
            },
            config: aliasmgr_core::config::AppConfig::default(),
            rows: vec![ShellInstallation {
                kind: ShellKind::Bash,
                executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
                detected: true,
                source: detection::ShellDetectionSource::Wsl,
                version: None,
                wsl: true,
            }],
            plans: vec![Some(plan)],
            checked: BTreeSet::new(),
            selected: 0,
            mode: Mode::List,
            detecting: false,
            receiver: None,
            pending_overrides: BTreeMap::new(),
            user_touched: BTreeSet::new(),
            apply_attempts: 0,
            apply_successes: 0,
            status: String::new(),
            summary: Vec::new(),
            quit: false,
            dirty: false,
            origin: SetupOrigin::Doctor,
            lang: Language::En,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        match app.mode {
            Mode::PathInput {
                executable, kind, ..
            } => {
                assert_eq!(kind, ShellKind::Bash);
                assert!(
                    executable.is_empty(),
                    "the WSL launcher must not be prefilled as the executable"
                );
            }
            other => panic!("expected path input, got {other:?}"),
        }
        assert!(app.status.contains("WSL launcher"), "{}", app.status);
    }

    #[test]
    fn confirm_refuses_a_checked_shell_that_still_needs_a_path() {
        let mut app = SetupApp {
            paths: AppPaths {
                root: PathBuf::from("config"),
            },
            config: aliasmgr_core::config::AppConfig::default(),
            rows: vec![ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            }],
            plans: vec![Some(ShellSetupPlan {
                kind: ShellKind::Bash,
                detected: false,
                executable: None,
                source: detection::ShellDetectionSource::NotFound,
                wsl: false,
                enabled: false,
                loader_target: None,
                loader_status: shell_setup::LoaderStatus::Unavailable,
                action: SetupAction::NeedsPath,
            })],
            checked: [ShellKind::Bash].into_iter().collect(),
            selected: 0,
            mode: Mode::List,
            detecting: false,
            receiver: None,
            pending_overrides: BTreeMap::new(),
            user_touched: [ShellKind::Bash].into_iter().collect(),
            apply_attempts: 0,
            apply_successes: 0,
            status: String::new(),
            summary: Vec::new(),
            quit: false,
            dirty: false,
            origin: SetupOrigin::Doctor,
            lang: Language::En,
            too_small: false,
            jobs_busy: false,
            scroll_metrics: SetupScrollMetrics::default(),
            result_scroll: 0,
        };
        app.confirm_ready_row();
        assert!(matches!(app.mode, Mode::List));
        assert!(app.status.contains("needs an executable"), "{}", app.status);
    }

    fn ui_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-shell-setup-ui-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn row(kind: ShellKind, executable: Option<PathBuf>) -> ShellInstallation {
        ShellInstallation {
            kind,
            detected: executable.is_some(),
            source: if executable.is_some() {
                detection::ShellDetectionSource::Manual
            } else {
                detection::ShellDetectionSource::NotFound
            },
            executable,
            version: None,
            wsl: false,
        }
    }

    fn bash_app(root: &Path, origin: SetupOrigin) -> SetupApp {
        let paths = AppPaths {
            root: root.to_path_buf(),
        };
        let executable = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config
            .shells
            .executables
            .insert("bash".into(), executable.clone());
        config.save(&paths).unwrap();
        let mut app = SetupApp::new_with_origin(paths, origin, &[]).unwrap();
        app.inject_rows_for_test(vec![
            row(ShellKind::Bash, Some(executable)),
            row(ShellKind::Zsh, None),
            row(ShellKind::PowerShell5, None),
            row(ShellKind::PowerShell7, None),
        ]);
        app
    }

    #[test]
    fn first_run_selects_previews_applies_and_persists_enablement_and_loader() {
        let root = ui_root("first-run");
        let mut app = bash_app(&root, SetupOrigin::FirstRun);
        assert!(app.checked.is_empty(), "detection alone must not pre-check");
        assert!(app.current_plan().unwrap().loader_status == shell_setup::LoaderStatus::Missing);
        app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(app.checked.contains(&ShellKind::Bash));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Confirm { .. }));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success());
        assert!(app.summary_text().contains("Bash: enabled"));
        let config = app.paths.load_config().unwrap();
        assert_eq!(config.shells.enabled, vec!["bash"]);
        let profile = root.join("bashrc");
        assert!(profile.exists(), "apply must install the loader");
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        // Isolated root only: the test profile is the temp file above.
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn first_run_skip_quits_without_changes_or_writes() {
        let root = ui_root("skip");
        let mut app = bash_app(&root, SetupOrigin::FirstRun);
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(app.is_quit());
        assert!(!app.has_success());
        assert!(!app.attempted_apply());
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn not_detected_enter_offers_three_options() {
        let root = ui_root("three-options");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        app.inject_rows_for_test(vec![
            row(ShellKind::Bash, None),
            row(ShellKind::Zsh, None),
            row(ShellKind::PowerShell5, None),
            row(ShellKind::PowerShell7, None),
        ]);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(
            app.mode,
            Mode::NeedsPathChoice {
                kind: ShellKind::Bash
            }
        ));
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
        assert!(app.status.contains("Install Bash"), "{}", app.status);
        assert!(matches!(app.mode, Mode::List));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE));
        assert!(app.status.contains("Cancelled"));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn manual_paths_reject_relative_and_missing_values_and_expand_tilde() {
        let root = ui_root("paths");
        let mut app = bash_app(&root, SetupOrigin::FirstRun);
        let executable = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });

        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: "relative/bash".into(),
            profile: TextInput::default(),
            focus: PathFocus::Executable,
        };
        app.finish_path_input();
        assert!(
            app.status.contains("Executable path must be absolute"),
            "{}",
            app.status
        );

        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: "~/definitely-missing-aliasmgr-bash".into(),
            profile: TextInput::default(),
            focus: PathFocus::Executable,
        };
        app.finish_path_input();
        assert!(
            app.status.contains("Executable not found"),
            "{}",
            app.status
        );
        assert!(
            !app.status.contains("must be absolute"),
            "tilde must expand before validation: {}",
            app.status
        );

        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: executable.display().to_string().into(),
            profile: "relative/profile".into(),
            focus: PathFocus::Profile,
        };
        app.finish_path_input();
        assert!(
            app.status.contains("Profile/RC path must be absolute"),
            "{}",
            app.status
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wsl_row_cannot_be_selected_and_enter_requests_a_native_path() {
        let root = ui_root("wsl-confirm");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        app.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(!app.checked.contains(&ShellKind::Bash));
        assert!(app.status.contains("WSL launcher"), "{}", app.status);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_origin_disable_persists_and_clear_previews_defaults_without_writing() {
        let root = ui_root("settings-origin");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        let (executable, profile) = app.pending_overrides.get(&ShellKind::Bash).unwrap();
        assert_eq!(
            executable.as_deref(),
            Some(Path::new(shell_setup::CLEAR_OVERRIDE))
        );
        assert_eq!(
            profile.as_deref(),
            Some(Path::new(shell_setup::CLEAR_OVERRIDE))
        );
        assert!(app.status.contains("platform defaults"), "{}", app.status);
        // Nothing is persisted until the previewed set is confirmed.
        assert!(app
            .paths
            .load_config()
            .unwrap()
            .shells
            .executables
            .contains_key("bash"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn manual_path_for_an_undetected_shell_reaches_preview_and_applies() {
        // Regression for the stale-plan loop: a fresh config, Zsh not found,
        // option 2 with a valid absolute executable/profile must reach Confirm.
        let root = ui_root("manual-confirm");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let executable = root.join(if cfg!(windows) { "zsh.exe" } else { "zsh" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        let profile = root.join("zshrc");
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        app.inject_rows_for_test(vec![
            row(ShellKind::Bash, None),
            row(ShellKind::Zsh, None),
            row(ShellKind::PowerShell5, None),
            row(ShellKind::PowerShell7, None),
        ]);
        app.selected = 1;
        app.mode = Mode::PathInput {
            kind: ShellKind::Zsh,
            executable: executable.display().to_string().into(),
            profile: profile.display().to_string().into(),
            focus: PathFocus::Profile,
        };
        app.finish_path_input();
        let Mode::Confirm { previews, .. } = &app.mode else {
            panic!(
                "valid manual path must reach preview, got {:?}: {}",
                app.mode, app.status
            );
        };
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].kind, ShellKind::Zsh);
        assert_eq!(previews[0].preview.target, profile);

        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success(), "{}", app.summary_text());
        let config = app.paths.load_config().unwrap();
        assert_eq!(config.shells.enabled, vec!["zsh"]);
        assert!(
            profile.exists(),
            "loader must be installed in the temp profile"
        );
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_disable_is_not_undone_by_a_loader_valid_rebuild_or_preview() {
        let root = ui_root("settings-disable");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        let mut config = app.paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&app.paths).unwrap();
        // Even with a valid loader block, a disabled shell must stay unchecked.
        aliasmgr_core::integration::install_loader(&app.paths, "bash").unwrap();
        app.rebuild_plans();
        assert!(app.checked.contains(&ShellKind::Bash));
        app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(!app.checked.contains(&ShellKind::Bash));
        assert!(app
            .plan_for(&ShellKind::Bash)
            .unwrap()
            .loader_status
            .is_installed());
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
        // Enter must not fall back to the cursor row and re-enable it.
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert!(
            app.status.contains("Select at least one shell"),
            "{}",
            app.status
        );
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn user_deselection_survives_rescans_and_default_rebuilds() {
        let root = ui_root("deselect");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        let mut config = app.paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&app.paths).unwrap();
        app.rebuild_plans();
        assert!(app.checked.contains(&ShellKind::Bash));
        app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(!app.checked.contains(&ShellKind::Bash));
        app.rebuild_plans();
        assert!(!app.checked.contains(&ShellKind::Bash));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rebuild_reloads_external_config_and_refreshes_loader_target() {
        let root = ui_root("external-reload");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        let new_profile = root.join("external-bashrc");
        let mut config = app.paths.load_config().unwrap();
        config.shells.bash_rc_path = Some(new_profile.clone());
        config.save(&app.paths).unwrap();
        app.rebuild_plans();
        assert_eq!(
            app.plan_for(&ShellKind::Bash)
                .unwrap()
                .loader_target
                .as_deref(),
            Some(new_profile.as_path())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn successful_apply_refreshes_rows_and_plans_for_the_editor_labels() {
        let root = ui_root("apply-refresh");
        let mut app = bash_app(&root, SetupOrigin::FirstRun);
        app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.has_success());
        let plan = app.plan_for(&ShellKind::Bash).unwrap();
        assert!(plan.detected);
        assert!(plan.loader_status.is_installed());
        assert!(app
            .installations()
            .iter()
            .find(|row| row.kind == ShellKind::Bash)
            .is_some_and(|row| row.detected));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_apply_is_not_reported_as_success_and_keeps_overrides_for_retry() {
        let root = ui_root("apply-failure");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let executable = root.join(if cfg!(windows) { "zsh.exe" } else { "zsh" });
        std::fs::write(&executable, b"").unwrap();
        crate::test_support::mark_executable(&executable);
        let profile = root.join("zshrc");
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        app.inject_rows_for_test(vec![row(ShellKind::Zsh, None)]);
        app.mode = Mode::PathInput {
            kind: ShellKind::Zsh,
            executable: executable.display().to_string().into(),
            profile: profile.display().to_string().into(),
            focus: PathFocus::Profile,
        };
        app.finish_path_input();
        assert!(matches!(app.mode, Mode::Confirm { .. }));
        // The executable disappears between preview and confirmation.
        std::fs::remove_file(&executable).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.attempted_apply());
        assert!(!app.has_success());
        assert!(app.has_failures());
        assert!(
            app.pending_overrides.contains_key(&ShellKind::Zsh),
            "failed overrides must remain for a retry"
        );
        assert!(
            app.summary_text().contains("not found"),
            "{}",
            app.summary_text()
        );
        // Any key returns to the list to retry, preserving the override.
        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert!(app.pending_overrides.contains_key(&ShellKind::Zsh));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wsl_row_native_path_reaches_confirm_and_applies_in_first_run() {
        let root = ui_root("wsl-first-run-native");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let native = root.join(if cfg!(windows) {
            "git-bash.exe"
        } else {
            "git-bash"
        });
        std::fs::write(&native, b"").unwrap();
        crate::test_support::mark_executable(&native);
        let profile = root.join("bashrc");
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        app.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: native.display().to_string().into(),
            profile: profile.display().to_string().into(),
            focus: PathFocus::Profile,
        };
        app.finish_path_input();
        let Mode::Confirm { previews, .. } = &app.mode else {
            panic!(
                "native WSL override must reach preview, got {:?}: {}",
                app.mode, app.status
            );
        };
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].preview.target, profile);
        assert!(
            !app.rows[0].wsl,
            "the overridden row must no longer be treated as WSL"
        );
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success(), "{}", app.summary_text());
        let config = app.paths.load_config().unwrap();
        assert_eq!(config.shells.enabled, vec!["bash"]);
        assert_eq!(
            config
                .shells
                .executables
                .get("bash")
                .map(|path| path.as_path()),
            Some(native.as_path())
        );
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(!app.rows[0].wsl);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wsl_row_native_path_reaches_confirm_and_applies_from_settings() {
        let root = ui_root("wsl-settings-native");
        let paths = AppPaths { root: root.clone() };
        let profile = root.join("bashrc");
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.enabled = vec!["bash".into()];
        config.shells.bash_rc_path = Some(profile.clone());
        config.save(&paths).unwrap();
        let native = root.join(if cfg!(windows) {
            "git-bash.exe"
        } else {
            "git-bash"
        });
        std::fs::write(&native, b"").unwrap();
        crate::test_support::mark_executable(&native);
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::Settings, &[]).unwrap();
        app.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        // A bare WSL launcher is never preselected, even though it is enabled.
        assert!(!app.checked.contains(&ShellKind::Bash));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: native.display().to_string().into(),
            profile: profile.display().to_string().into(),
            focus: PathFocus::Profile,
        };
        app.finish_path_input();
        assert!(
            matches!(app.mode, Mode::Confirm { .. }),
            "expected confirm, got {:?}: {}",
            app.mode,
            app.status
        );
        assert!(app.checked.contains(&ShellKind::Bash));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.has_success(), "{}", app.summary_text());
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        assert!(!app.rows[0].wsl);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn clear_overrides_refuses_wsl_rows() {
        let root = ui_root("wsl-clear");
        let paths = AppPaths { root: root.clone() };
        aliasmgr_core::config::AppConfig::default()
            .save(&paths)
            .unwrap();
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::Settings, &[]).unwrap();
        app.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        assert!(
            app.status.contains("WSL launcher rows cannot"),
            "{}",
            app.status
        );
        assert!(app.pending_overrides.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn zh_language_pack_localizes_detection_status_and_key_groups() {
        let root = ui_root("zh-pack");
        let paths = AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.runtime.language = "zh".into();
        config.save(&paths).unwrap();
        let mut app = SetupApp::new_with_origin(paths, SetupOrigin::FirstRun, &[]).unwrap();
        assert_eq!(app.lang, Language::Zh);
        assert!(app.status.contains("正在检测 Shell"), "{}", app.status);
        app.inject_rows_for_test(vec![
            row(ShellKind::Bash, None),
            row(ShellKind::Zsh, None),
            row(ShellKind::PowerShell5, None),
            row(ShellKind::PowerShell7, None),
        ]);

        let labels = |origin: SetupOrigin| -> Vec<String> {
            key_groups(origin, Language::Zh)
                .into_iter()
                .flat_map(|group| group.hints)
                .map(|hint| hint.label)
                .collect()
        };
        let first_run = labels(SetupOrigin::FirstRun);
        for expected in [
            "移动",
            "选择",
            "预览/应用",
            "路径",
            "默认值",
            "重新扫描",
            "跳过/返回",
        ] {
            assert!(
                first_run.iter().any(|label| label == expected),
                "missing {expected}: {first_run:?}"
            );
        }
        assert!(!first_run.iter().any(|label| label == "select"));
        let doctor = labels(SetupOrigin::Doctor);
        for expected in ["移动", "启用", "预览/应用", "重新扫描", "退出"] {
            assert!(
                doctor.iter().any(|label| label == expected),
                "missing {expected}: {doctor:?}"
            );
        }
        assert!(!doctor.iter().any(|label| {
            matches!(label.as_str(), "paths" | "defaults" | "disable" | "select")
        }));
        let settings = labels(SetupOrigin::Settings);
        assert!(settings.iter().any(|label| label == "禁用"));
        assert!(settings.iter().any(|label| label == "安装/修复"));
        assert!(settings.iter().any(|label| label == "移除加载器"));
        let english = key_groups(SetupOrigin::FirstRun, Language::En)
            .into_iter()
            .flat_map(|group| group.hints)
            .map(|hint| hint.label)
            .collect::<Vec<_>>();
        assert!(english.iter().any(|label| label == "preview/apply"));
        assert!(english.iter().any(|label| label == "select"));
        let english_settings = key_groups(SetupOrigin::Settings, Language::En)
            .into_iter()
            .flat_map(|group| group.hints)
            .map(|hint| hint.label)
            .collect::<Vec<_>>();
        assert!(english_settings
            .iter()
            .any(|label| label == "install/repair"));
        assert!(english_settings
            .iter()
            .any(|label| label == "remove loader"));
        let doctor_english = key_groups(SetupOrigin::Doctor, Language::En)
            .into_iter()
            .flat_map(|group| group.hints)
            .map(|hint| hint.label)
            .collect::<Vec<_>>();
        assert!(!doctor_english
            .iter()
            .any(|label| label.contains("install/repair") || label.contains("remove loader")));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    fn render_setup_string(app: &SetupApp, width: u16, height: u16, theme: Theme) -> String {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_in(frame, area, app, theme, false);
            })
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

    fn settings_bash_app(root: &Path) -> SetupApp {
        bash_app(root, SetupOrigin::Settings)
    }

    #[cfg(windows)]
    struct SystemRootGuard {
        previous: Option<std::ffi::OsString>,
    }

    #[cfg(windows)]
    impl SystemRootGuard {
        fn set(value: &Path) -> Self {
            let previous = std::env::var_os("SystemRoot");
            std::env::set_var("SystemRoot", value);
            Self { previous }
        }
    }

    #[cfg(windows)]
    impl Drop for SystemRootGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("SystemRoot", value),
                None => std::env::remove_var("SystemRoot"),
            }
        }
    }

    #[test]
    fn settings_install_repair_previews_requires_confirmation_and_applies() {
        let root = ui_root("settings-loader-install");
        let profile = root.join("bashrc");
        let mut app = settings_bash_app(&root);
        assert!(!profile.exists());
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());

        // i opens the impact confirm modal without writing anything.
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        let Mode::LoaderConfirm {
            kind, action, plan, ..
        } = &app.mode
        else {
            panic!(
                "expected loader confirm, got {:?}: {}",
                app.mode, app.status
            );
        };
        assert_eq!(kind, &ShellKind::Bash);
        assert_eq!(*action, LoaderAction::InstallRepair);
        assert_eq!(plan.current, LoaderBlockState::Missing);
        assert_eq!(plan.block_change, LoaderBlockChange::Write);
        assert_eq!(plan.enabled_change, Some(true));
        assert!(plan.blocked.is_none());
        assert!(!plan.backup.will_create);
        assert!(!profile.exists(), "preview must not write the profile");
        assert!(!app
            .paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(
            app.status.contains("Review the loader operation"),
            "{}",
            app.status
        );

        // n/Esc cancels without writing.
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert!(!profile.exists());
        assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
        assert_eq!(app.status, "Cancelled.");

        // y applies exactly the previewed action and refreshes plans.
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success());
        assert!(!app.has_failures());
        let summary = app.summary_text();
        assert!(summary.contains("loader written"), "{summary}");
        assert!(summary.contains("enabled"), "{summary}");
        assert!(summary.contains("Reload:"), "{summary}");
        assert!(profile.is_file());
        assert!(std::fs::read_to_string(&profile)
            .unwrap()
            .contains(aliasmgr_core::shells::common::START_MARKER));
        let config = app.paths.load_config().unwrap();
        assert!(config.shells.enabled.contains(&"bash".to_string()));
        assert!(app
            .plan_for(&ShellKind::Bash)
            .unwrap()
            .loader_status
            .is_installed());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_remove_loader_confirms_removes_block_disables_and_keeps_backup() {
        let root = ui_root("settings-loader-remove");
        let profile = root.join("bashrc");
        std::fs::write(&profile, "user content\n").unwrap();
        let mut app = settings_bash_app(&root);
        let mut config = app.paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&app.paths).unwrap();
        aliasmgr_core::integration::install_loader(&app.paths, "bash").unwrap();
        let installed = std::fs::read_to_string(&profile).unwrap();
        let backups_dir = root.join("backups").join("rc");
        let backups_before = std::fs::read_dir(&backups_dir).unwrap().count();
        app.rebuild_plans();

        // Esc cancels; the block, intent and backup set stay untouched.
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
        let Mode::LoaderConfirm { action, plan, .. } = &app.mode else {
            panic!("expected loader confirm, got {:?}", app.mode);
        };
        assert_eq!(*action, LoaderAction::Uninstall);
        assert_eq!(plan.block_change, LoaderBlockChange::Remove);
        assert_eq!(plan.enabled_change, Some(false));
        assert!(plan.backup.will_create);
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), installed);
        assert!(app
            .paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));

        // y removes only the marked block, disables and reports the backup.
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success());
        let summary = app.summary_text();
        assert!(summary.contains("loader removed"), "{summary}");
        assert!(summary.contains("disabled"), "{summary}");
        assert!(summary.contains("backup kept in"), "{summary}");
        assert!(
            !summary.contains("Reload:"),
            "uninstall must not show a reload line: {summary}"
        );
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "user content\n");
        let config = app.paths.load_config().unwrap();
        assert!(!config.shells.enabled.contains(&"bash".to_string()));
        assert!(!app
            .plan_for(&ShellKind::Bash)
            .unwrap()
            .loader_status
            .is_installed());
        let backups = root.join("backups").join("rc");
        assert_eq!(
            std::fs::read_dir(&backups).unwrap().count(),
            backups_before + 1
        );

        // Second uninstall on a missing block is a no-op for the profile and
        // keeps enabled intent disabled.
        let mut app = settings_bash_app(&root);
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success());
        let summary = app.summary_text();
        assert!(summary.contains("loader unchanged"), "{summary}");
        assert!(summary.contains("disabled (unchanged)"), "{summary}");
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "user content\n");
        assert_eq!(
            std::fs::read_dir(&backups).unwrap().count(),
            backups_before + 1
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_repair_replaces_a_stale_relocated_block_and_keeps_backup() {
        let root = ui_root("settings-loader-repair");
        let profile = root.join("bashrc");
        let mut app = settings_bash_app(&root);
        let expected = shell_setup::preview_loader(
            &app.paths.load_config().unwrap(),
            &app.paths,
            &ShellKind::Bash,
            None,
            None,
        )
        .unwrap()
        .unwrap()
        .block;
        std::fs::write(&profile, format!("before\n{expected}after\n")).unwrap();
        app.rebuild_plans();

        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        let Mode::LoaderConfirm { plan, .. } = &app.mode else {
            panic!("expected loader confirm, got {:?}", app.mode);
        };
        assert_eq!(plan.current, LoaderBlockState::Stale);
        assert_eq!(plan.block_change, LoaderBlockChange::Replace);
        assert!(plan.backup.will_create);
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(app.has_success());
        let summary = app.summary_text();
        assert!(summary.contains("loader replaced"), "{summary}");
        assert!(summary.contains("backup kept in"), "{summary}");
        let content = std::fs::read_to_string(&profile).unwrap();
        assert!(content.starts_with("before\nafter\n"));
        assert!(content
            .trim_end()
            .ends_with(aliasmgr_core::shells::common::END_MARKER));
        assert_eq!(
            content
                .matches(aliasmgr_core::shells::common::START_MARKER)
                .count(),
            1
        );
        assert_eq!(
            std::fs::read_dir(root.join("backups").join("rc"))
                .unwrap()
                .count(),
            1
        );
        assert!(app
            .paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_loader_actions_use_fresh_plan_refuse_wsl_and_unsafe_profiles_without_writing() {
        let root = ui_root("settings-loader-blocked");
        let mut app = settings_bash_app(&root);
        // Cached WSL row is stale: the persisted config points at a native fake
        // executable, so fresh planning must ignore the cached row.
        app.inject_rows_for_test(vec![ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        let Mode::LoaderConfirm { plan, .. } = &app.mode else {
            panic!(
                "fresh plan should use persisted native config, got {:?}: {}",
                app.mode, app.status
            );
        };
        assert!(!plan.wsl);
        assert!(plan.blocked.is_none());
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert!(!root.join("bashrc").exists());

        // WSL refusal is exercised with a fake SystemRoot so it can never
        // silently skip on a host without System32\bash.exe.
        #[cfg(windows)]
        {
            let system_root = root.join("FakeSystemRoot");
            std::fs::create_dir_all(system_root.join("System32")).unwrap();
            let launcher = system_root.join("System32").join("bash.exe");
            std::fs::write(&launcher, b"fake wsl launcher\n").unwrap();
            let env = SystemRootGuard::set(&system_root);
            let mut config = app.paths.load_config().unwrap();
            config.shells.executables.insert("bash".into(), launcher);
            config.save(&app.paths).unwrap();
            for key in ['i', 'u'] {
                app.mode = Mode::List;
                app.handle_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
                assert!(matches!(app.mode, Mode::List), "key {key}");
                assert!(app.status.contains("WSL"), "{}", app.status);
                assert!(!root.join("bashrc").exists());
                assert!(app.paths.load_config().unwrap().shells.enabled.is_empty());
            }
            drop(env);
        }

        // Unsafe markers: both actions refuse before opening a modal.
        let profile = root.join("bashrc");
        std::fs::write(
            &profile,
            format!("user\n{}\n", aliasmgr_core::shells::common::START_MARKER),
        )
        .unwrap();
        let mut app = settings_bash_app(&root);
        let mut config = app.paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&app.paths).unwrap();
        app.rebuild_plans();
        for key in ['i', 'u'] {
            app.mode = Mode::List;
            app.handle_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
            assert!(matches!(app.mode, Mode::List), "key {key}");
            assert!(app.status.contains("markers"), "{}", app.status);
            assert!(app
                .paths
                .load_config()
                .unwrap()
                .shells
                .enabled
                .contains(&"bash".to_string()));
        }

        // Repeat keys are ignored outside the Settings origin.
        let first_run_root = ui_root("settings-loader-doctor");
        let mut first_run = bash_app(&first_run_root, SetupOrigin::FirstRun);
        for key in ['i', 'u'] {
            first_run.handle_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
            assert!(matches!(first_run.mode, Mode::List));
        }
        assert!(!first_run_root.join("bashrc").exists());
        let _ = std::fs::remove_dir_all(first_run_root);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_loader_action_failure_reports_error_and_leaves_intent_unchanged() {
        let root = ui_root("settings-loader-failure");
        let profile = root.join("bashrc");
        let mut app = settings_bash_app(&root);
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::LoaderConfirm { .. }));
        // The target becomes a directory between confirmation and apply, so
        // the profile write fails.
        std::fs::create_dir_all(&profile).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));
        assert!(!app.has_success(), "{}", app.summary_text());
        assert!(app.has_failures());
        assert!(!app
            .paths
            .load_config()
            .unwrap()
            .shells
            .enabled
            .contains(&"bash".to_string()));
        assert!(profile.is_dir());
        let summary = app.summary_text();
        assert!(summary.contains("Bash:"), "{summary}");
        // Any key returns to the list for a retry; nothing claims success.
        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));
        assert!(app.status.contains("Some shells failed"), "{}", app.status);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn loader_confirm_modal_renders_impact_in_english_chinese_shared_and_ascii() {
        let root = ui_root("settings-loader-render");
        let mut app = settings_bash_app(&root);
        let mut config = app.paths.load_config().unwrap();
        config.shells.zsh_rc_path = Some(root.join("bashrc"));
        config.backups.rc_keep = 4;
        config.save(&app.paths).unwrap();
        std::fs::write(root.join("bashrc"), "user content\n").unwrap();
        app.rebuild_plans();
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::LoaderConfirm { .. }));
        let text = render_setup_string(&app, 100, 40, Theme::mono());
        for expected in [
            "Loader operation",
            "Bash — install/repair loader",
            "Target:",
            "missing (no managed block)",
            "write the marked loader block",
            "enable Bash after the loader is written",
            "retain 4",
            "Shared profile: also used by Zsh",
            "# >>> Alias Manager >>>",
            "alias database, generated files and target files are not deleted",
            "y = confirm   n/Esc = cancel",
        ] {
            assert!(
                text.contains(expected),
                "missing {expected:?} in rendered modal:\n{text}"
            );
        }
        // ASCII/no-color and the 80x24 minimum still render the title and
        // target without panicking.
        let ascii = render_setup_string(&app, 80, 24, Theme::ascii_only());
        assert!(ascii.contains("Loader operation"), "{ascii}");
        assert!(ascii.contains("Bash - install/repair loader"), "{ascii}");
        assert!(ascii.contains("Target:"), "{ascii}");
        assert!(
            !ascii.contains('\u{2014}') && !ascii.contains('\u{2013}'),
            "ascii mode must not emit typographic dashes: {ascii}"
        );

        // Chinese language pack localizes the same modal.
        let zh_root = ui_root("settings-loader-render-zh");
        let mut zh_config = aliasmgr_core::config::AppConfig::default();
        zh_config.runtime.language = "zh".into();
        zh_config.shells.bash_rc_path = Some(zh_root.join("bashrc"));
        let zh_executable = zh_root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&zh_executable, b"").unwrap();
        crate::test_support::mark_executable(&zh_executable);
        zh_config
            .shells
            .executables
            .insert("bash".into(), zh_executable.clone());
        let zh_paths = AppPaths {
            root: zh_root.clone(),
        };
        zh_config.save(&zh_paths).unwrap();
        let mut zh_app = SetupApp::new_with_origin(zh_paths, SetupOrigin::Settings, &[]).unwrap();
        assert_eq!(zh_app.lang, Language::Zh);
        zh_app.inject_rows_for_test(vec![row(ShellKind::Bash, Some(zh_executable))]);
        zh_app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        let zh_text = render_setup_string(&zh_app, 100, 30, Theme::mono());
        for expected in [
            "加载器操作",
            "Bash — 安装/修复加载器",
            "目标：",
            "缺失（没有受管区块）",
            "写入带标记的加载块",
            "写入加载器后启用 Bash",
            "别名数据库",
            "y = 确认",
        ] {
            assert!(
                zh_text.contains(expected),
                "missing {expected:?} in zh modal:\n{zh_text}"
            );
        }
        let _ = std::fs::remove_dir_all(zh_root);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn key_groups_track_path_choice_confirm_loader_and_result_modes() {
        let root = ui_root("mode-key-groups");
        let mut app = settings_bash_app(&root);
        let labels = |app: &SetupApp| -> Vec<String> {
            app.key_groups_for_mode()
                .into_iter()
                .flat_map(|group| group.hints)
                .map(|hint| hint.label)
                .collect()
        };

        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::LoaderConfirm { .. }));
        let loader = labels(&app);
        assert!(loader.iter().any(|l| l == "apply"), "{loader:?}");
        assert!(loader.iter().any(|l| l == "scroll"), "{loader:?}");
        assert!(loader.iter().any(|l| l == "cancel"), "{loader:?}");

        app.set_confirm_mode_for_test();
        let confirm = labels(&app);
        assert!(confirm.iter().any(|l| l == "apply"), "{confirm:?}");
        assert!(confirm.iter().any(|l| l == "scroll"), "{confirm:?}");
        assert!(confirm.iter().any(|l| l == "cancel"), "{confirm:?}");

        app.set_needs_path_choice_for_test(ShellKind::Bash);
        let choice = labels(&app);
        assert!(
            choice.iter().any(|l| l == "install instructions"),
            "{choice:?}"
        );
        assert!(choice.iter().any(|l| l == "enter paths"), "{choice:?}");
        assert!(choice.iter().any(|l| l == "cancel"), "{choice:?}");

        app.mode = Mode::List;
        app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        let path = labels(&app);
        assert!(path.iter().any(|l| l == "switch field"), "{path:?}");
        assert!(path.iter().any(|l| l == "next/confirm"), "{path:?}");
        assert!(path.iter().any(|l| l == "cancel"), "{path:?}");

        app.set_result_mode_for_test();
        let result = labels(&app);
        assert!(result.iter().any(|l| l == "continue"), "{result:?}");
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn path_input_edits_with_cursor_movement_delete_and_paste() {
        let root = ui_root("path-edit");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: TextInput::new("ab"),
            profile: TextInput::new("profile"),
            focus: PathFocus::Executable,
        };
        let press = |app: &mut SetupApp, code: KeyCode, mods: KeyModifiers| {
            app.handle_key(KeyEvent::new(code, mods));
        };
        // Left + insert in the middle, Home/End, Delete, then Backspace.
        press(&mut app, KeyCode::Left, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('X'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Home, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('>'), KeyModifiers::NONE);
        press(&mut app, KeyCode::End, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('!'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Left, KeyModifiers::NONE);
        press(&mut app, KeyCode::Delete, KeyModifiers::NONE);
        let (executable, profile, focus) = app.path_input_values_for_test().unwrap();
        assert_eq!(executable, ">aXb");
        assert_eq!(profile, "profile");
        assert!(!focus, "executable focused");

        // Tab switches focus; paste keeps newlines as spaces and never Enter.
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert!(app.handle_paste("C:\\Tools\nbash.exe"));
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        // AltGr/Ctrl+Alt printable characters insert; Ctrl+W deletes a word.
        press(
            &mut app,
            KeyCode::Char('@'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        let (_, profile, focus) = app.path_input_values_for_test().unwrap();
        assert!(focus);
        assert_eq!(profile, "profileC:\\Tools bash.exe@");
        press(&mut app, KeyCode::Char('w'), KeyModifiers::CONTROL);
        let (_, profile, _) = app.path_input_values_for_test().unwrap();
        assert_eq!(profile, "profileC:\\Tools ");
        // Up/Down switch fields; Enter on executable focuses profile only.
        press(&mut app, KeyCode::Up, KeyModifiers::NONE);
        let (_, _, focus) = app.path_input_values_for_test().unwrap();
        assert!(!focus);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let (_, _, focus) = app.path_input_values_for_test().unwrap();
        assert!(focus, "Enter on executable moves to the profile field");
        assert!(matches!(app.mode, Mode::PathInput { .. }));
        // Esc returns to the list without writing anything.
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(matches!(app.mode, Mode::List));
        let _ = std::fs::remove_dir_all(root);
    }
    fn standalone_reversed_cells(app: &SetupApp, width: u16, height: u16) -> Vec<(u16, u16)> {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                render_in(frame, frame.area(), app, Theme::mono(), false);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut cells = Vec::new();
        for y in 0..height {
            for x in 0..width {
                if buffer[(x, y)]
                    .modifier
                    .contains(ratatui::style::Modifier::REVERSED)
                {
                    cells.push((x, y));
                }
            }
        }
        cells
    }

    #[test]
    fn standalone_path_input_cursor_keys_mark_dirty_and_move_the_reverse_cursor() {
        let root = ui_root("path-cursor-dirty");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        app.mode = Mode::PathInput {
            kind: ShellKind::Bash,
            executable: TextInput::new("abc"),
            profile: TextInput::new(""),
            focus: PathFocus::Executable,
        };
        app.dirty = false;
        let before = standalone_reversed_cells(&app, 80, 24);
        assert_eq!(
            before.len(),
            1,
            "only the focused path field may draw a reverse cursor: {before:?}"
        );
        let executable_row = before[0].1;
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert!(
            app.dirty,
            "cursor movement must request a redraw in standalone mode"
        );
        let after = standalone_reversed_cells(&app, 80, 24);
        assert_eq!(after.len(), 1, "{after:?}");
        assert_ne!(before, after, "reverse cursor must move left");
        assert_eq!(after[0].0 + 1, before[0].0);
        for code in [KeyCode::Home, KeyCode::End, KeyCode::Right] {
            app.dirty = false;
            app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            assert!(app.dirty, "{code:?} must mark dirty in standalone mode");
        }
        // Tab switches to the profile field; the cursor moves to its row and
        // the executable field no longer renders a reverse block.
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let profile = standalone_reversed_cells(&app, 80, 24);
        assert_eq!(profile.len(), 1, "{profile:?}");
        assert_ne!(profile[0].1, executable_row);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn standalone_filters_key_kinds_and_shows_the_shared_too_small_guard() {
        let root = ui_root("standalone-guard");
        let mut app = bash_app(&root, SetupOrigin::Settings);
        app.inject_rows_for_test(vec![
            row(ShellKind::Bash, Some(root.join("bash"))),
            row(ShellKind::Zsh, Some(root.join("zsh"))),
        ]);
        app.selected = 0;

        // Release events never move the list or mark it dirty; Repeat acts
        // like Press, matching the main TUI and shared text inputs.
        let mut release = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        release.kind = crossterm::event::KeyEventKind::Release;
        app.dirty = false;
        app.handle_key(release);
        assert_eq!(app.selected, 0, "Release must not move the list");
        assert!(!app.dirty);
        let mut repeat = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        repeat.kind = crossterm::event::KeyEventKind::Repeat;
        app.handle_key(repeat);
        assert_eq!(app.selected, 1, "Repeat acts like Press");

        // Path input ignores Release characters and accepts Repeat ones.
        app.set_path_input_for_test(ShellKind::Bash);
        let mut release_char = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        release_char.kind = crossterm::event::KeyEventKind::Release;
        app.handle_key(release_char);
        let mut repeat_char = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE);
        repeat_char.kind = crossterm::event::KeyEventKind::Repeat;
        app.handle_key(repeat_char);
        assert_eq!(
            app.path_input_values_for_test().unwrap().0,
            "b",
            "only Press/Repeat edit the path field"
        );

        let render_frame = |app: &mut SetupApp, width: u16, height: u16| -> String {
            let backend = ratatui::backend::TestBackend::new(width, height);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal.draw(|frame| render(frame, app)).unwrap();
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
        };

        // Below 80x24 the standalone screen shows the same guard copy as the
        // main TUI and accepts only q / Ctrl+C.
        let small = render_frame(&mut app, 40, 15);
        assert!(app.too_small, "{small}");
        assert!(small.contains("Terminal too small"), "{small}");
        assert!(small.contains("40x15"), "{small}");
        assert!(small.contains("80x24"), "{small}");
        assert!(!small.contains("Keys"), "{small}");
        assert!(!small.contains("Status"), "{small}");
        app.quit = false;
        app.set_path_input_for_test(ShellKind::Bash);
        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(
            app.path_input_values_for_test().unwrap().0,
            "",
            "too-small ignores text keys"
        );
        assert!(!app.handle_paste("pasted"));
        assert_eq!(app.path_input_values_for_test().unwrap().0, "");
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(app.quit, "q still exits while too small");

        // Growing back restores the standalone Keys/Status panels and input.
        app.quit = false;
        app.mode = Mode::List;
        let normal = render_frame(&mut app, 80, 24);
        assert!(!app.too_small, "{normal}");
        assert!(normal.contains("Keys"), "{normal}");
        assert!(normal.contains("Status"), "{normal}");
        app.selected = 0;
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.selected, 1, "normal size handles keys again");

        // Ctrl+C also quits while too small.
        let _ = render_frame(&mut app, 40, 15);
        assert!(app.too_small);
        app.quit = false;
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.quit);

        // Localized guard copy reuses the shared zh too-small strings.
        app.quit = false;
        app.lang = Language::Zh;
        let zh_small = render_frame(&mut app, 40, 15);
        assert!(zh_small.contains("终端窗口过小"), "{zh_small}");
        assert!(zh_small.contains("40x15"), "{zh_small}");
        assert!(zh_small.contains("80x24"), "{zh_small}");

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn setup_writes_are_refused_while_a_background_job_runs() {
        let root = ui_root("busy-guard");
        let mut app = settings_bash_app(&root);

        // Loader preview confirmation.
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::LoaderConfirm { .. }));
        app.set_jobs_busy(true);
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(
            matches!(app.mode, Mode::LoaderConfirm { .. }),
            "loader apply must wait for the running job"
        );
        assert!(app.status.contains("background job"), "{}", app.status);
        assert!(!root.join("bashrc").exists());
        app.set_jobs_busy(false);
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::List));

        // Confirm preview apply.
        app.set_confirm_mode_for_test();
        app.set_jobs_busy(true);
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Confirm { .. }));
        assert!(app.status.contains("background job"), "{}", app.status);
        app.set_jobs_busy(false);
        app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Result));

        // Settings disable writes config immediately; busy blocks it.
        app.mode = Mode::List;
        let config_before = std::fs::read(app.paths.config_file()).unwrap();
        app.set_jobs_busy(true);
        app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(
            std::fs::read(app.paths.config_file()).unwrap(),
            config_before,
            "disable must not write while a job runs"
        );
        assert!(app.status.contains("background job"), "{}", app.status);
        let _ = std::fs::remove_dir_all(root);
    }

    fn render_setup_string_embedded(
        app: &SetupApp,
        width: u16,
        height: u16,
        theme: Theme,
    ) -> String {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_in(frame, area, app, theme, true);
            })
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
    fn embedded_setup_body_omits_duplicate_key_hints_and_result_summary() {
        let root = ui_root("embedded-body");
        let mut app = settings_bash_app(&root);

        // Confirm panel: standalone keeps the inline key sentence, embedded
        // relies on the App footer.
        app.set_confirm_mode_for_test();
        let standalone = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(standalone.contains("apply this exact set"), "{standalone}");
        let embedded = render_setup_string_embedded(&app, 80, 24, Theme::mono());
        assert!(!embedded.contains("apply this exact set"), "{embedded}");
        assert!(!embedded.contains("Up/Down scroll"), "{embedded}");
        assert!(embedded.contains("Preview"), "{embedded}");

        // PathInput: the inline "Tab switches fields ... Esc cancels" sentence
        // is only for standalone.
        app.set_path_input_for_test(ShellKind::Bash);
        let standalone = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(standalone.contains("Tab switches fields"), "{standalone}");
        assert!(standalone.contains("Esc cancels"), "{standalone}");
        let embedded = render_setup_string_embedded(&app, 80, 24, Theme::mono());
        assert!(!embedded.contains("Tab switches fields"), "{embedded}");
        assert!(!embedded.contains("Esc cancels"), "{embedded}");
        assert!(embedded.contains("Executable:"), "{embedded}");
        assert!(embedded.contains("Profile/RC:"), "{embedded}");

        // Loader confirm: key sentence removed embedded, consequence kept.
        app.mode = Mode::List;
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::LoaderConfirm { .. }));
        let standalone = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(standalone.contains("y = confirm"), "{standalone}");
        let embedded = render_setup_string_embedded(&app, 80, 24, Theme::mono());
        assert!(!embedded.contains("y = confirm"), "{embedded}");
        assert!(!embedded.contains("Up/Down scroll"), "{embedded}");
        assert!(embedded.contains("not deleted"), "{embedded}");

        // Result: both embedded and standalone keep the full summary in the
        // body (the embedded footer shows only a short pointer), exactly once
        // in this direct render.
        app.set_failure_result_for_test();
        let standalone = render_setup_string(&app, 80, 24, Theme::mono());
        assert_eq!(standalone.matches("Some shells failed").count(), 1);
        let embedded = render_setup_string_embedded(&app, 80, 24, Theme::mono());
        assert_eq!(embedded.matches("Some shells failed").count(), 1);
        assert!(embedded.contains("Result"), "{embedded}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_setup_result_footer_retries_or_closes_and_success_continues() {
        let root = ui_root("failed-result-footer");
        let mut app = settings_bash_app(&root);
        app.set_failure_result_for_test();
        let labels = |app: &SetupApp| -> Vec<String> {
            app.key_groups_for_mode()
                .into_iter()
                .flat_map(|group| group.hints)
                .map(|hint| hint.label)
                .collect()
        };
        let failed = labels(&app);
        assert!(failed.iter().any(|label| label == "retry"), "{failed:?}");
        assert!(failed.iter().any(|label| label == "close"), "{failed:?}");
        assert!(
            !failed.iter().any(|label| label == "continue"),
            "{failed:?}"
        );
        let rendered = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(rendered.contains("Enter retries"), "{rendered}");
        assert!(rendered.contains("q/Esc closes"), "{rendered}");
        assert!(rendered.contains("PgUp/PgDn/Home/End scroll"), "{rendered}");
        app.quit = false;
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(app.quit);

        app.quit = false;
        app.apply_attempts = 1;
        app.apply_successes = 1;
        app.mode = Mode::Result;
        let succeeded = labels(&app);
        assert!(
            succeeded.iter().any(|label| label == "continue"),
            "{succeeded:?}"
        );
        assert!(
            !succeeded.iter().any(|label| label == "retry"),
            "{succeeded:?}"
        );
        let rendered = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(rendered.contains("Enter/Esc returns"), "{rendered}");
        assert!(
            succeeded.iter().any(|label| label == "msg"),
            "{succeeded:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn confirm_and_loader_confirm_scroll_bounds_and_ranges_are_clamped() {
        let root = ui_root("panel-scroll");
        let mut app = settings_bash_app(&root);
        app.mode = Mode::Confirm {
            previews: (0..12)
                .map(|index| PreviewEntry {
                    kind: ShellKind::Bash,
                    preview: LoaderPreview {
                        target: PathBuf::from(format!("/tmp/target-{index}")),
                        powershell: false,
                        block: format!("block line {index}\n").repeat(8),
                    },
                })
                .collect(),
            scroll: 0,
        };
        prepare_scroll_metrics(&mut app, Rect::new(0, 0, 80, 24), false);
        let metrics = app.scroll_metrics;
        assert!(metrics.max_scroll > 0, "{metrics:?}");
        assert!(metrics.rows > metrics.height, "{metrics:?}");

        let press = |app: &mut SetupApp, code: KeyCode| {
            app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
        };
        let scroll = |app: &SetupApp| match app.mode {
            Mode::Confirm { scroll, .. } => scroll,
            _ => panic!("confirm mode"),
        };
        press(&mut app, KeyCode::Home);
        assert_eq!(scroll(&app), 0);
        press(&mut app, KeyCode::PageDown);
        assert_eq!(scroll(&app), metrics.height as u16);
        press(&mut app, KeyCode::End);
        assert_eq!(scroll(&app), metrics.max_scroll);
        press(&mut app, KeyCode::Down);
        assert_eq!(scroll(&app), metrics.max_scroll, "Down must clamp at end");
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(scroll(&app), metrics.max_scroll);
        press(&mut app, KeyCode::PageUp);
        assert_eq!(
            scroll(&app),
            metrics.max_scroll.saturating_sub(metrics.height as u16)
        );
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(scroll(&app), 0);
        press(&mut app, KeyCode::Up);
        assert_eq!(scroll(&app), 0, "Up must clamp at start");

        let top = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(
            top.contains(&format!("rows 1-{}/{}", metrics.height, metrics.rows)),
            "{top}"
        );
        press(&mut app, KeyCode::End);
        let bottom = render_setup_string(&app, 80, 24, Theme::mono());
        assert!(
            bottom.contains(&format!(
                "rows {}-{}/{}",
                metrics.max_scroll as usize + 1,
                metrics.rows,
                metrics.rows
            )),
            "{bottom}"
        );

        // LoaderConfirm uses the same bounds and range in its title.
        let loader_root = ui_root("panel-scroll-loader");
        let mut loader = settings_bash_app(&loader_root);
        loader.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        let Mode::LoaderConfirm { plan, .. } = &mut loader.mode else {
            panic!("loader confirm expected");
        };
        plan.block = Some("loader block line\n".repeat(40));
        prepare_scroll_metrics(&mut loader, Rect::new(0, 0, 80, 24), false);
        let metrics = loader.scroll_metrics;
        assert!(metrics.max_scroll > 0, "{metrics:?}");
        let loader_scroll = |app: &SetupApp| match app.mode {
            Mode::LoaderConfirm { scroll, .. } => scroll,
            _ => panic!("loader confirm mode"),
        };
        press(&mut loader, KeyCode::End);
        assert_eq!(loader_scroll(&loader), metrics.max_scroll);
        press(&mut loader, KeyCode::Down);
        assert_eq!(loader_scroll(&loader), metrics.max_scroll);
        press(&mut loader, KeyCode::Home);
        assert_eq!(loader_scroll(&loader), 0);
        press(&mut loader, KeyCode::PageDown);
        assert_eq!(loader_scroll(&loader), metrics.height as u16);
        let rendered = render_setup_string(&loader, 80, 24, Theme::mono());
        assert!(
            rendered.contains(&format!("rows {}-", metrics.height + 1)),
            "{rendered}"
        );
        let _ = std::fs::remove_dir_all(&loader_root);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn standalone_ascii_truncation_uses_ascii_ellipsis() {
        let root = ui_root(&"ascii-truncate-".repeat(8));
        let app = settings_bash_app(&root);
        let rendered = render_setup_string(&app, 80, 24, Theme::ascii_only());
        assert!(
            rendered.is_ascii(),
            "ASCII setup screen leaked non-ASCII:\n{rendered}"
        );
        assert!(rendered.contains("loader:"), "{rendered}");
        assert!(rendered.contains("..."), "{rendered}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn platform_unavailable_shell_row_is_labeled_on_unix() {
        let root = ui_root("ps5-unavailable");
        let app = bash_app(&root, SetupOrigin::FirstRun);
        let rendered = render_setup_string(&app, 100, 30, Theme::mono());
        assert!(rendered.contains("PowerShell 5.1"), "{rendered}");
        assert!(
            rendered.contains("not available on this OS"),
            "M-22: PS 5.1 has no profile target on Unix and must say so: {rendered}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn detected_row_with_unavailable_loader_status_is_labeled_not_available() {
        let row = row(
            ShellKind::PowerShell5,
            Some(std::path::PathBuf::from("/opt/pwsh")),
        );
        let plan = ShellSetupPlan {
            kind: ShellKind::PowerShell5,
            detected: true,
            executable: Some(std::path::PathBuf::from("/opt/pwsh")),
            source: detection::ShellDetectionSource::Manual,
            wsl: false,
            enabled: false,
            loader_target: None,
            loader_status: shell_setup::LoaderStatus::Unavailable,
            action: SetupAction::InstallLoader,
        };
        let en = shell_row_detail(Language::En, &row, Some(&plan), "unavailable");
        assert!(en.contains("not available on this OS"), "{en}");
        assert!(!en.contains("[unavailable]"), "{en}");
        let zh = shell_row_detail(Language::Zh, &row, Some(&plan), "不可用");
        assert!(zh.contains("此操作系统不可用"), "{zh}");
        // A detected shell with a normal loader status still shows its path.
        let mut normal = plan.clone();
        normal.loader_status = shell_setup::LoaderStatus::Missing;
        let detail = shell_row_detail(Language::En, &row, Some(&normal), "missing");
        assert_eq!(detail, "/opt/pwsh [missing]");
        let _ = row;
    }
}
