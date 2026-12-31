//! TUI state, key handling and rendering for retain/purge uninstall.
//!
//! The impact preview and the destructive work come from the shared core
//! `aliasmgr_core::uninstall` plan/apply API; this module only models the
//! screen phases (choose mode → review impact → confirm, with an extra explicit
//! confirmation for purge → background running → result) and renders the plan
//! and report in both languages.

use crate::{
    i18n::{Key, Language},
    input::is_actionable,
    keybar::{Group, Hint},
    text,
    theme::Theme,
    tr,
};
use aliasmgr_core::{
    config::AppPaths,
    uninstall::{
        plan_uninstall_for, UninstallBlockState, UninstallIssue, UninstallLoaderTarget,
        UninstallMode, UninstallPlan, UninstallReport,
    },
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span, Text},
    widgets::{Block, Paragraph, Wrap},
    Frame,
};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallPhase {
    Choose,
    Confirm,
    ConfirmPurge,
    Running,
    Result,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UninstallAction {
    None,
    /// The caller starts the background uninstall job for this mode.
    Start(UninstallMode),
    /// Return to Browse.
    Back,
    /// Quit the TUI (used from the result screen).
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallState {
    pub mode: UninstallMode,
    pub phase: UninstallPhase,
    pub plan: UninstallPlan,
    pub report: Option<UninstallReport>,
    pub error: Option<String>,
    pub scroll: u16,
    pub lang: Language,
    /// Renderer-computed wrapped-row bounds for the impact/result pane.
    pub height: usize,
    pub rows: usize,
    pub max_scroll: u16,
}

impl UninstallState {
    pub fn new(root: &Path, lang: Language) -> Self {
        Self::with_mode(root, lang, UninstallMode::Retain)
    }

    fn with_mode(root: &Path, lang: Language, mode: UninstallMode) -> Self {
        let plan = plan_uninstall_for(
            &AppPaths {
                root: root.to_path_buf(),
            },
            mode,
        );
        Self {
            mode,
            phase: UninstallPhase::Choose,
            plan,
            report: None,
            error: None,
            scroll: 0,
            lang,
            height: 0,
            rows: 0,
            max_scroll: 0,
        }
    }

    pub fn set_language(&mut self, language: Language) {
        if self.lang != language {
            self.lang = language;
            // Stored errors are localized text; drop them on a language switch.
            self.error = None;
        }
    }

    pub fn is_running(&self) -> bool {
        self.phase == UninstallPhase::Running
    }

    pub fn is_blocked(&self) -> bool {
        !self.plan.can_apply()
    }

    fn set_mode(&mut self, root: &Path, mode: UninstallMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.plan = plan_uninstall_for(
            &AppPaths {
                root: root.to_path_buf(),
            },
            mode,
        );
        self.scroll = 0;
        self.error = None;
        self.height = 0;
        self.rows = 0;
        self.max_scroll = 0;
    }

    pub fn begin_running(&mut self) {
        self.phase = UninstallPhase::Running;
        self.error = None;
        self.scroll = 0;
        self.height = 0;
        self.rows = 0;
        self.max_scroll = 0;
    }

    pub fn on_result(&mut self, report: UninstallReport) {
        self.phase = UninstallPhase::Result;
        self.report = Some(report);
        self.error = None;
        self.scroll = 0;
        self.height = 0;
        self.rows = 0;
        self.max_scroll = 0;
    }

    /// The background worker returned an error (for example the profile
    /// changed to malformed markers between planning and applying).
    pub fn on_job_error(&mut self, message: String) {
        self.phase = UninstallPhase::Result;
        self.report = None;
        self.error = Some(message);
        self.scroll = 0;
        self.height = 0;
        self.rows = 0;
        self.max_scroll = 0;
    }

    /// The background job could not be started; stay on the current
    /// confirmation step with the error visible.
    pub fn on_start_error(&mut self, message: String) {
        self.error = Some(message);
    }

    /// Returning to Browse after a purge failed to reopen the fresh database;
    /// stay on the result screen (no writes are possible there) with the error.
    pub fn on_leave_error(&mut self, message: String) {
        self.error = Some(message);
    }

    fn blocked_message(&self) -> Option<String> {
        self.plan.blockers.first().map(|issue| {
            format!(
                "{} {}",
                tr!(self.lang, Key::UninstallBlockedConfirm),
                issue_text(self.lang, issue)
            )
        })
    }

    fn scroll(&mut self, key: &KeyEvent) {
        let max = self.max_scroll;
        let page = self.height.max(1) as u16;
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.scroll = self.scroll.saturating_add(1).min(max);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.scroll = self.scroll.saturating_sub(1).min(max);
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(page).min(max);
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(page).min(max);
            }
            KeyCode::Home | KeyCode::Char('g') => self.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => self.scroll = max,
            _ => {}
        }
        self.scroll = self.scroll.min(max);
    }

    pub fn handle_key(&mut self, key: KeyEvent, root: &Path) -> UninstallAction {
        if !is_actionable(&key)
            || key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return UninstallAction::None;
        }
        match self.phase {
            UninstallPhase::Running => UninstallAction::None,
            UninstallPhase::Result => match key.code {
                KeyCode::Esc | KeyCode::Enter => UninstallAction::Back,
                KeyCode::Char('q') => UninstallAction::Quit,
                _ => {
                    self.scroll(&key);
                    UninstallAction::None
                }
            },
            UninstallPhase::Choose => match key.code {
                KeyCode::Esc => UninstallAction::Back,
                KeyCode::Char('r') => {
                    self.set_mode(root, UninstallMode::Retain);
                    UninstallAction::None
                }
                KeyCode::Char('p') => {
                    self.set_mode(root, UninstallMode::Purge);
                    UninstallAction::None
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char(' ') => {
                    let next = match self.mode {
                        UninstallMode::Retain => UninstallMode::Purge,
                        UninstallMode::Purge => UninstallMode::Retain,
                    };
                    self.set_mode(root, next);
                    UninstallAction::None
                }
                KeyCode::Enter => {
                    if let Some(message) = self.blocked_message() {
                        self.error = Some(message);
                        self.phase = UninstallPhase::Choose;
                    } else {
                        self.error = None;
                        self.phase = UninstallPhase::Confirm;
                        self.scroll = 0;
                    }
                    UninstallAction::None
                }
                _ => {
                    self.scroll(&key);
                    UninstallAction::None
                }
            },
            UninstallPhase::Confirm => match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => UninstallAction::Back,
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    if let Some(message) = self.blocked_message() {
                        self.error = Some(message);
                        return UninstallAction::None;
                    }
                    self.error = None;
                    match self.mode {
                        UninstallMode::Retain => UninstallAction::Start(UninstallMode::Retain),
                        UninstallMode::Purge => {
                            self.phase = UninstallPhase::ConfirmPurge;
                            self.scroll = 0;
                            UninstallAction::None
                        }
                    }
                }
                _ => {
                    self.scroll(&key);
                    UninstallAction::None
                }
            },
            UninstallPhase::ConfirmPurge => match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => UninstallAction::Back,
                // Purge requires this second explicit `y`; Enter does nothing.
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if let Some(message) = self.blocked_message() {
                        self.error = Some(message);
                        return UninstallAction::None;
                    }
                    self.error = None;
                    UninstallAction::Start(UninstallMode::Purge)
                }
                _ => {
                    self.scroll(&key);
                    UninstallAction::None
                }
            },
        }
    }
}

fn loader_state_label(language: Language, state: &UninstallBlockState) -> &'static str {
    let key = match state {
        UninstallBlockState::Missing => Key::UninstallLoaderMissing,
        UninstallBlockState::Present => Key::UninstallLoaderPresent,
        UninstallBlockState::Shared => Key::UninstallLoaderShared,
        UninstallBlockState::Unsafe { .. } => Key::UninstallLoaderUnsafe,
        UninstallBlockState::Unreadable { .. } => Key::UninstallLoaderUnreadable,
    };
    key.text(language)
}

pub(crate) fn issue_text(language: Language, issue: &UninstallIssue) -> String {
    let shells = issue.shell.clone().unwrap_or_default();
    let path = issue
        .path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    match issue.code.as_str() {
        "loader_shared_path" => tr!(language, Key::UninstallIssueShared, shells, path),
        "loader_unsafe" => tr!(language, Key::UninstallIssueUnsafe, path, shells),
        "loader_unreadable" | "loader_permission" | "loader_io" => {
            tr!(language, Key::UninstallIssueUnreadable, path, issue.detail)
        }
        "config_invalid" => tr!(language, Key::UninstallIssueConfig, issue.detail),
        _ => tr!(
            language,
            Key::UninstallIssueGeneric,
            issue.code,
            issue.detail
        ),
    }
}

fn mode_label(language: Language, mode: UninstallMode) -> &'static str {
    match mode {
        UninstallMode::Retain => Key::UninstallModeRetain.text(language),
        UninstallMode::Purge => Key::UninstallModePurge.text(language),
    }
}

fn span(value: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(value.into(), style)
}

fn line(spans: Vec<Span<'static>>) -> Line<'static> {
    Line::from(spans)
}

fn block<'a>(title: &str, theme: Theme) -> Block<'a> {
    Block::bordered()
        .border_set(theme.border_set())
        .border_style(theme.muted())
        .title(Line::from(span(title.to_string(), theme.title())))
}

pub(crate) fn key_groups(state: &UninstallState, language: Language) -> Vec<Group> {
    match state.phase {
        UninstallPhase::Choose => vec![
            Group::new(
                100,
                vec![
                    Hint::new("r", Key::KeyUninstallRetain.text(language)),
                    Hint::new("p", Key::KeyUninstallPurge.text(language)),
                    Hint::new("Enter", Key::KeyUninstallContinue.text(language)),
                    Hint::new("Esc", Key::KeyCancel.text(language)),
                ],
            ),
            Group::new(
                90,
                vec![
                    Hint::new("j/k PgUp/PgDn", Key::KeyScroll.text(language)),
                    Hint::new("Home/End", Key::KeyEnds.text(language)),
                ],
            ),
        ],
        UninstallPhase::Confirm => {
            let confirm_label = if state.mode.is_purge() {
                Key::KeyUninstallContinuePurge
            } else {
                Key::KeyUninstallConfirm
            };
            vec![
                Group::new(
                    100,
                    vec![
                        Hint::new("y", confirm_label.text(language)).destructive(),
                        Hint::new("n/Esc", Key::KeyCancel.text(language)),
                    ],
                ),
                Group::new(
                    90,
                    vec![
                        Hint::new("j/k PgUp/PgDn", Key::KeyScroll.text(language)),
                        Hint::new("Home/End", Key::KeyEnds.text(language)),
                    ],
                ),
            ]
        }
        UninstallPhase::ConfirmPurge => vec![
            Group::new(
                100,
                vec![
                    Hint::new("y", Key::KeyUninstallConfirmPurge.text(language)).destructive(),
                    Hint::new("n/Esc", Key::KeyCancel.text(language)),
                ],
            ),
            Group::new(
                90,
                vec![
                    Hint::new("j/k PgUp/PgDn", Key::KeyScroll.text(language)),
                    Hint::new("Home/End", Key::KeyEnds.text(language)),
                ],
            ),
        ],
        UninstallPhase::Running => vec![Group::new(
            100,
            vec![Hint::note(Key::FooterUninstallBusyNote.text(language))],
        )],
        UninstallPhase::Result => vec![
            Group::new(
                100,
                vec![
                    Hint::new("j/k PgUp/PgDn", Key::KeyScroll.text(language)),
                    Hint::new("Home/End", Key::KeyEnds.text(language)),
                ],
            ),
            Group::new(
                95,
                vec![
                    Hint::new("Enter/Esc", Key::KeyBack.text(language)),
                    Hint::new("q", Key::KeyQuit.text(language)),
                ],
            ),
        ],
    }
}

fn loader_lines(state: &UninstallState, theme: Theme, lines: &mut Vec<Line<'static>>) {
    let language = state.lang;
    lines.push(line(vec![span(
        tr!(language, Key::UninstallHeadingLoaders),
        theme.title(),
    )]));
    if state.plan.loaders.is_empty() {
        lines.push(line(vec![span(
            tr!(language, Key::UninstallNoLoaders),
            theme.muted(),
        )]));
    }
    for loader in &state.plan.loaders {
        lines.push(loader_line(language, theme, loader, state.plan.backup_keep));
    }
}

fn loader_line(
    language: Language,
    theme: Theme,
    loader: &UninstallLoaderTarget,
    backup_keep: usize,
) -> Line<'static> {
    let mut spans = vec![span(
        tr!(
            language,
            Key::UninstallLoaderLine,
            loader.shells.join(", "),
            loader_state_label(language, &loader.state),
            text::one_line(&loader.target.display().to_string())
        ),
        if loader.state.is_blocked() {
            theme.error()
        } else {
            Style::default()
        },
    )];
    if loader.will_backup {
        if let Some(directory) = &loader.backup_dir {
            spans.push(span(
                tr!(
                    language,
                    Key::UninstallLoaderBackup,
                    text::one_line(&directory.display().to_string()),
                    backup_keep
                ),
                theme.muted(),
            ));
        }
    }
    line(spans)
}

fn issue_lines(
    language: Language,
    heading: Key,
    issues: &[UninstallIssue],
    style: Style,
    lines: &mut Vec<Line<'static>>,
) {
    if issues.is_empty() {
        return;
    }
    lines.push(line(vec![span(heading.text(language), style)]));
    for issue in issues {
        lines.push(line(vec![span(issue_text(language, issue), style)]));
    }
}

fn path_section(
    language: Language,
    theme: Theme,
    heading: String,
    paths: &[std::path::PathBuf],
    lines: &mut Vec<Line<'static>>,
) {
    lines.push(line(vec![span(heading, theme.title())]));
    if paths.is_empty() {
        lines.push(line(vec![span(
            tr!(language, Key::UninstallNone),
            theme.muted(),
        )]));
    }
    for path in paths {
        lines.push(line(vec![span(
            format!("  {}", text::one_line(&path.display().to_string())),
            Style::default(),
        )]));
    }
}

fn plan_lines(state: &UninstallState, theme: Theme) -> Vec<Line<'static>> {
    let language = state.lang;
    let mut lines = Vec::new();
    let retain_mark = if state.mode == UninstallMode::Retain {
        theme.checkbox(true)
    } else {
        theme.checkbox(false)
    };
    let purge_mark = if state.mode == UninstallMode::Purge {
        theme.checkbox(true)
    } else {
        theme.checkbox(false)
    };
    lines.push(line(vec![
        span(tr!(language, Key::UninstallLabelMode), theme.label()),
        span(
            format!(
                "{} {}",
                retain_mark,
                mode_label(language, UninstallMode::Retain)
            ),
            if state.mode == UninstallMode::Retain {
                theme.selected()
            } else {
                Style::default()
            },
        ),
        span("   ", Style::default()),
        span(
            format!(
                "{} {}",
                purge_mark,
                mode_label(language, UninstallMode::Purge)
            ),
            if state.mode == UninstallMode::Purge {
                theme.selected()
            } else {
                Style::default()
            },
        ),
    ]));
    lines.push(Line::default());
    if let Some(error) = &state.error {
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            theme.error(),
        )]));
        lines.push(Line::default());
    }

    if state.phase == UninstallPhase::Choose {
        lines.push(line(vec![span(
            tr!(language, Key::UninstallChooseHint),
            theme.muted(),
        )]));
        lines.push(Line::default());
    }

    issue_lines(
        language,
        Key::UninstallHeadingBlockers,
        &state.plan.blockers,
        theme.error(),
        &mut lines,
    );
    issue_lines(
        language,
        Key::UninstallHeadingWarnings,
        &state.plan.warnings,
        theme.warning(),
        &mut lines,
    );
    if !state.plan.blockers.is_empty() || !state.plan.warnings.is_empty() {
        lines.push(Line::default());
    }

    lines.push(line(vec![span(
        tr!(language, Key::UninstallHeadingImpact),
        theme.title(),
    )]));
    loader_lines(state, theme, &mut lines);
    lines.push(Line::default());

    if state.plan.mode == UninstallMode::Purge {
        path_section(
            language,
            theme,
            tr!(
                language,
                Key::UninstallHeadingPurge,
                state.plan.purge_deletions.len()
            ),
            &state.plan.purge_deletions,
            &mut lines,
        );
    } else {
        let retained = state.plan.retained_data_files();
        path_section(
            language,
            theme,
            tr!(language, Key::UninstallHeadingRetainedData, retained.len()),
            &retained,
            &mut lines,
        );
    }
    lines.push(Line::default());

    lines.push(line(vec![span(
        tr!(language, Key::UninstallHeadingRetainedBackups),
        theme.title(),
    )]));
    if state.plan.retained_backups.is_empty() {
        lines.push(line(vec![span(
            tr!(language, Key::UninstallRetainedBackupsEmpty),
            theme.muted(),
        )]));
    }
    for path in &state.plan.retained_backups {
        lines.push(line(vec![span(
            format!("  {}", text::one_line(&path.display().to_string())),
            Style::default(),
        )]));
    }
    lines.push(line(vec![span(
        tr!(
            language,
            Key::UninstallRetainedConfig,
            text::one_line(&state.plan.config_file.display().to_string())
        ),
        Style::default(),
    )]));
    lines.push(line(vec![span(
        tr!(language, Key::UninstallTargetsNeverDeleted),
        theme.warning(),
    )]));
    lines.push(Line::default());

    match state.phase {
        UninstallPhase::Confirm => lines.push(line(vec![span(
            if state.mode.is_purge() {
                Key::UninstallConfirmHintPurge.text(language)
            } else {
                Key::UninstallConfirmHintRetain.text(language)
            },
            if state.mode.is_purge() {
                theme.warning()
            } else {
                theme.label()
            },
        )])),
        UninstallPhase::ConfirmPurge => lines.push(line(vec![span(
            tr!(language, Key::UninstallConfirmPurgeHint),
            theme.error(),
        )])),
        UninstallPhase::Running => lines.push(line(vec![span(
            tr!(language, Key::UninstallRunningHint),
            theme.warning(),
        )])),
        _ => {}
    }
    lines
}

fn report_lines(state: &UninstallState, theme: Theme) -> Vec<Line<'static>> {
    let language = state.lang;
    let mut lines = Vec::new();
    if let Some(error) = &state.error {
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            theme.error(),
        )]));
        lines.push(Line::default());
    }
    if let Some(report) = &state.report {
        if report.is_success() {
            lines.push(line(vec![span(
                tr!(language, Key::UninstallResultSuccess),
                theme.success(),
            )]));
        } else {
            lines.push(line(vec![span(
                tr!(
                    language,
                    Key::UninstallResultWithErrors,
                    report.errors.len()
                ),
                theme.warning(),
            )]));
        }
        lines.push(line(vec![span(
            format!(
                "{}{}",
                tr!(language, Key::UninstallLabelMode),
                mode_label(language, report.mode)
            ),
            theme.label(),
        )]));
        lines.push(Line::default());
        path_section(
            language,
            theme,
            tr!(
                language,
                Key::UninstallHeadingRemovedLoaders,
                report.removed_loader_blocks.len()
            ),
            &report.removed_loader_blocks,
            &mut lines,
        );
        path_section(
            language,
            theme,
            tr!(
                language,
                Key::UninstallHeadingBackups,
                report.profile_backups.len()
            ),
            &report.profile_backups,
            &mut lines,
        );
        if report.mode == UninstallMode::Purge {
            path_section(
                language,
                theme,
                tr!(
                    language,
                    Key::UninstallHeadingRemovedFiles,
                    report.removed_files.len()
                ),
                &report.removed_files,
                &mut lines,
            );
        } else {
            path_section(
                language,
                theme,
                tr!(
                    language,
                    Key::UninstallHeadingRetainedFiles,
                    report.retained_files.len()
                ),
                &report.retained_files,
                &mut lines,
            );
        }
        if !report.errors.is_empty() {
            lines.push(line(vec![span(
                tr!(language, Key::UninstallHeadingErrors, report.errors.len()),
                theme.error(),
            )]));
            for error in &report.errors {
                let location = error
                    .path
                    .as_ref()
                    .map(|path| text::one_line(&path.display().to_string()))
                    .unwrap_or_default();
                lines.push(line(vec![span(
                    format!(
                        "  ! {}: {} {}",
                        error.code,
                        location,
                        text::one_line(&error.detail)
                    ),
                    theme.error(),
                )]));
            }
        }
        lines.push(Line::default());
        lines.push(line(vec![span(
            tr!(language, Key::UninstallResultBoundary),
            theme.muted(),
        )]));
        if report.mode == UninstallMode::Purge {
            lines.push(line(vec![span(
                tr!(language, Key::UninstallResultPurgeNote),
                theme.warning(),
            )]));
        }
    }
    lines.push(Line::default());
    lines.push(line(vec![span(
        tr!(language, Key::UninstallResultFooter),
        theme.muted(),
    )]));
    lines
}

fn uninstall_lines(state: &UninstallState, theme: Theme, width: usize) -> Vec<Line<'static>> {
    let logical = match state.phase {
        UninstallPhase::Result => report_lines(state, theme),
        _ => plan_lines(state, theme),
    };
    // M-17: long paths wrap with hanging indentation so continuation rows do
    // not look like new list entries.
    logical
        .into_iter()
        .flat_map(|line| text::wrap_hanging(line, width.max(1)))
        .collect()
}

/// Computes wrapped-row scroll bounds for the uninstall pane (impact preview,
/// confirmations and result) so key handling clamps to real content.
pub(crate) fn prepare_metrics(state: &mut UninstallState, area: Rect, theme: Theme) {
    let inner_width = area.width.saturating_sub(2).max(1) as usize;
    let lines = uninstall_lines(state, theme, inner_width);
    let inner_height = area.height.saturating_sub(2).max(1) as usize;
    let rows = crate::ui::wrapped_rows(&lines, inner_width);
    state.height = inner_height;
    state.rows = rows;
    state.max_scroll = rows.saturating_sub(inner_height).min(u16::MAX as usize) as u16;
    state.scroll = state.scroll.min(state.max_scroll);
}

pub(crate) fn render_in(frame: &mut Frame, area: Rect, state: &UninstallState, theme: Theme) {
    let language = state.lang;
    let title_key = match state.phase {
        UninstallPhase::Choose => Key::UninstallTitleChoose,
        UninstallPhase::Confirm => Key::UninstallTitleConfirm,
        UninstallPhase::ConfirmPurge => Key::UninstallTitleConfirmPurge,
        UninstallPhase::Running => Key::UninstallTitleRunning,
        UninstallPhase::Result => Key::UninstallTitleResult,
    };
    let inner_width = area.width.saturating_sub(2).max(1) as usize;
    let lines = uninstall_lines(state, theme, inner_width);
    let scroll = state.scroll.min(state.max_scroll);
    let base_title = title_key.text(language);
    let title = if state.max_scroll > 0 {
        let first = (scroll as usize + 1).min(state.rows);
        let last = (scroll as usize + state.height).min(state.rows);
        format!(
            "{}  {}",
            base_title,
            tr!(language, Key::RowsRange, first, last, state.rows)
        )
    } else {
        base_title.to_string()
    };
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, theme))
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use aliasmgr_core::shells::common::{install_loader, render_loader, END_MARKER, START_MARKER};
    use std::fs;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn temp_root(label: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-tui-uninstall-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        fs::create_dir_all(root.join("generated")).unwrap();
        root
    }

    fn isolated_root(label: &str) -> std::path::PathBuf {
        let root = temp_root(label);
        // Explicit overrides cover the configured candidates; callers must also
        // hold `crate::test_support::HomeGuard` so the platform-default
        // HOME/USERPROFILE candidates (always appended by
        // `integration::loader_candidates`) cannot reach a real profile.
        let paths = AppPaths { root: root.clone() };
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.shells.powershell5_profile_path = Some(root.join("ps5.ps1"));
        config.shells.powershell7_profile_path = Some(root.join("ps7.ps1"));
        config.save(&paths).unwrap();
        root
    }

    fn seed(root: &std::path::Path) -> std::path::PathBuf {
        let profile = root.join("bashrc");
        let loader = render_loader(
            &AppPaths {
                root: root.to_path_buf(),
            }
            .generated_path("bash"),
        );
        fs::write(&profile, install_loader("user\n", &loader).unwrap()).unwrap();
        fs::write(root.join("generated/bash.sh"), "generated\n").unwrap();
        fs::write(root.join("aliases.db"), "db\n").unwrap();
        fs::write(root.join("aliases.db.open.lock"), "pid=1\n").unwrap();
        fs::write(root.join("operation.journal"), "state=completed\n").unwrap();
        profile
    }

    #[test]
    fn retain_defaults_to_choose_and_requires_preview_confirm() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-retain-flow");
        let root = isolated_root("retain-flow");
        seed(&root);
        let mut state = UninstallState::new(&root, Language::En);
        assert_eq!(state.mode, UninstallMode::Retain);
        assert_eq!(state.phase, UninstallPhase::Choose);
        assert!(state.plan.can_apply());
        // Enter moves to the preview/confirm step; nothing starts before y.
        assert_eq!(
            state.handle_key(key(KeyCode::Enter), &root),
            UninstallAction::None
        );
        assert_eq!(state.phase, UninstallPhase::Confirm);
        assert_eq!(
            state.handle_key(key(KeyCode::Char('y')), &root),
            UninstallAction::Start(UninstallMode::Retain)
        );
        assert!(!state
            .plan
            .purge_deletions
            .iter()
            .any(|p| p.ends_with("aliases.db") || p.ends_with("bash.sh")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn purge_requires_two_explicit_confirmations_and_enter_does_not_bypass() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-purge-flow");
        let root = isolated_root("purge-flow");
        seed(&root);
        let mut state = UninstallState::new(&root, Language::En);
        assert_eq!(
            state.handle_key(key(KeyCode::Char('p')), &root),
            UninstallAction::None
        );
        assert_eq!(state.mode, UninstallMode::Purge);
        assert_eq!(state.plan.mode, UninstallMode::Purge);
        assert_eq!(state.plan.purge_deletions.len(), 4);
        assert!(state
            .plan
            .purge_deletions
            .iter()
            .any(|path| path.ends_with("aliases.db.open.lock")));
        assert_eq!(
            state.handle_key(key(KeyCode::Enter), &root),
            UninstallAction::None
        );
        assert_eq!(state.phase, UninstallPhase::Confirm);
        // First y advances to the extra final purge confirmation, not execution.
        assert_eq!(
            state.handle_key(key(KeyCode::Char('y')), &root),
            UninstallAction::None
        );
        assert_eq!(state.phase, UninstallPhase::ConfirmPurge);
        // Enter does not confirm the second step.
        assert_eq!(
            state.handle_key(key(KeyCode::Enter), &root),
            UninstallAction::None
        );
        assert_eq!(state.phase, UninstallPhase::ConfirmPurge);
        // n/Esc cancels without starting.
        assert_eq!(
            state.handle_key(key(KeyCode::Esc), &root),
            UninstallAction::Back
        );
        state.phase = UninstallPhase::ConfirmPurge;
        assert_eq!(
            state.handle_key(key(KeyCode::Char('y')), &root),
            UninstallAction::Start(UninstallMode::Purge)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn blocked_plans_refuse_confirmation_with_a_reason_and_no_start() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-blocked");
        let root = isolated_root("blocked");
        let profile = root.join("bashrc");
        fs::write(
            &profile,
            format!("before\n{END_MARKER}\nuser middle\n{START_MARKER}\nafter\n"),
        )
        .unwrap();
        fs::write(root.join("aliases.db"), "db\n").unwrap();
        let mut state = UninstallState::new(&root, Language::En);
        assert!(state.is_blocked());
        assert_eq!(state.plan.blockers[0].code, "loader_unsafe");
        assert_eq!(
            state.handle_key(key(KeyCode::Enter), &root),
            UninstallAction::None
        );
        assert_eq!(state.phase, UninstallPhase::Choose);
        let error = state.error.clone().unwrap();
        assert!(
            error.contains("Unsafe markers") || error.contains("blocked"),
            "{error}"
        );
        // Even if the phase were forced, y refuses.
        state.phase = UninstallPhase::Confirm;
        assert_eq!(
            state.handle_key(key(KeyCode::Char('y')), &root),
            UninstallAction::None
        );
        assert_ne!(state.phase, UninstallPhase::Running);
        let content = fs::read_to_string(&profile).unwrap();
        assert!(content.contains("user middle"));
        assert!(root.join("aliases.db").exists());

        // Shared profiles are allowed with a warning, not blocked.
        let shared = root.join("shared.rc");
        let loader = render_loader(&root.join("generated/bash.sh"));
        fs::write(&shared, install_loader("user\n", &loader).unwrap()).unwrap();
        let paths = AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.shells.bash_rc_path = Some(shared.clone());
        config.shells.zsh_rc_path = Some(shared);
        config.save(&paths).unwrap();
        let plan = plan_uninstall_for(&paths, UninstallMode::Retain);
        let entry = plan
            .loaders
            .iter()
            .find(|loader| loader.shells.len() > 1)
            .unwrap();
        assert_eq!(entry.state, UninstallBlockState::Shared);
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "loader_shared_path"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn result_state_supports_scroll_back_and_quit_and_language_switch() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-result-flow");
        let root = isolated_root("result-flow");
        seed(&root);
        let mut state = UninstallState::new(&root, Language::En);
        state.handle_key(key(KeyCode::Enter), &root);
        state.begin_running();
        assert!(state.is_running());
        assert_eq!(
            state.handle_key(key(KeyCode::Char('y')), &root),
            UninstallAction::None,
            "keys are ignored while the worker runs"
        );
        let report = aliasmgr_core::uninstall::apply_uninstall_for(
            &AppPaths { root: root.clone() },
            UninstallMode::Retain,
        )
        .unwrap();
        state.on_result(report);
        assert_eq!(state.phase, UninstallPhase::Result);
        prepare_metrics(&mut state, Rect::new(0, 0, 80, 12), Theme::mono());
        assert!(state.max_scroll > 0);
        assert_eq!(
            state.handle_key(key(KeyCode::Char('j')), &root),
            UninstallAction::None
        );
        assert_eq!(state.scroll, 1);
        assert_eq!(
            state.handle_key(key(KeyCode::Char('k')), &root),
            UninstallAction::None
        );
        assert_eq!(state.scroll, 0);
        state.set_language(Language::Zh);
        assert_eq!(state.lang, Language::Zh);
        assert!(issue_text(
            Language::Zh,
            &state
                .plan
                .warnings
                .first()
                .cloned()
                .unwrap_or_else(|| UninstallIssue {
                    code: "loader_shared_path".into(),
                    shell: Some("bash, zsh".into()),
                    path: Some(root.join("x")),
                    detail: String::new()
                })
        )
        .contains('共'));
        assert_eq!(
            state.handle_key(key(KeyCode::Char('q')), &root),
            UninstallAction::Quit
        );
        assert_eq!(
            state.handle_key(key(KeyCode::Esc), &root),
            UninstallAction::Back
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn language_pack_localizes_uninstall_keys_and_key_groups() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-i18n");
        let root = isolated_root("i18n");
        let state_en = UninstallState::new(&root, Language::En);
        let state_zh = UninstallState::new(&root, Language::Zh);
        let en = key_groups(&state_en, Language::En);
        let zh = key_groups(&state_zh, Language::Zh);
        assert_eq!(en[0].hints[0].key, "r");
        assert_eq!(en[0].hints[0].label, "retain");
        assert_eq!(zh[0].hints[0].label, "保留");
        assert_eq!(en[0].hints[1].label, "purge");
        assert_eq!(zh[0].hints[1].label, "清除");
        assert!(zh[0].hints[2].label.contains("预览"));
        assert_eq!(
            Key::KeyUninstallConfirmPurge.text(Language::En),
            "confirm purge (!)"
        );
        assert_eq!(
            Key::KeyUninstallConfirmPurge.text(Language::Zh),
            "确认清除 (!)"
        );
        assert_eq!(Key::ScreenUninstall.text(Language::Zh), "卸载");
        assert_eq!(Key::FocusUninstall.text(Language::En), "uninstall");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scroll_bounds_clamp_with_pages_home_end_and_title_rows_range() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-scroll");
        let root = isolated_root("scroll-bounds");
        seed(&root);
        let mut state = UninstallState::new(&root, Language::En);
        state.on_job_error("long failure detail ".repeat(80));
        prepare_metrics(&mut state, Rect::new(0, 0, 80, 16), Theme::mono());
        let metrics = (state.height, state.rows, state.max_scroll);
        assert!(metrics.2 > 0, "{metrics:?}");
        assert!(metrics.1 > metrics.0, "{metrics:?}");

        assert_eq!(
            state.handle_key(key(KeyCode::Char('j')), &root),
            UninstallAction::None
        );
        assert_eq!(state.scroll, 1);
        assert_eq!(
            state.handle_key(key(KeyCode::End), &root),
            UninstallAction::None
        );
        assert_eq!(state.scroll, state.max_scroll);
        for code in [KeyCode::Char('j'), KeyCode::Down, KeyCode::PageDown] {
            state.handle_key(key(code), &root);
            assert_eq!(state.scroll, state.max_scroll, "{code:?} must clamp");
        }
        state.handle_key(key(KeyCode::PageUp), &root);
        assert_eq!(
            state.scroll,
            state.max_scroll.saturating_sub(state.height as u16)
        );
        state.handle_key(key(KeyCode::Char('G')), &root);
        assert_eq!(state.scroll, state.max_scroll);
        state.handle_key(key(KeyCode::Home), &root);
        assert_eq!(state.scroll, 0);
        for code in [KeyCode::Char('k'), KeyCode::Up, KeyCode::PageUp] {
            state.handle_key(key(code), &root);
            assert_eq!(state.scroll, 0, "{code:?} must clamp at start");
        }
        state.handle_key(key(KeyCode::Char('g')), &root);
        assert_eq!(state.scroll, 0);

        let render_text = |state: &UninstallState| -> String {
            let backend = ratatui::backend::TestBackend::new(80, 16);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| render_in(frame, frame.area(), state, Theme::mono()))
                .unwrap();
            let buffer = terminal.backend().buffer();
            let mut output = String::new();
            for y in 0..16 {
                for x in 0..80 {
                    output.push_str(buffer[(x, y)].symbol());
                }
                output.push('\n');
            }
            output
        };
        let top = render_text(&state);
        assert!(
            top.contains(&format!("rows 1-{}/{}", state.height, state.rows)),
            "{top}"
        );
        state.handle_key(key(KeyCode::End), &root);
        let bottom = render_text(&state);
        assert!(
            bottom.contains(&format!(
                "rows {}-{}/{}",
                state.scroll as usize + 1,
                state.rows,
                state.rows
            )),
            "{bottom}"
        );
        let _ = fs::remove_dir_all(root);
    }

    /// Collects rendered lines as plain strings.
    fn rendered_texts(state: &UninstallState, width: usize, theme: Theme) -> Vec<String> {
        uninstall_lines(state, theme, width)
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect()
    }

    /// Asserts the wrapped bash loader entry keeps its first-row indent and
    /// continues with hanging-indented rows while preserving the backup note
    /// across line breaks (wrap positions differ between Linux and Windows
    /// temp paths, so match on the joined entry text, not a single row).
    fn assert_bash_entry_wrapped(texts: &[String], width: usize) {
        for line in texts {
            assert!(
                crate::text::display_width(line) <= width,
                "wrapped line exceeds width {width}: {line:?}"
            );
        }
        let start = texts
            .iter()
            .position(|line| line.contains("bash:"))
            .expect("bash loader row is rendered");
        assert!(
            texts[start].starts_with("  bash:") && !texts[start].trim().is_empty(),
            "first row keeps the entry's 2-space prefix and is not blank: {:?}",
            texts[start]
        );
        let continuation: Vec<&String> = texts[start + 1..]
            .iter()
            .take_while(|line| line.starts_with("    "))
            .collect();
        assert!(
            !continuation.is_empty(),
            "M-17: long loader entry must wrap into hanging-indented rows: {:?}",
            &texts[start..texts.len().min(start + 4)]
        );
        for line in &continuation {
            assert!(
                !line.trim().is_empty(),
                "continuation rows must not be blank: {line:?}"
            );
        }
        let entry = std::iter::once(&texts[start])
            .chain(continuation.iter().copied())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        // Continuation rows prepend spaces, so collapse whitespace before
        // matching prose that may be split at different points per platform.
        let normalized = entry.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            normalized.contains("backup before rewrite:"),
            "backup note survives wrapping: {entry:?}"
        );
        assert!(
            normalized.contains("(keep 10)"),
            "backup retention detail survives wrapping: {entry:?}"
        );
    }

    #[test]
    fn long_preview_paths_wrap_with_hanging_indentation() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-wrap");
        let root = isolated_root("wrap-hanging");
        seed(&root);
        let state = UninstallState::new(&root, Language::En);
        let texts = rendered_texts(&state, 48, Theme::mono());
        assert_bash_entry_wrapped(&texts, 48);

        // Platform-independent controlled path: a long, space-free POSIX-style
        // path yields the same wrapping on Linux and Windows.
        let mut controlled = UninstallState::new(&root, Language::En);
        controlled.plan.loaders = vec![UninstallLoaderTarget {
            shells: vec!["bash".into()],
            target: std::path::PathBuf::from(
                "/tmp/checkout/with/a/very/long/path/that/has/no/spaces/bashrc",
            ),
            state: UninstallBlockState::Present,
            will_remove_block: true,
            will_backup: true,
            backup_dir: Some(std::path::PathBuf::from(
                "/tmp/checkout/with/a/very/long/path/backups/rc",
            )),
            legacy_profile: false,
        }];
        let controlled_texts = rendered_texts(&controlled, 48, Theme::mono());
        assert_bash_entry_wrapped(&controlled_texts, 48);

        // A typical shorter Linux temp path wraps at different word boundaries
        // (the backup phrase can split across rows), so keep a fixed case too.
        let mut linux_like = UninstallState::new(&root, Language::En);
        linux_like.plan.loaders = vec![UninstallLoaderTarget {
            shells: vec!["bash".into()],
            target: std::path::PathBuf::from(
                "/tmp/aliasmgr-tui-uninstall-wrap-hanging-123-1798633458359653800/bashrc",
            ),
            state: UninstallBlockState::Present,
            will_remove_block: true,
            will_backup: true,
            backup_dir: Some(std::path::PathBuf::from(
                "/tmp/aliasmgr-tui-uninstall-wrap-hanging-123-1798633458359653800/backups/rc",
            )),
            legacy_profile: false,
        }];
        let linux_like_texts = rendered_texts(&linux_like, 48, Theme::mono());
        assert_bash_entry_wrapped(&linux_like_texts, 48);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn result_reports_config_update_failure_as_completed_with_errors() {
        let _home = crate::test_support::HomeGuard::new("uninstall-ui-config-failure");
        let root = isolated_root("config-failure");
        seed(&root);
        let paths = AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.save(&paths).unwrap();
        let config_file = root.join("config.toml");
        let saved = fs::read_to_string(&config_file).unwrap();
        let original_permissions = fs::metadata(&config_file).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&config_file, permissions).unwrap();

        let report =
            aliasmgr_core::uninstall::apply_uninstall_for(&paths, UninstallMode::Retain).unwrap();
        assert!(!report.is_success());
        assert_eq!(report.errors[0].code, "config_update_failed");

        // F2-04: TUI shows the partial report as completed-with-errors rather
        // than a total failure, and still lists the failing code.
        let mut state = UninstallState::new(&root, Language::En);
        state.on_result(report);
        let lines = rendered_texts(&state, 120, Theme::mono()).join("\n");
        assert!(
            lines.contains("Uninstall completed with 1 error(s)."),
            "{lines}"
        );
        assert!(lines.contains("config_update_failed"), "{lines}");
        assert!(lines.contains("target is read-only"), "{lines}");
        state.set_language(Language::Zh);
        let zh = rendered_texts(&state, 120, Theme::mono()).join("\n");
        assert!(zh.contains("卸载完成，但有 1 个错误。"), "{zh}");

        fs::set_permissions(&config_file, original_permissions).unwrap();
        assert_eq!(fs::read_to_string(&config_file).unwrap(), saved);
        let _ = fs::remove_dir_all(root);
    }
}
