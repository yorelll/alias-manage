//! Rendering. Every colour comes from [`Theme`]; status is also expressed as
//! text (`[on]`, `[ok]`, `[warn]`, `[error]`), so monochrome is fully usable.

use crate::{
    app::{
        filter_summary, App, DoctorState, Focus, Modal, PreviewState, Screen, ScrollState,
        StatusKind, SyncReportState,
    },
    data,
    import_export::{strategy_label, ExportPhase, ExportState, ImportPhase, ImportState},
    model::{shell_label, target_type_label, target_type_semantics, visible_fields, Editor, Field},
    settings::{SettingsField, SettingsState},
    text,
    theme::Theme,
};
use aliasmgr_core::{
    executor::render_argv,
    model::{AliasRecord, ShellKind, ShellStatus, TargetType},
    sync,
};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

const MIN_WIDTH: u16 = 80;
/// Minimum frame height (header + body + footer).
const MIN_FRAME_HEIGHT: u16 = 24;
/// Minimum body height once the 2-line header and 2-line footer are removed.
const MIN_HEIGHT: u16 = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserLayout {
    TooSmall,
    Narrow,
    Wide,
}

pub fn browser_layout(area: Rect) -> BrowserLayout {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        BrowserLayout::TooSmall
    } else if area.width >= 120 {
        BrowserLayout::Wide
    } else {
        BrowserLayout::Narrow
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

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.too_small = area.width < MIN_WIDTH || area.height < MIN_FRAME_HEIGHT;
    if app.too_small {
        // No modal may stay armed while it cannot be seen: otherwise `d`, `y`
        // or a quit confirmation would act invisibly.
        app.modal = None;
        render_too_small(frame, area, app);
        return;
    }
    let footer_height = (footer_key_lines(app, area.width as usize).len() + 1) as u16;
    let chunks = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(footer_height),
    ])
    .split(area);
    let body = chunks[1];

    // Update the metrics key handling uses (page size, detail scroll, editor
    // auto-scroll) before taking an immutable view for rendering.
    match &mut app.screen {
        Screen::Browse => {
            app.wide_layout = browser_layout(body) == BrowserLayout::Wide;
            match browser_layout(body) {
                BrowserLayout::Wide => {
                    let panes = Layout::horizontal([
                        Constraint::Percentage(60),
                        Constraint::Percentage(40),
                    ])
                    .split(body);
                    app.list_height = panes[0].height.saturating_sub(2) as usize;
                    app.detail_height = panes[1].height.saturating_sub(2);
                }
                BrowserLayout::Narrow => {
                    if app.show_detail {
                        app.detail_height = body.height.saturating_sub(2);
                    } else {
                        app.list_height = body.height.saturating_sub(2) as usize;
                    }
                }
                BrowserLayout::TooSmall => {}
            }
            app.list_height = app.list_height.max(1);
            if app.visible.is_empty() {
                app.list_offset = 0;
            } else {
                let height = app.list_height;
                let mut offset = app.list_offset;
                if app.selected < offset {
                    offset = app.selected;
                } else if app.selected >= offset + height {
                    offset = app.selected + 1 - height;
                }
                offset = offset.min(app.visible.len().saturating_sub(height));
                app.list_offset = offset;
            }
        }
        Screen::Preview(state) => {
            let lines = preview_lines(state, app.theme);
            let inner_width = body.width.saturating_sub(2).max(1) as usize;
            let inner_height = body.height.saturating_sub(2).max(1) as usize;
            let rows = wrapped_rows(&lines, inner_width);
            app.preview_height = inner_height;
            app.preview_rows = rows;
            app.preview_max_scroll = rows.saturating_sub(inner_height) as u16;
        }
        Screen::Doctor(state) => {
            let lines = doctor_lines(state, app.theme);
            let inner_width = body.width.saturating_sub(2).max(1) as usize;
            let inner_height = body.height.saturating_sub(2).max(1) as usize;
            let rows = wrapped_rows(&lines, inner_width);
            app.doctor_height = inner_height;
            app.doctor_rows = rows;
            app.doctor_max_scroll = rows.saturating_sub(inner_height) as u16;
        }
        Screen::Editor(editor) => {
            let (fields, _) = editor_panes(body);
            let inner_width = fields.width.saturating_sub(2).max(1);
            let inner_height = fields.height.saturating_sub(2).max(1) as usize;
            let (lines, selected_line) = editor_lines(editor, app.theme);
            let last = selected_line.min(lines.len().saturating_sub(1));
            let up_to_selected = lines[..=last].to_vec();
            // Paragraph::line_count accounts for word wrapping at the real pane
            // width; the old height-only estimate was wrong in narrow layouts
            // and for wrapped rows.
            let rows = wrapped_rows(&up_to_selected, inner_width as usize);
            editor.scroll = rows.saturating_sub(inner_height) as u16;
        }
        _ => {}
    }

    let app = &*app;
    render_header(frame, chunks[0], app);
    match &app.screen {
        Screen::Browse => render_browser(frame, body, app),
        Screen::Editor(editor) => render_editor(frame, body, app, editor),
        Screen::Preview(state) => render_preview(frame, body, app, state),
        Screen::Doctor(state) => render_doctor(frame, body, app, state),
        Screen::Help(state) => render_scroll(frame, body, app, state, false),
        Screen::SyncReport(state) => render_sync_report(frame, body, app, state),
        Screen::Import(state) => render_import(frame, body, app, state),
        Screen::Export(state) => render_export(frame, body, app, state),
        Screen::Settings(state) => render_settings(frame, body, app, state),
        Screen::ShellSetup(state) => {
            crate::shell_setup_ui::render_in(frame, body, state);
        }
    }
    render_footer(frame, chunks[2], app);
    render_modal(frame, area, app);
}

fn render_too_small(frame: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        line(vec![span("Alias Manager", app.theme.title())]),
        Line::default(),
        line(vec![span("Terminal too small", app.theme.error())]),
        line(vec![span(
            format!(
                "{}x{}; the TUI needs at least {}x{}.",
                area.width, area.height, MIN_WIDTH, MIN_FRAME_HEIGHT
            ),
            app.theme.muted(),
        )]),
        line(vec![span(
            "Resize the terminal, or press q / Ctrl+C to exit.",
            app.theme.muted(),
        )]),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        area,
    );
}

fn screen_label(app: &App) -> &'static str {
    match &app.screen {
        Screen::Browse if app.show_detail => "Alias detail",
        Screen::Browse => "Aliases",
        Screen::Editor(_) => "Edit alias",
        Screen::Preview(_) => "Preview",
        Screen::Doctor(_) => "Doctor",
        Screen::Help(_) => "Help",
        Screen::SyncReport(_) => "Sync results",
        Screen::Import(_) => "Import",
        Screen::Export(_) => "Export",
        Screen::Settings(_) => "Settings",
        Screen::ShellSetup(_) => "Shell integration",
    }
}

fn focus_label(app: &App) -> String {
    if app.modal.is_some() {
        return "modal".to_string();
    }
    match &app.screen {
        Screen::Browse => match app.focus {
            Focus::List => "list".to_string(),
            Focus::Detail => "detail".to_string(),
        },
        Screen::Editor(editor) => format!("field {}", editor.field.label()),
        Screen::Preview(_) => "preview".to_string(),
        Screen::Doctor(_) => "doctor".to_string(),
        Screen::Help(_) => "help".to_string(),
        Screen::SyncReport(_) => "sync report".to_string(),
        Screen::Import(_) => "import".to_string(),
        Screen::Export(_) => "export".to_string(),
        Screen::Settings(settings) => format!("settings field {}", settings.field.label()),
        Screen::ShellSetup(_) => "shell integration".to_string(),
    }
}

fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let width = area.width as usize;
    let revision = format!("rev {}", app.snapshot.revision);
    let prefix = format!("Alias Manager  |  {}  |  root: ", screen_label(app));
    let suffix = format!("  |  {revision}");
    let root_width =
        width.saturating_sub(text::display_width(&prefix) + text::display_width(&suffix));
    let root = text::truncate_display(&app.root.display().to_string(), root_width, app.theme.ascii);
    let first = line(vec![
        span("Alias Manager", app.theme.title()),
        span("  |  ", app.theme.muted()),
        span(screen_label(app), app.theme.focus()),
        span("  |  root: ", app.theme.muted()),
        span(root, Style::default()),
        span(suffix, app.theme.muted()),
    ]);
    let sync = sync_status(app);
    let refreshed = app.last_refresh.elapsed().as_secs();
    let mut second_spans = vec![
        span(format!("focus: {}", focus_label(app)), app.theme.accent()),
        span("  |  ", app.theme.muted()),
        span(format!("refreshed {refreshed}s ago"), app.theme.muted()),
        span("  |  ", app.theme.muted()),
        span(filter_summary(&app.filter), app.theme.muted()),
    ];
    second_spans.push(span("  |  ", app.theme.muted()));
    second_spans.push(span(
        sync.0,
        if sync.1 {
            app.theme.warning()
        } else {
            app.theme.success()
        },
    ));
    if let Some(busy) = app.busy_label() {
        second_spans.push(span("  |  ", app.theme.muted()));
        second_spans.push(span(format!("busy: {busy}"), app.theme.warning()));
    }
    if app.external_pending {
        second_spans.push(span("  |  ", app.theme.muted()));
        second_spans.push(span("external change seen", app.theme.warning()));
    }
    if app.filter.active {
        second_spans.push(span("  |  search: ", app.theme.muted()));
        second_spans.push(span(
            format!("{}_", text::one_line(app.filter.input.value())),
            app.theme.accent(),
        ));
    }
    frame.render_widget(
        Paragraph::new(Text::from(vec![first, line(second_spans)])).wrap(Wrap { trim: true }),
        area,
    );
}

/// `(text, needs_sync)` for the header.
fn sync_status(app: &App) -> (String, bool) {
    // Content, not revision counters, decides staleness. A checked edit or a
    // delete can change the expected body without advancing the global derived
    // revision, and a hand-edited file can diverge at the same revision.
    let needed = app
        .snapshot
        .content
        .values()
        .any(|status| !status.is_up_to_date())
        || app.snapshot.shell_states.iter().any(|state| {
            state.status == ShellStatus::Failed && app.snapshot.content.contains_key(&state.shell)
        });
    if needed {
        ("sync: needed".to_string(), true)
    } else {
        ("sync: up to date".to_string(), false)
    }
}

fn render_browser(frame: &mut Frame, area: Rect, app: &App) {
    match browser_layout(area) {
        BrowserLayout::Wide => {
            let panes =
                Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)])
                    .split(area);
            render_list(frame, panes[0], app);
            render_detail(frame, panes[1], app);
        }
        BrowserLayout::Narrow => {
            if app.show_detail {
                render_detail(frame, area, app);
            } else {
                render_list(frame, area, app);
            }
        }
        BrowserLayout::TooSmall => render_too_small(frame, area, app),
    }
}

fn render_list(frame: &mut Frame, area: Rect, app: &App) {
    let position = if app.visible.is_empty() {
        "0/0".to_string()
    } else {
        format!("{}/{}", app.selected + 1, app.visible.len())
    };
    let focus = if app.focus == Focus::List {
        " [focus]"
    } else {
        ""
    };
    let title = format!("Aliases ({}) {position}{focus}", app.visible.len());
    let container = block(&title, app.theme);
    let inner = container.inner(area);
    if app.visible.is_empty() {
        let message = if app.snapshot.aliases.is_empty() {
            vec![
                line(vec![span("No aliases yet.", app.theme.muted())]),
                line(vec![span(
                    "Press n to create one. The database is shared with the CLI and GUI.",
                    app.theme.muted(),
                )]),
            ]
        } else {
            vec![
                line(vec![span(
                    "No aliases match this filter.",
                    app.theme.muted(),
                )]),
                line(vec![span(
                    "Press / and Esc to clear it.",
                    app.theme.muted(),
                )]),
            ]
        };
        frame.render_widget(Paragraph::new(Text::from(message)).block(container), area);
        return;
    }
    let items = app
        .visible
        .iter()
        .filter_map(|index| app.snapshot.aliases.get(*index))
        .map(|alias| ListItem::new(list_line(alias, inner.width as usize, app.theme)))
        .collect::<Vec<_>>();
    let list = List::new(items)
        .block(container)
        .highlight_style(app.theme.selected())
        .highlight_symbol("> ");
    let mut state = ListState::default();
    state.select(Some(app.selected));
    *state.offset_mut() = app.list_offset;
    frame.render_stateful_widget(list, area, &mut state);
}

fn list_line(alias: &AliasRecord, width: usize, theme: Theme) -> Line<'static> {
    let mut spans = Vec::new();
    let marker_style = if alias.enabled {
        theme.success()
    } else {
        theme.muted()
    };
    spans.push(span(theme.enabled_marker(alias.enabled), marker_style));
    spans.push(span(" ", Style::default()));
    let mut used = 5usize;
    let name_width = width.saturating_sub(used).clamp(8, 24);
    spans.push(span(
        text::fit(&alias.name, name_width, theme.ascii),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    used += name_width + 1;
    let show_shells = width >= 90;
    let show_tags = width >= 110;
    let shells_width = if show_shells { 18 } else { 0 };
    let tags_width = if show_tags { 20 } else { 0 };
    let target_width = width.saturating_sub(used + shells_width + tags_width + 2);
    if target_width > 0 {
        spans.push(span(" ", Style::default()));
        spans.push(span(
            text::truncate_display(&target_summary(alias), target_width, theme.ascii),
            Style::default(),
        ));
    }
    if show_shells {
        spans.push(span(" ", Style::default()));
        spans.push(span(
            text::truncate_display(&shell_summary(&alias.shells), shells_width, theme.ascii),
            theme.muted(),
        ));
    }
    if show_tags {
        spans.push(span(" ", Style::default()));
        spans.push(span(
            text::truncate_display(&alias.tags.join(","), tags_width, theme.ascii),
            theme.muted(),
        ));
    }
    line(spans)
}

pub fn target_summary(alias: &AliasRecord) -> String {
    if alias.target_type == TargetType::ChangeDirectory {
        return format!(
            "cd {}",
            alias
                .working_directory
                .as_deref()
                .unwrap_or(&alias.executable)
        );
    }
    let mut summary = alias.executable.clone();
    let count = alias.fixed_args.len();
    if count > 0 {
        summary.push_str(&format!(
            " +{count} arg{}",
            if count == 1 { "" } else { "s" }
        ));
    }
    summary
}

fn shell_summary(shells: &[ShellKind]) -> String {
    shells.iter().map(short_shell).collect::<Vec<_>>().join(",")
}

fn short_shell(shell: &ShellKind) -> &'static str {
    match shell {
        ShellKind::Bash => "bash",
        ShellKind::Zsh => "zsh",
        ShellKind::PowerShell5 => "ps5",
        ShellKind::PowerShell7 => "ps7",
        ShellKind::Fish => "fish",
        ShellKind::PosixSh => "sh",
    }
}

fn render_detail(frame: &mut Frame, area: Rect, app: &App) {
    let focus = if app.focus == Focus::Detail {
        " [focus]"
    } else {
        ""
    };
    let title = match &app.screen {
        Screen::Browse if !app.show_detail => format!("Detail  (Enter/Tab){focus}"),
        _ => format!("Detail  (Esc back){focus}"),
    };
    let container = block(&title, app.theme);
    let Some(alias) = app.selected_alias() else {
        frame.render_widget(
            Paragraph::new(Text::from(vec![line(vec![span(
                "No alias selected.",
                app.theme.muted(),
            )])]))
            .block(container),
            area,
        );
        return;
    };
    let lines = detail_lines(app, alias);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(container)
            .wrap(Wrap { trim: false })
            .scroll((app.detail_scroll, 0)),
        area,
    );
}

fn detail_lines(app: &App, alias: &AliasRecord) -> Vec<Line<'static>> {
    let theme = app.theme;
    let mut lines = Vec::new();
    lines.push(line(vec![
        span(alias.name.clone(), theme.title()),
        span("  ", Style::default()),
        span(theme.enabled_marker(alias.enabled), theme.success()),
        span(format!("  DB revision {}", alias.revision), theme.muted()),
    ]));
    if !alias.description.is_empty() {
        lines.push(line(vec![
            span("Description: ", theme.label()),
            span(text::one_line(&alias.description), Style::default()),
        ]));
    }
    lines.push(line(vec![
        span("Target type: ", theme.label()),
        span(target_type_label(&alias.target_type), Style::default()),
    ]));
    lines.push(line(vec![
        span("  ", Style::default()),
        span(
            target_type_semantics(&alias.target_type).to_string(),
            theme.muted(),
        ),
    ]));
    lines.push(line(vec![
        span("Executable: ", theme.label()),
        span(text::one_line(&alias.executable), Style::default()),
    ]));
    lines.push(line(vec![
        span("Fixed args: ", theme.label()),
        span(
            format!("{} (one argv element per row)", alias.fixed_args.len()),
            theme.muted(),
        ),
    ]));
    for (index, argument) in alias.fixed_args.iter().enumerate() {
        lines.push(line(vec![
            span(format!("  [{index}] "), theme.muted()),
            if argument.is_empty() {
                span("(empty string)", theme.warning())
            } else {
                span(text::one_line(argument), Style::default())
            },
        ]));
    }
    lines.push(line(vec![
        span("Pass user args: ", theme.label()),
        span(
            if alias.pass_args { "yes" } else { "no" }.to_string(),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![span("argv preview", theme.label())]));
    match render_argv(alias, &["<arg1>".to_string(), "<arg2>".to_string()]) {
        Ok(argv) => {
            for (index, value) in argv.iter().enumerate() {
                lines.push(line(vec![
                    span(format!("  {index}: "), theme.muted()),
                    if value.is_empty() {
                        span("(empty string)", theme.warning())
                    } else {
                        span(text::one_line(value), Style::default())
                    },
                ]));
            }
            lines.push(line(vec![span(
                "  {{args}} inserts user arguments at that position; nothing is split or evaluated.",
                theme.muted(),
            )]));
        }
        Err(error) => lines.push(line(vec![span(
            format!("! argv unavailable: {}", text::one_line(&error.to_string())),
            theme.error(),
        )])),
    }
    lines.push(line(vec![
        span("Shells: ", theme.label()),
        span(
            alias
                .shells
                .iter()
                .map(shell_label)
                .collect::<Vec<_>>()
                .join(", "),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("Tags: ", theme.label()),
        span(
            alias
                .tags
                .iter()
                .map(|tag| text::one_line(tag))
                .collect::<Vec<_>>()
                .join(", "),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("Working dir: ", theme.label()),
        span(
            alias
                .working_directory
                .as_deref()
                .map(text::one_line)
                .unwrap_or_else(|| "-".to_string()),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("Path mode: ", theme.label()),
        span(
            match alias.path_mode {
                aliasmgr_core::model::PathMode::Absolute => "absolute",
                aliasmgr_core::model::PathMode::RelativeToWorkingDirectory => {
                    "relative_to_working_directory"
                }
            }
            .to_string(),
            Style::default(),
        ),
    ]));
    match &alias.restriction {
        Some(restriction) => {
            lines.push(line(vec![
                span("Restriction: ", theme.label()),
                span(
                    format!(
                        "{}: {}",
                        restriction.mode.as_str(),
                        restriction.paths.join(", ")
                    ),
                    Style::default(),
                ),
            ]));
        }
        None => lines.push(line(vec![
            span("Restriction: ", theme.label()),
            span("none", theme.muted()),
        ])),
    }
    lines.push(line(vec![span(
        format!(
            "Environment: {} key(s), values masked",
            alias.environment.len()
        ),
        theme.label(),
    )]));
    for key in alias.environment.keys() {
        lines.push(line(vec![
            span(format!("  {}=", text::one_line(key)), Style::default()),
            span("***", theme.muted()),
        ]));
    }
    lines.push(line(vec![span("Status layers", theme.title())]));
    for status in data::four_layer_lines(&app.snapshot, alias) {
        lines.push(line(vec![span(
            format!("  {}", text::one_line(&status)),
            theme.muted(),
        )]));
    }
    for shell in &alias.shells {
        lines.push(line(vec![
            span(format!("Reload [{}]: ", shell_label(shell)), theme.muted()),
            span(
                text::one_line(&sync::reload_command(&app.root, shell)),
                Style::default(),
            ),
        ]));
    }
    lines.push(line(vec![span(
        "Saving writes the database only. Press s to sync; reload is never automatic.",
        theme.warning(),
    )]));
    lines.push(line(vec![span(
        format!("Updated: {}", alias.updated_at.to_rfc3339()),
        theme.muted(),
    )]));
    lines
}

/// Approximates the wrapped row count of a list of styled lines at `width`.
/// Ratatui's exact line-count API is unstable, so count words and break
/// over-long tokens the way `Wrap { trim: false }` does. Overestimating only
/// scrolls a little further; it can never leave the selected field invisible.
fn wrapped_rows(lines: &[Line<'static>], width: usize) -> usize {
    if width == 0 {
        return lines.len().max(1);
    }
    lines
        .iter()
        .map(|line| {
            let text = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            wrapped_text_rows(&text, width)
        })
        .sum::<usize>()
}

fn wrapped_text_rows(text: &str, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let mut rows = 1usize;
    let mut used = 0usize;
    for word in text.split(' ') {
        let mut word_width = text::display_width(word);
        if word_width == 0 {
            // Consecutive spaces (or an empty leading segment).
            if used < width {
                used += 1;
            } else {
                rows += 1;
                used = 1;
            }
            continue;
        }
        if used > 0 && used + 1 + word_width <= width {
            used += 1 + word_width;
            continue;
        }
        if used > 0 {
            rows += 1;
        }
        while word_width > width {
            rows += 1;
            word_width -= width;
        }
        used = word_width;
    }
    rows
}

fn editor_panes(area: Rect) -> (Rect, Rect) {
    if area.width >= 100 {
        let panes = Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(area);
        (panes[0], panes[1])
    } else {
        let chunks = Layout::vertical([Constraint::Min(8), Constraint::Length(7)]).split(area);
        (chunks[0], chunks[1])
    }
}

fn render_editor(frame: &mut Frame, area: Rect, app: &App, editor: &Editor) {
    let focus = format!(" [field: {}]", editor.field.label());
    let title = if editor.is_dirty() {
        format!("{} *{focus}", editor.title())
    } else {
        format!("{}{focus}", editor.title())
    };
    let (fields, side) = editor_panes(area);
    let (lines, _) = editor_lines(editor, app.theme);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((editor.scroll, 0)),
        fields,
    );
    let info = editor_side_lines(editor, app.theme);
    frame.render_widget(
        Paragraph::new(Text::from(info))
            .block(block("Draft checks", app.theme))
            .wrap(Wrap { trim: false }),
        side,
    );
}

fn text_field_value(editor: &Editor, field: Field) -> String {
    match field {
        Field::Name => editor.draft.name.clone(),
        Field::Executable => editor.draft.executable.clone(),
        Field::Description => editor.draft.description.clone(),
        Field::WorkingDirectory => editor.draft.working_directory.clone(),
        _ => String::new(),
    }
}

fn input_spans(input: &crate::input::TextInput, theme: Theme) -> Vec<Span<'static>> {
    let (before, after) = input.split_at_cursor();
    let mut spans = vec![span(text::one_line(&before), Style::default())];
    let mut after_chars = after.chars();
    match after_chars.next() {
        Some(character) => {
            spans.push(span(character.to_string(), theme.cursor()));
        }
        None => spans.push(span(" ", theme.cursor())),
    }
    spans.push(span(text::one_line(after_chars.as_str()), Style::default()));
    spans
}

fn field_prefix(selected: bool) -> &'static str {
    if selected {
        "> "
    } else {
        "  "
    }
}

fn editor_lines(editor: &Editor, theme: Theme) -> (Vec<Line<'static>>, usize) {
    let mut lines = Vec::new();
    let mut selected_line = 0;
    if let Some(error) = &editor.error {
        lines.push(line(vec![span(
            format!(
                "! {}: {}",
                error.field.map(Field::label).unwrap_or("record"),
                text::one_line(&error.message)
            ),
            theme.error(),
        )]));
    }
    for field in visible_fields(editor.advanced) {
        let selected = editor.field == field;
        if selected {
            selected_line = lines.len();
        }
        match field {
            Field::Name | Field::Executable | Field::Description | Field::WorkingDirectory => {
                let mut spans = vec![
                    span(field_prefix(selected), theme.accent()),
                    span(format!("{}: ", field.label()), theme.label()),
                ];
                if selected {
                    spans.extend(input_spans(&editor.input, theme));
                } else {
                    spans.push(span(
                        text::one_line(&text_field_value(editor, field)),
                        Style::default(),
                    ));
                }
                lines.push(line(spans));
            }
            Field::TargetType => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span("Target type: ", theme.label()),
                    span(
                        format!(
                            "{}  [left/right to change]",
                            target_type_label(&editor.draft.target_type)
                        ),
                        Style::default(),
                    ),
                ]));
            }
            Field::FixedArgs => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        format!("Fixed args ({}):", editor.draft.fixed_args.len()),
                        theme.label(),
                    ),
                    span("  a add  d delete  J/K reorder  Enter edit", theme.muted()),
                ]));
                if editor.draft.fixed_args.is_empty() {
                    lines.push(line(vec![span("    (none)", theme.muted())]));
                }
                for (index, argument) in editor.draft.fixed_args.iter().enumerate() {
                    let row_selected = selected && index == editor.cursor;
                    let style = if row_selected {
                        theme.selected()
                    } else {
                        Style::default()
                    };
                    let value = if argument.is_empty() {
                        "(empty string)".to_string()
                    } else {
                        text::one_line(argument)
                    };
                    lines.push(line(vec![
                        span(format!("    [{index}] "), theme.muted()),
                        span(value, style),
                    ]));
                }
                if selected && editor.field == Field::FixedArgs {
                    if let Some(input) = &editor.list_input {
                        let mut spans = vec![span("    edit: ", theme.accent())];
                        spans.extend(input_spans(input, theme));
                        lines.push(line(spans));
                    }
                }
            }
            Field::PassArgs => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        format!(
                            "{} Pass user args  [Space/Enter toggle]",
                            theme.checkbox(editor.draft.pass_args)
                        ),
                        theme.label(),
                    ),
                ]));
            }
            Field::Shells => {
                let choices = editor.shell_editor_choices();
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span("Shells:", theme.label()),
                    span("  Space toggle", theme.muted()),
                ]));
                for (index, shell) in choices.iter().enumerate() {
                    let checked = editor.draft.shells.contains(shell);
                    let row_selected = selected && index == editor.shell_cursor;
                    let state = editor
                        .shell_choice_states
                        .get(shell)
                        .map(|state| state.label())
                        .unwrap_or("[not checked]");
                    lines.push(line(vec![
                        span(
                            format!("    {} ", theme.checkbox(checked)),
                            Style::default(),
                        ),
                        span(
                            shell_label(shell),
                            if row_selected {
                                theme.selected()
                            } else if checked {
                                theme.accent()
                            } else {
                                theme.muted()
                            },
                        ),
                        span(format!("  {state}"), theme.muted()),
                    ]));
                }
            }
            Field::Tags => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        format!("Tags ({}):", editor.draft.tags.len()),
                        theme.label(),
                    ),
                    span("  a add  d delete  J/K reorder  Enter edit", theme.muted()),
                ]));
                if editor.draft.tags.is_empty() {
                    lines.push(line(vec![span("    (none)", theme.muted())]));
                }
                for (index, tag) in editor.draft.tags.iter().enumerate() {
                    let row_selected = selected && index == editor.cursor;
                    lines.push(line(vec![
                        span(format!("    [{index}] "), theme.muted()),
                        span(
                            text::one_line(tag),
                            if row_selected {
                                theme.selected()
                            } else {
                                Style::default()
                            },
                        ),
                    ]));
                }
                if selected && editor.field == Field::Tags {
                    if let Some(input) = &editor.list_input {
                        let mut spans = vec![span("    edit: ", theme.accent())];
                        spans.extend(input_spans(input, theme));
                        lines.push(line(spans));
                    }
                }
            }
            Field::Environment => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        format!(
                            "Environment ({} keys, values masked):",
                            editor.draft.environment.len()
                        ),
                        theme.label(),
                    ),
                    span("  a add  d delete  Enter edit value", theme.muted()),
                ]));
                if editor.draft.environment.is_empty() {
                    lines.push(line(vec![span("    (none)", theme.muted())]));
                }
                for (index, (key, value)) in editor.draft.environment.iter().enumerate() {
                    let row_selected = selected && index == editor.cursor;
                    let style = if row_selected {
                        theme.selected()
                    } else {
                        Style::default()
                    };
                    lines.push(line(vec![
                        span(format!("    [{index}] "), theme.muted()),
                        span(
                            format!(
                                "{}={}",
                                if key.is_empty() {
                                    "(empty key)".to_string()
                                } else {
                                    text::one_line(key)
                                },
                                text::mask_value(value)
                            ),
                            style,
                        ),
                    ]));
                }
                if selected && editor.field == Field::Environment {
                    if let Some(input) = &editor.list_input {
                        let mut spans = vec![span(
                            if editor.list_input_stage == crate::model::ListInputStage::EnvKey {
                                "    edit key: "
                            } else {
                                "    edit value (visible only while editing): "
                            },
                            theme.accent(),
                        )];
                        spans.extend(input_spans(input, theme));
                        lines.push(line(spans));
                    }
                }
            }
            Field::PathMode => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span("Path mode: ", theme.label()),
                    span(
                        match editor.draft.path_mode {
                            aliasmgr_core::model::PathMode::Absolute => "absolute",
                            aliasmgr_core::model::PathMode::RelativeToWorkingDirectory => {
                                "relative_to_working_directory"
                            }
                        }
                        .to_string(),
                        Style::default(),
                    ),
                    span("  [Space toggle]", theme.muted()),
                ]));
            }
            Field::RestrictionMode => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span("Restriction: ", theme.label()),
                    span(
                        match editor.draft.restriction_mode {
                            None => "none",
                            Some(aliasmgr_core::model::RestrictionMode::Whitelist) => "whitelist",
                            Some(aliasmgr_core::model::RestrictionMode::Blacklist) => "blacklist",
                        }
                        .to_string(),
                        Style::default(),
                    ),
                    span("  [left/right to change]", theme.muted()),
                ]));
            }
            Field::RestrictionPaths => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        format!(
                            "Restriction paths ({}):",
                            editor.draft.restriction_paths.len()
                        ),
                        theme.label(),
                    ),
                ]));
                for (index, path) in editor.draft.restriction_paths.iter().enumerate() {
                    let row_selected = selected && index == editor.cursor;
                    lines.push(line(vec![
                        span(format!("    [{index}] "), theme.muted()),
                        span(
                            if path.is_empty() {
                                "(empty)".to_string()
                            } else {
                                text::one_line(path)
                            },
                            if row_selected {
                                theme.selected()
                            } else {
                                Style::default()
                            },
                        ),
                    ]));
                }
                if selected && editor.field == Field::RestrictionPaths {
                    if let Some(input) = &editor.list_input {
                        let mut spans = vec![span("    edit: ", theme.accent())];
                        spans.extend(input_spans(input, theme));
                        lines.push(line(spans));
                    }
                }
            }
        }
    }
    lines.push(line(vec![span(
        if editor.advanced {
            "F3 hide advanced fields"
        } else {
            "F3 show advanced fields (working dir, env, path mode, restriction)"
        },
        theme.muted(),
    )]));
    (lines, selected_line)
}

fn editor_side_lines(editor: &Editor, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    lines.push(line(vec![span("argv preview", theme.title())]));
    lines.push(line(vec![span(
        "one element per line; | is not involved",
        theme.muted(),
    )]));
    match editor.draft.argv_preview(&editor.base) {
        Ok(argv) => {
            for (index, value) in argv.iter().enumerate() {
                lines.push(line(vec![
                    span(format!("{index}: "), theme.muted()),
                    if value.is_empty() {
                        span("(empty string)", theme.warning())
                    } else {
                        span(text::one_line(value), Style::default())
                    },
                ]));
            }
        }
        Err(error) => lines.push(line(vec![span(
            format!(
                "! {}: {}",
                error.field.map(Field::label).unwrap_or("record"),
                text::one_line(&error.message)
            ),
            theme.error(),
        )])),
    }
    lines.push(Line::default());
    lines.push(line(vec![span("target semantics", theme.title())]));
    lines.push(line(vec![span(
        target_type_semantics(&editor.draft.target_type).to_string(),
        theme.muted(),
    )]));
    lines.push(Line::default());
    match editor.validate_now() {
        Ok(_) => lines.push(line(vec![span(
            "[ok] core validate_alias accepts this draft",
            theme.success(),
        )])),
        Err(error) => lines.push(line(vec![span(
            format!(
                "! {}: {}",
                error.field.map(Field::label).unwrap_or("record"),
                text::one_line(&error.message)
            ),
            theme.error(),
        )])),
    }
    if let Some(revision) = editor.conflict_revision {
        lines.push(line(vec![span(
            format!("! conflict: stored revision is now {revision}"),
            theme.warning(),
        )]));
    }
    lines.push(Line::default());
    lines.push(line(vec![span(
        "Ctrl+S writes the database only.",
        theme.muted(),
    )]));
    lines.push(line(vec![span(
        "Sync and reload are separate, explicit steps.",
        theme.muted(),
    )]));
    lines
}

fn names_line(label: &str, names: &[String], theme: Theme) -> Option<Line<'static>> {
    if names.is_empty() {
        return None;
    }
    let shown = names
        .iter()
        .take(8)
        .map(|name| text::one_line(name))
        .collect::<Vec<_>>()
        .join(", ");
    let suffix = if names.len() > 8 {
        format!(", +{} more", names.len() - 8)
    } else {
        String::new()
    };
    Some(line(vec![
        span(format!("{label}: "), theme.label()),
        span(format!("{shown}{suffix}"), Style::default()),
    ]))
}

fn render_import(frame: &mut Frame, area: Rect, app: &App, state: &ImportState) {
    let title = match state.phase {
        ImportPhase::Input => "Import aliases",
        ImportPhase::Preview if state.busy => "Import preview (working)",
        ImportPhase::Preview => "Import preview",
        ImportPhase::Confirming => "Importing accepted records",
        ImportPhase::Result => "Import result",
    };
    let mut lines = Vec::new();
    let mut path_spans = vec![span("File: ", app.theme.label())];
    if state.phase == ImportPhase::Input {
        path_spans.extend(input_spans(&state.path_input, app.theme));
    } else {
        path_spans.push(span(
            state
                .path
                .as_ref()
                .map(|path| text::one_line(&path.display().to_string()))
                .unwrap_or_else(|| "(none)".to_string()),
            Style::default(),
        ));
    }
    lines.push(line(path_spans));
    lines.push(line(vec![
        span("Format: ", app.theme.label()),
        span(
            if state.path.is_some() {
                format!("{} (extension-based)", state.format())
            } else {
                ".toml => TOML, anything else => JSON".to_string()
            },
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("Conflict strategy: ", app.theme.label()),
        span(strategy_label(state.strategy).to_string(), Style::default()),
        span("  (c changes)", app.theme.muted()),
    ]));
    if state.busy {
        lines.push(Line::default());
        lines.push(line(vec![span(
            "Reading and validating in the background; nothing is written during preview.",
            app.theme.warning(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(Line::default());
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            app.theme.error(),
        )]));
    }
    if let Some(report) = &state.report {
        lines.push(Line::default());
        lines.push(line(vec![span(
            format!(
                "imported={} skipped={} unsupported={} warnings={}",
                report.imported.len(),
                report.skipped.len(),
                report.unsupported.len(),
                report.warnings.len()
            ),
            app.theme.title(),
        )]));
        for (label, names) in [
            ("Imported", &report.imported),
            ("Skipped", &report.skipped),
            ("Unsupported", &report.unsupported),
        ] {
            if let Some(value) = names_line(label, names, app.theme) {
                lines.push(value);
            }
        }
        if !report.warnings.is_empty() {
            lines.push(line(vec![span("Warnings:", app.theme.warning())]));
            for warning in &report.warnings {
                lines.push(line(vec![
                    span("  ! ", app.theme.warning()),
                    span(text::one_line(warning), Style::default()),
                ]));
            }
        }
        match state.phase {
            ImportPhase::Preview if !state.busy => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "Preview only: the database has not been changed. y imports the accepted records atomically.",
                    app.theme.warning(),
                )]));
            }
            ImportPhase::Preview => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "Refreshing the read-only preview...",
                    app.theme.warning(),
                )]));
            }
            ImportPhase::Confirming => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "Importing accepted records in one transaction...",
                    app.theme.warning(),
                )]));
            }
            ImportPhase::Result => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "Import committed in one transaction. Esc returns to the alias list.",
                    app.theme.success(),
                )]));
            }
            ImportPhase::Input => {}
        }
    } else if state.phase == ImportPhase::Input {
        lines.push(Line::default());
        lines.push(line(vec![span(
            "Enter previews imports/skips/warnings without writing. Esc cancels.",
            app.theme.muted(),
        )]));
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn render_export(frame: &mut Frame, area: Rect, app: &App, state: &ExportState) {
    let title = match state.phase {
        ExportPhase::Input => "Export aliases",
        ExportPhase::ConfirmOverwrite => "Export: overwrite?",
        ExportPhase::Result => "Export result",
    };
    let mut lines = Vec::new();
    let mut path_spans = vec![span("File: ", app.theme.label())];
    if state.phase == ExportPhase::Input {
        path_spans.extend(input_spans(&state.path_input, app.theme));
    } else {
        path_spans.push(span(
            state
                .path
                .as_ref()
                .map(|path| text::one_line(&path.display().to_string()))
                .unwrap_or_else(|| "(none)".to_string()),
            Style::default(),
        ));
    }
    lines.push(line(path_spans));
    lines.push(line(vec![
        span("Format: ", app.theme.label()),
        span(
            if state.path.is_some() {
                format!("{} (extension-based)", state.format())
            } else {
                ".toml => TOML, anything else => JSON".to_string()
            },
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("Scope: ", app.theme.label()),
        span(
            format!(
                "all aliases in the shared database ({} loaded)",
                app.snapshot.aliases.len()
            ),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![span(
        "Sensitive environment variables are omitted by core; values are never shown.",
        app.theme.muted(),
    )]));
    if state.busy {
        lines.push(Line::default());
        lines.push(line(vec![span(
            "Exporting in the background...",
            app.theme.warning(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(Line::default());
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            app.theme.error(),
        )]));
    }
    if state.busy {
        // The busy line above is sufficient; do not advertise actions that are
        // ignored while the worker owns the flow.
    } else {
        match state.phase {
            ExportPhase::Input => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "Enter exports after confirmation if the file exists. Esc cancels.",
                    app.theme.muted(),
                )]));
            }
            ExportPhase::ConfirmOverwrite => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    "The target file already exists. y overwrites it, n/Esc returns to the path.",
                    app.theme.warning(),
                )]));
            }
            ExportPhase::Result => {
                if let Some(summary) = &state.summary {
                    lines.push(Line::default());
                    lines.push(line(vec![span(
                        format!(
                            "Exported {} alias(es) as {} to {}.",
                            summary.count,
                            summary.format,
                            text::one_line(&summary.path.display().to_string())
                        ),
                        app.theme.success(),
                    )]));
                    lines.push(line(vec![span(
                        "Esc returns to the alias list.",
                        app.theme.muted(),
                    )]));
                }
            }
        }
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn render_settings(frame: &mut Frame, area: Rect, app: &App, state: &SettingsState) {
    let title = format!("Settings [field: {}]", state.field.label());
    let mut lines = vec![
        line(vec![
            span("Config dir: ", app.theme.label()),
            span(
                text::one_line(&state.config_dir.display().to_string()),
                Style::default(),
            ),
            span("  (fixed at startup)", app.theme.muted()),
        ]),
        line(vec![span(
            "Change the config root only by restarting with ALIASMGR_CONFIG_DIR or --config-dir.",
            app.theme.muted(),
        )]),
        line(vec![span(
            "These settings are shared with the CLI and GUI; config.toml is the only file written.",
            app.theme.muted(),
        )]),
        Line::default(),
    ];
    if let Some(error) = &state.error {
        lines.push(line(vec![span(
            format!(
                "! {}: {}",
                error
                    .field
                    .map(SettingsField::label)
                    .unwrap_or("config.toml"),
                text::one_line(&error.message)
            ),
            app.theme.error(),
        )]));
        lines.push(Line::default());
    }
    for field in SettingsField::ALL {
        let selected = state.field == field;
        let mut spans = vec![
            span(if selected { "> " } else { "  " }, app.theme.accent()),
            span(format!("{}: ", field.label()), app.theme.label()),
        ];
        if selected && field.is_text() {
            spans.extend(input_spans(&state.input, app.theme));
        } else {
            spans.push(span(
                text::one_line(&state.draft.display(field)),
                if selected {
                    app.theme.selected()
                } else {
                    Style::default()
                },
            ));
        }
        lines.push(line(spans));
    }
    lines.push(Line::default());
    lines.push(line(vec![span("Effects", app.theme.title())]));
    lines.push(line(vec![span(
        "  backups.rc_keep/generated_keep/db_keep and logs.keep_files apply to future rotations.",
        app.theme.muted(),
    )]));
    lines.push(line(vec![span(
        "  runtime.default_shell is saved to shared config but is not currently consumed by the CLI or this TUI.",
        app.theme.muted(),
    )]));
    lines.push(line(vec![span(
        "  runtime.language is the shared language mode (default en; CLI help and messages use it); this TUI interface is not localized yet.",
        app.theme.muted(),
    )]));
    lines.push(line(vec![span(
        "  allow_relative_paths is a shared config switch; the TUI does not gate its own input on it.",
        app.theme.muted(),
    )]));
    lines.push(line(vec![span(
        "  runtime.auto_sync runs one background sync after each successful TUI write; s remains the manual retry.",
        app.theme.muted(),
    )]));
    lines.push(line(vec![span(
        "  Shell integration panel: enabled intent, detection, loader status/path, path overrides, preview + apply.",
        app.theme.muted(),
    )]));
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn preview_lines(state: &PreviewState, theme: Theme) -> Vec<Line<'static>> {
    if let Some(error) = &state.error {
        vec![line(vec![span(
            format!("! preview unavailable: {}", text::one_line(error)),
            theme.error(),
        )])]
    } else {
        state
            .body
            .lines()
            .map(|line| Line::from(text::one_line(line)))
            .collect::<Vec<_>>()
    }
}

fn render_preview(frame: &mut Frame, area: Rect, app: &App, state: &PreviewState) {
    let shell = state.shell().map(shell_label).unwrap_or("-");
    let rows = app.preview_rows;
    let first_row = (state.scroll as usize + 1).min(rows);
    let last_row = (state.scroll as usize + app.preview_height).min(rows);
    let position = if rows == 0 {
        "rows 0/0".to_string()
    } else {
        format!("rows {first_row}-{last_row}/{rows}")
    };
    // Keep the mode and row labels before the (possibly long) alias name so a
    // narrow title can never hide which preview mode is active.
    let name = text::truncate_display(&state.alias.name, 24, app.theme.ascii);
    let title = format!(
        "Preview [{}] {}  {}  {}  (env masked)",
        shell,
        state.mode.label(),
        position,
        name
    );
    frame.render_widget(
        Paragraph::new(Text::from(preview_lines(state, app.theme)))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn doctor_lines(state: &DoctorState, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if state.busy {
        lines.push(line(vec![span(
            "Scanning read-only diagnostics...",
            theme.muted(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(line(vec![span(
            format!("! doctor failed: {}", text::one_line(error)),
            theme.error(),
        )]));
    }
    if !state.busy && state.findings.is_empty() && state.error.is_none() {
        lines.push(line(vec![span("No findings.", theme.success())]));
        lines.push(line(vec![span(
            "Press r to rescan, s to sync, Esc to go back.",
            theme.muted(),
        )]));
    }
    for (index, finding) in state.findings.iter().enumerate() {
        let (marker, style) = match finding.severity {
            "error" => ("[error]", theme.error()),
            "warning" => ("[warn]", theme.warning()),
            _ => ("[info]", theme.muted()),
        };
        let selected = index == state.selected;
        let mut spans = vec![
            span(if selected { "> " } else { "  " }, theme.accent()),
            span(format!("{marker} "), style),
        ];
        if let Some(shell) = &finding.shell {
            spans.push(span(format!("{}: ", shell_label(shell)), theme.label()));
        }
        spans.push(span(
            text::one_line(&finding.message),
            if selected {
                theme.selected()
            } else {
                Style::default()
            },
        ));
        spans.push(span(format!("  ({})", finding.code), theme.muted()));
        lines.push(line(spans));
        if let Some(action) = &finding.action {
            lines.push(line(vec![span(
                format!("      action: {}", text::one_line(action)),
                theme.success(),
            )]));
        }
        if let Some(detail) = &finding.detail {
            lines.push(line(vec![span(
                format!("      detail: {}", text::one_line(detail)),
                theme.muted(),
            )]));
        }
        lines.push(Line::default());
    }
    lines
}

fn render_doctor(frame: &mut Frame, area: Rect, app: &App, state: &DoctorState) {
    let position = if state.findings.is_empty() {
        "0/0".to_string()
    } else {
        format!("{}/{}", state.selected + 1, state.findings.len())
    };
    let rows = app.doctor_rows;
    let first_row = (state.scroll as usize + 1).min(rows);
    let last_row = (state.scroll as usize + app.doctor_height).min(rows);
    let range = if rows == 0 {
        "rows 0/0".to_string()
    } else {
        format!("rows {first_row}-{last_row}/{rows}")
    };
    let title = format!(
        "Doctor ({} findings) sel {position}  {range}",
        state.findings.len()
    );
    frame.render_widget(
        Paragraph::new(Text::from(doctor_lines(state, app.theme)))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn render_scroll(frame: &mut Frame, area: Rect, app: &App, state: &ScrollState, wrap: bool) {
    let lines = state
        .lines
        .iter()
        .map(|value| Line::from(value.clone()))
        .collect::<Vec<_>>();
    let paragraph = Paragraph::new(Text::from(lines))
        .block(block(&state.title, app.theme))
        .scroll((state.scroll, 0));
    let paragraph = if wrap {
        paragraph.wrap(Wrap { trim: false })
    } else {
        paragraph
    };
    frame.render_widget(paragraph, area);
}

fn render_sync_report(frame: &mut Frame, area: Rect, app: &App, state: &SyncReportState) {
    let title = format!(
        "{} (revision {})",
        match &state.auto {
            Some(reason) => format!("Auto-sync results after {reason}"),
            None if state.retry => "Sync retry results".to_string(),
            None => "Sync results".to_string(),
        },
        state.run.revision
    );
    let mut lines = Vec::new();
    for result in &state.run.results {
        let (marker, style) = match result.status {
            ShellStatus::Ok => ("[ok]", app.theme.success()),
            ShellStatus::Failed => ("[error]", app.theme.error()),
            ShellStatus::Stale => ("[warn]", app.theme.warning()),
            ShellStatus::LoaderMissing | ShellStatus::Unknown => ("[warn]", app.theme.warning()),
        };
        lines.push(line(vec![
            span(format!("{marker} "), style),
            span(
                format!("{}: {:?}", shell_label(&result.shell), result.status),
                style,
            ),
        ]));
        lines.push(line(vec![
            span("  generated: ", app.theme.label()),
            span(
                result.generated_path.display().to_string(),
                Style::default(),
            ),
        ]));
        lines.push(line(vec![
            span("  loader: ", app.theme.label()),
            span(
                if result.loader_installed {
                    "installed".to_string()
                } else {
                    format!(
                        "not installed{}",
                        result
                            .loader_error_code
                            .as_deref()
                            .map(|code| format!(" ({code})"))
                            .unwrap_or_default()
                    )
                },
                app.theme.muted(),
            ),
        ]));
        if let Some(error) = &result.error {
            lines.push(line(vec![span(format!("  ! {error}"), app.theme.error())]));
        }
        lines.push(line(vec![
            span("  reload: ", app.theme.label()),
            span(
                text::one_line(&sync::reload_command(&app.root, &result.shell)),
                Style::default(),
            ),
        ]));
        lines.push(Line::default());
    }
    lines.push(line(vec![span(
        "Reload is NOT executed automatically. Run the command above in this terminal.",
        app.theme.warning(),
    )]));
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let keys = footer_key_lines(app, area.width as usize);
    let (prefix, style) = match app.status.kind {
        StatusKind::Info => ("[info]", app.theme.muted()),
        StatusKind::Success => ("[ok]", app.theme.success()),
        StatusKind::Warning => ("[warn]", app.theme.warning()),
        StatusKind::Error => ("[error]", app.theme.error()),
    };
    let width = area.width as usize;
    let status = format!(
        "{prefix} {}{}",
        text::one_line(&app.status.text),
        app.busy_label()
            .map(|busy| format!("  |  busy: {busy}"))
            .unwrap_or_default()
    );
    let mut lines = keys
        .into_iter()
        .map(|line_text| line(vec![span(line_text, app.theme.muted())]))
        .collect::<Vec<_>>();
    lines.push(line(vec![span(
        text::truncate_display(&status, width, app.theme.ascii),
        style,
    )]));
    frame.render_widget(Paragraph::new(Text::from(lines)), area);
}

/// Wraps whole key tokens (never characters) into at most two lines so a
/// narrow footer never shows a truncated action such as `d ...`. Tokens are
/// already in priority order; anything that cannot fit is dropped whole.
fn footer_key_lines(app: &App, width: usize) -> Vec<String> {
    let raw = footer_keys(app);
    let tokens = raw
        .split("  ")
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>();
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for token in tokens {
        if lines.len() >= 2 {
            break;
        }
        let candidate = if current.is_empty() {
            token.to_string()
        } else {
            format!("{current}  {token}")
        };
        if text::display_width(&candidate) <= width || current.is_empty() {
            current = candidate;
        } else {
            lines.push(current);
            current = token.to_string();
        }
    }
    if lines.len() < 2 && !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn footer_keys(app: &App) -> String {
    if let Some(modal) = &app.modal {
        return match modal {
            Modal::ConfirmDelete { .. } => "y confirm delete   n/Esc cancel".to_string(),
            Modal::ConfirmQuit => "y discard and quit   n/Esc keep editing".to_string(),
            Modal::ConfirmDiscard => "y discard   n/Esc keep editing".to_string(),
            Modal::Rename { .. } => "type a new name   Enter rename   Esc cancel".to_string(),
            Modal::Deleted { .. } => "d/Esc discard draft   r recreate alias".to_string(),
            Modal::TagFilter { .. } => {
                "j/k move   Space toggle   c clear   Enter apply   Esc cancel".to_string()
            }
            Modal::Conflict { .. } => {
                "r reload latest   d discard draft   o overwrite (explicit)   Esc keep draft"
                    .to_string()
            }
            Modal::ShellNotice { .. } => {
                "j/k move   Enter re-enable/setup   i ignore session   d disable/dismiss   Esc close"
                    .to_string()
            }
            Modal::ShellPreflight { .. } => {
                "e enable/setup   Esc keep draft (not saved)".to_string()
            }
            Modal::Message { .. } => "Enter/Esc close".to_string(),
        };
    }
    match &app.screen {
        Screen::Browse if app.filter.active => {
            "type to search   Up/Down move   Enter apply   Esc clear".to_string()
        }
        Screen::Browse => {
            "Up/Down move  Enter detail  q quit  / search  n new  e edit  r rename  Space on/off  d delete  s sync  p preview  D doctor  I import  X export  S settings  ? help  R refresh".to_string()
        }
        Screen::Editor(_) => {
            "Tab field  Ctrl+S save  Esc cancel  Up/Down select  a add  d delete  J/K reorder  Enter edit  Space toggle  F3 advanced".to_string()
        }
        Screen::Preview(_) => {
            "f mode  j/k scroll  PgUp/PgDn  Home/End  Tab/[ ] shell  Esc back  q quit"
                .to_string()
        }
        Screen::Doctor(_) => {
            "j/k move  PgUp/PgDn  Home/End  s sync  r rescan  Esc back  q quit".to_string()
        }
        Screen::Help(_) => "j/k scroll  PgUp/PgDn  Home/End  Esc back  q quit".to_string(),
        Screen::SyncReport(_) => {
            "j/k scroll  PgUp/PgDn  r retry failed  Esc back  q quit".to_string()
        }
        Screen::Import(state) if state.busy => match state.phase {
            ImportPhase::Confirming => "import in progress...".to_string(),
            _ => "preview in progress...".to_string(),
        },
        Screen::Import(state) => match state.phase {
            ImportPhase::Input => "type a file path   Enter preview   Esc cancel".to_string(),
            ImportPhase::Preview => {
                "y import   c conflict strategy   j/k scroll   Esc cancel".to_string()
            }
            ImportPhase::Confirming => "import in progress...".to_string(),
            ImportPhase::Result => "j/k scroll   Esc back".to_string(),
        },
        Screen::Export(state) if state.busy => "export in progress...".to_string(),
        Screen::Export(state) => match state.phase {
            ExportPhase::Input => "type a file path   Enter export   Esc cancel".to_string(),
            ExportPhase::ConfirmOverwrite => "y overwrite   n/Esc back".to_string(),
            ExportPhase::Result => "j/k scroll   Esc back".to_string(),
        },
        Screen::Settings(_) => {
            "Tab field  Left/Right or Space toggle  Enter opens shell panel  Ctrl+S save  Esc cancel"
                .to_string()
        }
        Screen::ShellSetup(state) => {
            if state.origin() == crate::shell_setup_ui::SetupOrigin::Doctor {
                "j/k move  Space enable  Enter preview/apply  r rescan  q quit".to_string()
            } else {
                "j/k move  Space select  Enter preview/apply  e paths  c defaults  r rescan  q skip/back"
                    .to_string()
            }
        }
    }
}

fn render_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(modal) = &app.modal else {
        return;
    };
    let (title, lines) = modal_lines(modal, app, area);
    let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    let popup = Rect::new(x, y, width, height);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&format!("[modal] {title}"), app.theme))
            .wrap(Wrap { trim: false }),
        popup,
    );
}

fn diff_value(value: &str, ascii: bool) -> String {
    if value.is_empty() {
        "(empty)".to_string()
    } else {
        text::truncate_display(value, 48, ascii)
    }
}

fn restriction_text(restriction: &Option<aliasmgr_core::model::PathRestriction>) -> String {
    match restriction {
        Some(value) => format!("{}: {}", value.mode.as_str(), value.paths.join(", ")),
        None => "none".to_string(),
    }
}

/// Field-level diff for the conflict modal. Environment values are deliberately
/// never shown; only key additions/removals and a masked "changed" marker.
fn conflict_diff_lines(
    base: &AliasRecord,
    current: &AliasRecord,
    theme: Theme,
) -> Vec<Line<'static>> {
    let mut changes: Vec<(String, String, String)> = Vec::new();
    fn push(changes: &mut Vec<(String, String, String)>, label: &str, old: String, new: String) {
        if old != new {
            changes.push((label.to_string(), old, new));
        }
    }
    push(
        &mut changes,
        "name",
        base.name.clone(),
        current.name.clone(),
    );
    push(
        &mut changes,
        "description",
        base.description.clone(),
        current.description.clone(),
    );
    push(
        &mut changes,
        "target type",
        target_type_label(&base.target_type).to_string(),
        target_type_label(&current.target_type).to_string(),
    );
    push(
        &mut changes,
        "executable",
        base.executable.clone(),
        current.executable.clone(),
    );
    push(
        &mut changes,
        "fixed args",
        base.fixed_args.join(" | "),
        current.fixed_args.join(" | "),
    );
    push(
        &mut changes,
        "pass args",
        base.pass_args.to_string(),
        current.pass_args.to_string(),
    );
    push(
        &mut changes,
        "working dir",
        base.working_directory.clone().unwrap_or_default(),
        current.working_directory.clone().unwrap_or_default(),
    );
    let base_keys = base.environment.keys().cloned().collect::<Vec<_>>();
    let current_keys = current.environment.keys().cloned().collect::<Vec<_>>();
    if base_keys != current_keys || base.environment != current.environment {
        let added = current_keys
            .iter()
            .filter(|key| !base_keys.contains(key))
            .cloned()
            .collect::<Vec<_>>();
        let removed = base_keys
            .iter()
            .filter(|key| !current_keys.contains(key))
            .cloned()
            .collect::<Vec<_>>();
        fn short_keys(keys: &[String]) -> String {
            let shown = keys.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
            if keys.len() > 2 {
                format!("{shown}, +{} more", keys.len() - 2)
            } else {
                shown
            }
        }
        changes.push((
            "env".to_string(),
            "masked".to_string(),
            format!(
                "changed +[{}] -[{}]",
                short_keys(&added),
                short_keys(&removed)
            ),
        ));
    }
    push(
        &mut changes,
        "shells",
        base.shells
            .iter()
            .map(shell_label)
            .collect::<Vec<_>>()
            .join(", "),
        current
            .shells
            .iter()
            .map(shell_label)
            .collect::<Vec<_>>()
            .join(", "),
    );
    push(
        &mut changes,
        "tags",
        base.tags.join(", "),
        current.tags.join(", "),
    );
    push(
        &mut changes,
        "path mode",
        format!("{:?}", base.path_mode),
        format!("{:?}", current.path_mode),
    );
    push(
        &mut changes,
        "restriction",
        restriction_text(&base.restriction),
        restriction_text(&current.restriction),
    );
    push(
        &mut changes,
        "enabled",
        base.enabled.to_string(),
        current.enabled.to_string(),
    );
    if changes.is_empty() {
        return vec![line(vec![span(
            "  fields are identical; only revision/metadata changed",
            theme.muted(),
        )])];
    }
    changes
        .into_iter()
        .map(|(label, old, new)| {
            let ascii = theme.ascii;
            line(vec![
                span(format!("  {label}: "), theme.label()),
                span(
                    format!("{} -> {}", diff_value(&old, ascii), diff_value(&new, ascii)),
                    Style::default(),
                ),
            ])
        })
        .collect()
}

fn modal_lines(modal: &Modal, app: &App, area: Rect) -> (String, Vec<Line<'static>>) {
    let theme = app.theme;
    match modal {
        Modal::ConfirmDelete { alias } => {
            let shells = alias
                .shells
                .iter()
                .map(shell_label)
                .collect::<Vec<_>>()
                .join(", ");
            (
                "Delete alias".to_string(),
                vec![
                    line(vec![span(
                        format!("Delete \"{}\"?", text::one_line(&alias.name)),
                        theme.title(),
                    )]),
                    Line::default(),
                    line(vec![span(
                        format!(
                            "Affected shells ({}): {}",
                            alias.shells.len(),
                            shells
                        ),
                        theme.label(),
                    )]),
                    line(vec![span(
                        format!(
                            "Tombstones: retire \"{}\" for each affected shell at revision {}.",
                            text::one_line(&alias.name),
                            alias.revision.saturating_add(1)
                        ),
                        theme.muted(),
                    )]),
                    line(vec![span(
                        "Next sync removes the managed definitions; target executable/files are NOT deleted.",
                        theme.warning(),
                    )]),
                    Line::default(),
                    line(vec![span("y confirm    n/Esc cancel", theme.warning())]),
                ],
            )
        }
        Modal::ConfirmQuit => (
            "Unsaved changes".to_string(),
            vec![
                line(vec![span("The editor has unsaved changes.", theme.title())]),
                Line::default(),
                line(vec![span(
                    "y discard and quit    n/Esc keep editing",
                    theme.warning(),
                )]),
            ],
        ),
        Modal::ConfirmDiscard => (
            "Discard changes".to_string(),
            vec![
                line(vec![span("Discard the unsaved edit?", theme.title())]),
                Line::default(),
                line(vec![span(
                    "y discard    n/Esc keep editing",
                    theme.warning(),
                )]),
            ],
        ),
        Modal::Rename {
            alias,
            input,
            error,
        } => {
            let mut spans = vec![span("New name: ", theme.label())];
            spans.extend(input_spans(input, theme));
            let mut lines = vec![line(spans)];
            match error {
                Some(message) => lines.push(line(vec![span(
                    format!("! {}", text::one_line(message)),
                    theme.error(),
                )])),
                None => lines.push(line(vec![span(
                    "name accepted by core validation",
                    theme.success(),
                )])),
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                "Enter rename    Esc cancel. The old name is retired for its shells.",
                theme.muted(),
            )]));
            (format!("Rename {}", text::one_line(&alias.name)), lines)
        }
        Modal::Deleted { name } => (
            "Record deleted elsewhere".to_string(),
            vec![
                line(vec![span(
                    format!("{} was deleted in another front end.", text::one_line(name)),
                    theme.warning(),
                )]),
                Line::default(),
                line(vec![span(
                    "The draft is NOT saved. Choose explicitly:",
                    theme.title(),
                )]),
                line(vec![span("d discard the draft and go back", theme.muted())]),
                line(vec![span(
                    "r recreate the alias from this draft",
                    theme.warning(),
                )]),
                Line::default(),
                line(vec![span("Esc/D discard", theme.muted())]),
            ],
        ),
        Modal::TagFilter { entries, cursor } => {
            let mut lines = Vec::new();
            let visible = area.height.saturating_sub(6).max(1) as usize;
            let start = cursor.saturating_sub(visible.saturating_sub(1));
            for (index, (tag, checked)) in entries.iter().enumerate().skip(start).take(visible) {
                let selected = index == *cursor;
                lines.push(line(vec![
                    span(if selected { "> " } else { "  " }, theme.accent()),
                    span(
                        format!("{} {}", theme.checkbox(*checked), text::one_line(tag)),
                        if selected {
                            theme.selected()
                        } else {
                            Style::default()
                        },
                    ),
                ]));
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                "Space toggle   c clear   Enter apply   Esc cancel",
                theme.muted(),
            )]));
            ("Tag filter".to_string(), lines)
        }
        Modal::Conflict { base, current } => {
            let mut lines = vec![
                line(vec![span(
                    format!(
                        "{} was modified in another front end (revision {}).",
                        text::one_line(&current.name),
                        current.revision
                    ),
                    theme.warning(),
                )]),
                Line::default(),
                line(vec![span(
                    "Changed fields (stored -> external):",
                    theme.title(),
                )]),
            ];
            lines.extend(conflict_diff_lines(base, current, theme));
            lines.push(Line::default());
            lines.push(line(vec![span(
                "Your draft is NOT saved. Choose explicitly:",
                theme.title(),
            )]));
            lines.push(line(vec![span(
                "r reload latest (discards draft)",
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                "d discard draft and go back",
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                "o overwrite with this draft (explicit)",
                theme.warning(),
            )]));
            lines.push(Line::default());
            lines.push(line(vec![span(
                "Esc keep editing without saving",
                theme.muted(),
            )]));
            ("Record changed elsewhere".to_string(), lines)
        }
        Modal::ShellNotice { notices, cursor } => {
            let mut lines = vec![
                line(vec![span(
                    "Shell integration needs attention (one-time notice).",
                    theme.title(),
                )]),
                Line::default(),
            ];
            for (index, notice) in notices.iter().enumerate() {
                let selected = index == *cursor;
                let label = match notice.kind {
                    crate::app::ShellNoticeKind::InvalidEnabled => format!(
                        "{} integration is invalid: loader missing/unavailable or executable gone",
                        notice.shell.label()
                    ),
                    crate::app::ShellNoticeKind::NewlyDetected => {
                        format!("{} was detected but is not enabled", notice.shell.label())
                    }
                };
                lines.push(line(vec![
                    span(if selected { "> " } else { "  " }, theme.accent()),
                    span(
                        label,
                        if selected {
                            theme.selected()
                        } else {
                            Style::default()
                        },
                    ),
                ]));
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                "Enter/r re-enable (opens the setup preview)   i ignore this session",
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                "d disable (invalid) / dismiss (newly detected), persisted in config.toml",
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                "Esc close for this session",
                theme.muted(),
            )]));
            ("Shell integration".to_string(), lines)
        }
        Modal::ShellPreflight { problems, .. } => {
            let mut lines = vec![line(vec![span(
                "Not saved: a target shell cannot load this alias yet.",
                theme.warning(),
            )])];
            lines.push(Line::default());
            for problem in problems {
                lines.push(line(vec![span(
                    format!(
                        "{}: {}",
                        problem.kind.label(),
                        text::one_line(&problem.message)
                    ),
                    theme.error(),
                )]));
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                "The draft is kept. e/Enter opens the shared enable/setup flow.",
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                "Esc keeps the draft without saving.",
                theme.muted(),
            )]));
            ("Shell preflight blocked the save".to_string(), lines)
        }
        Modal::Message { title, lines } => (
            title.clone(),
            lines
                .iter()
                .map(|value| Line::from(value.clone()))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, StatusKind};
    use crate::theme::Theme;
    use aliasmgr_core::{
        doctor::DoctorFinding,
        model::{AliasRecord, PathMode},
        service::AliasService,
        storage::Database,
        sync::SyncRun,
    };
    use ratatui::{backend::TestBackend, Terminal};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "aliasmgr-tui-ui-{label}-{}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.shells.enabled = vec!["bash".into()];
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.runtime.auto_sync = false;
        config.save(&paths).unwrap();
        aliasmgr_core::integration::install_loader(&paths, "bash").unwrap();
        root
    }

    fn test_app(label: &str) -> (PathBuf, App) {
        let root = temp_root(label);
        let mut app = App::new(root.clone()).unwrap();
        app.theme = Theme::color();
        (root, app)
    }

    fn seed(app: &App, name: &str, executable: &str) -> AliasRecord {
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: name.into(),
                executable: executable.into(),
                fixed_args: vec!["status".into()],
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap()
    }

    fn render_string(app: &mut App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut output = String::new();
        for y in 0..height {
            for x in 0..width {
                output.push_str(buffer[(x, y)].symbol());
            }
            output.push('\n');
        }
        output
    }

    #[test]
    fn wrapped_row_count_accounts_for_spaces_wide_chars_and_long_tokens() {
        let width = 10;
        assert_eq!(super::wrapped_text_rows("short", width), 1);
        assert_eq!(super::wrapped_text_rows("one two three four", width), 2);
        // A long unbroken token is broken into width-sized rows.
        assert_eq!(super::wrapped_text_rows(&"x".repeat(25), width), 3);
        // CJK cells count as two.
        assert_eq!(super::wrapped_text_rows("中文中文中文", width), 2);
        let lines = vec![Line::from("one two three four"), Line::from("short")];
        assert_eq!(super::wrapped_rows(&lines, width), 3);
        assert_eq!(super::wrapped_rows(&[], width), 0);
    }

    #[test]
    fn busy_import_and_export_footers_hide_ignored_actions() {
        let (root, mut app) = test_app("busy-footer");
        app.screen = Screen::Import(crate::import_export::ImportState {
            path_input: crate::input::TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: crate::import_export::ImportPhase::Preview,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("preview in progress"), "{rendered}");
        assert!(!rendered.contains("y import"), "{rendered}");
        assert!(!rendered.contains("c conflict strategy"), "{rendered}");

        app.screen = Screen::Export(crate::import_export::ExportState {
            path_input: crate::input::TextInput::new("out.json"),
            path: Some(PathBuf::from("out.json")),
            phase: crate::import_export::ExportPhase::Input,
            summary: None,
            error: None,
            busy: true,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("export in progress"), "{rendered}");
        assert!(!rendered.contains("Enter export"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_confirming_phase_renders_write_specific_title_and_footer() {
        let (root, mut app) = test_app("import-confirming");
        app.screen = Screen::Import(crate::import_export::ImportState {
            path_input: crate::input::TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: crate::import_export::ImportPhase::Confirming,
            report: None,
            error: None,
            busy: true,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(
            rendered.contains("Importing accepted records"),
            "{rendered}"
        );
        assert!(rendered.contains("import in progress"), "{rendered}");
        assert!(
            !rendered.contains("Refreshing the read-only preview"),
            "{rendered}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_preview_render_shows_counts_warnings_and_no_secret_values() {
        let (root, mut app) = test_app("import-render");
        app.screen = Screen::Import(crate::import_export::ImportState {
            path_input: crate::input::TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: crate::import_export::ImportPhase::Preview,
            report: Some(data::ImportReportSummary {
                imported: vec!["gs".into()],
                skipped: vec!["taken".into()],
                unsupported: vec![],
                warnings: vec![
                    "sensitive environment variable omitted: TOKEN".into(),
                    "name conflict skipped: taken".into(),
                ],
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
                path: PathBuf::from("in.json"),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            }),
            error: None,
            busy: false,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Import preview"), "{rendered}");
        assert!(rendered.contains("imported=1"), "{rendered}");
        assert!(rendered.contains("skipped=1"), "{rendered}");
        assert!(rendered.contains("warnings=2"), "{rendered}");
        assert!(
            rendered.contains("sensitive environment variable omitted"),
            "{rendered}"
        );
        assert!(
            rendered.contains("database has not been changed"),
            "{rendered}"
        );
        assert!(!rendered.contains("hunter2"), "{rendered}");
        assert!(rendered.contains("y import"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn export_overwrite_and_result_render_paths_and_counts() {
        let (root, mut app) = test_app("export-render");
        let path = PathBuf::from("out.json");
        app.screen = Screen::Export(crate::import_export::ExportState {
            path_input: crate::input::TextInput::new(path.to_string_lossy()),
            path: Some(path.clone()),
            phase: crate::import_export::ExportPhase::ConfirmOverwrite,
            summary: None,
            error: None,
            busy: false,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(
            rendered.contains("target file already exists") || rendered.contains("already exists"),
            "{rendered}"
        );
        assert!(rendered.contains("y overwrite"), "{rendered}");
        assert!(rendered.contains("out.json"), "{rendered}");

        app.screen = Screen::Export(crate::import_export::ExportState {
            path_input: crate::input::TextInput::new(path.to_string_lossy()),
            path: Some(path.clone()),
            phase: crate::import_export::ExportPhase::Result,
            summary: Some(data::ExportSummary {
                count: 7,
                path,
                format: "JSON",
            }),
            error: None,
            busy: false,
            scroll: 0,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Exported 7 alias(es)"), "{rendered}");
        assert!(rendered.contains("JSON"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_render_shows_fixed_config_dir_fields_errors_and_effects() {
        let (root, mut app) = test_app("settings-render");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('S'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 34);
        assert!(rendered.contains("Config dir:"), "{rendered}");
        assert!(rendered.contains("fixed at startup"), "{rendered}");
        assert!(rendered.contains("runtime.default_shell"), "{rendered}");
        assert!(rendered.contains("backups.rc_keep"), "{rendered}");
        assert!(rendered.contains("Ctrl+S save"), "{rendered}");
        assert!(rendered.contains("> runtime.default_shell"), "{rendered}");

        if let Screen::Settings(state) = &mut app.screen {
            state.error = Some(crate::settings::SettingsError::new(
                Some(SettingsField::Language),
                "unsupported language: fr",
            ));
        }
        let rendered = render_string(&mut app, 100, 34);
        assert!(rendered.contains("runtime.language"), "{rendered}");
        assert!(rendered.contains("unsupported language"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn footer_keys_wrap_whole_tokens_and_status_stays_readable() {
        let (root, mut app) = test_app("footer-wrap");
        seed(&app, "gs", "tool");
        app.reload();
        app.set_status(StatusKind::Info, "status message stays readable");
        for (width, height) in [(80, 24), (120, 40)] {
            let rendered = render_string(&mut app, width, height);
            assert!(
                rendered.contains("d delete"),
                "{}x{}: {rendered}",
                width,
                height
            );
            assert!(
                rendered.contains("q quit"),
                "{}x{}: {rendered}",
                width,
                height
            );
            assert!(
                rendered.contains("status message stays readable"),
                "{}x{}: {rendered}",
                width,
                height
            );
            assert!(
                !rendered.contains("d ..."),
                "{}x{}: {rendered}",
                width,
                height
            );
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ascii_mode_uses_only_plus_dash_pipe_borders() {
        let (root, mut app) = test_app("ascii");
        app.theme = Theme::ascii_only();
        seed(&app, "gs", "tool");
        app.reload();
        let rendered = render_string(&mut app, 80, 24);
        for glyph in ["+", "-", "|"] {
            assert!(rendered.contains(glyph), "missing {glyph}: {rendered}");
        }
        for unicode in ["╭", "╮", "╰", "╯", "│", "─", "┌", "┐", "└", "┘"] {
            assert!(!rendered.contains(unicode), "unicode {unicode}: {rendered}");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn focus_is_marked_for_list_detail_editor_field_and_modal() {
        let (root, mut app) = test_app("focus");
        seed(&app, "gs", "tool");
        app.reload();
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("focus: list"), "{rendered}");
        assert!(rendered.contains("refreshed "), "{rendered}");
        assert!(rendered.contains("[focus]"), "{rendered}");

        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Tab,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("focus: detail"), "{rendered}");
        assert!(rendered.contains("Detail"), "{rendered}");

        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('e'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("focus: field Name"), "{rendered}");
        assert!(rendered.contains("field: Name"), "{rendered}");
        assert!(rendered.contains("> Name:"), "{rendered}");

        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Tab,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("focus: field Target type"), "{rendered}");

        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("focus: modal"), "{rendered}");
        assert!(rendered.contains("[modal] Delete alias"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn short_preview_and_doctor_report_exact_row_counts() {
        let (root, mut app) = test_app("short-rows");
        app.screen = Screen::Preview(PreviewState {
            alias: Box::new(AliasRecord {
                name: "short".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }),
            shells: vec![ShellKind::Bash],
            index: 0,
            body: "one\ntwo".to_string(),
            error: None,
            scroll: 0,
            mode: crate::app::PreviewMode::Alias,
        });
        let rendered = render_string(&mut app, 80, 24);
        assert_eq!(app.preview_rows, 2);
        assert!(rendered.contains("rows 1-2/2"), "{rendered}");
        assert!(!rendered.contains("rows 1-17/17"), "{rendered}");

        if let Screen::Preview(state) = &mut app.screen {
            state.body.clear();
            state.error = None;
        }
        let rendered = render_string(&mut app, 80, 24);
        assert_eq!(app.preview_rows, 0);
        assert!(rendered.contains("rows 0/0"), "{rendered}");

        app.screen = Screen::Doctor(DoctorState {
            findings: vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "test",
                message: "short finding".into(),
                action: None,
                detail: None,
            }],
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let rendered = render_string(&mut app, 80, 24);
        assert_eq!(app.doctor_rows, 2);
        assert!(rendered.contains("1/1"), "{rendered}");
        assert!(rendered.contains("rows 1-2/2"), "{rendered}");
        assert!(!rendered.contains("rows 1-17/17"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn long_preview_names_keep_mode_rows_and_footer_label_visible() {
        let (root, mut app) = test_app("long-preview-name");
        app.screen = Screen::Preview(PreviewState {
            alias: Box::new(AliasRecord {
                name: "a".repeat(60),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }),
            shells: vec![ShellKind::Bash],
            index: 0,
            body: "definition".to_string(),
            error: None,
            scroll: 0,
            mode: crate::app::PreviewMode::Alias,
        });
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("alias definition"), "{rendered}");
        assert!(rendered.contains("rows 1-1/1"), "{rendered}");
        assert!(rendered.contains("f mode"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn list_preview_and_doctor_show_scroll_positions() {
        let (root, mut app) = test_app("positions");
        for index in 0..50 {
            AliasService::new(&app.database)
                .create(AliasRecord {
                    name: format!("a{index:02}"),
                    executable: "tool".into(),
                    shells: vec![ShellKind::Bash],
                    ..Default::default()
                })
                .unwrap();
        }
        app.reload();
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("1/50"), "{rendered}");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("50/50"), "{rendered}");

        let body = (0..100)
            .map(|index| format!("line {index}\n"))
            .collect::<String>();
        app.screen = Screen::Preview(PreviewState {
            alias: Box::new(AliasRecord {
                name: "a00".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }),
            shells: vec![ShellKind::Bash],
            index: 0,
            body,
            error: None,
            scroll: 0,
            mode: crate::app::PreviewMode::Alias,
        });
        let rendered = render_string(&mut app, 80, 24);
        let total = app.preview_rows;
        assert!(rendered.contains("rows 1-"), "{rendered}");
        assert!(rendered.contains(&format!("/{total}")), "{rendered}");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(
            rendered.contains(&format!("-{total}/{total}")),
            "{rendered}"
        );

        let findings = (0..20)
            .map(|index| DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "test",
                message: format!("finding {index}"),
                action: None,
                detail: None,
            })
            .collect::<Vec<_>>();
        app.screen = Screen::Doctor(DoctorState {
            findings,
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("sel 1/20"), "{rendered}");
        let total = app.doctor_rows;
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(
            rendered.contains(&format!("-{total}/{total}")),
            "{rendered}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_impact_lists_shells_and_never_target_files() {
        let (root, mut app) = test_app("delete-impact");
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: "multi".into(),
                executable: "/srv/tool".into(),
                shells: vec![ShellKind::Bash, ShellKind::Zsh],
                ..Default::default()
            })
            .unwrap();
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Affected shells (2)"), "{rendered}");
        assert!(rendered.contains("bash"), "{rendered}");
        assert!(rendered.contains("zsh"), "{rendered}");
        assert!(rendered.contains("Tombstones"), "{rendered}");
        assert!(rendered.contains("NOT deleted"), "{rendered}");

        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        AliasService::new(&app.database).delete("multi").unwrap();
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: "single".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            })
            .unwrap();
        app.reload();
        let position = app
            .snapshot
            .aliases
            .iter()
            .position(|alias| alias.name == "single")
            .unwrap();
        app.selected = app
            .visible
            .iter()
            .position(|index| *index == position)
            .unwrap();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Affected shells (1)"), "{rendered}");
        assert!(rendered.contains("bash"), "{rendered}");
        assert!(!rendered.contains("zsh"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn conflict_modal_shows_field_diff_and_masks_environment_values() {
        let (root, mut app) = test_app("conflict-diff");
        let alias = seed(&app, "gs", "tool");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('e'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let other = Database::open(root.join("aliases.db")).unwrap();
        let mut external = alias.clone();
        external.description = "external description".into();
        external
            .environment
            .insert("TOKEN".into(), "secret-value".into());
        for key in ["A_KEY", "B_KEY", "C_KEY", "D_KEY"] {
            external
                .environment
                .insert(key.into(), format!("{key}-secret-value"));
        }
        AliasService::new(&other).update(external).unwrap();
        app.save_editor();
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        let rendered = render_string(&mut app, 100, 36);
        assert!(rendered.contains("Changed fields"), "{rendered}");
        assert!(rendered.contains("description:"), "{rendered}");
        assert!(
            rendered.contains("(empty) -> external description"),
            "{rendered}"
        );
        assert!(rendered.contains("env:"), "{rendered}");
        assert!(rendered.contains(": masked -> changed"), "{rendered}");
        assert!(rendered.contains("+3 more"), "{rendered}");
        assert!(!rendered.contains("secret-value"), "{rendered}");
        assert!(rendered.contains("reload latest"), "{rendered}");
        assert!(rendered.contains("overwrite"), "{rendered}");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn conflict_modal_reports_identical_fields_and_deleted_records() {
        let (root, mut app) = test_app("conflict-identical");
        let alias = seed(&app, "gs", "tool");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('e'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let other = Database::open(root.join("aliases.db")).unwrap();
        // Same fields, newer revision.
        AliasService::new(&other).update(alias.clone()).unwrap();
        app.save_editor();
        let rendered = render_string(&mut app, 100, 36);
        assert!(rendered.contains("fields are identical"), "{rendered}");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (root, mut app) = test_app("conflict-deleted");
        let _alias = seed(&app, "gs", "tool");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('e'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let other = Database::open(root.join("aliases.db")).unwrap();
        AliasService::new(&other).delete("gs").unwrap();
        app.save_editor();
        let rendered = render_string(&mut app, 100, 36);
        assert!(rendered.contains("Record deleted elsewhere"), "{rendered}");
        assert!(rendered.contains("recreate"), "{rendered}");
        assert!(!rendered.contains("Changed fields"), "{rendered}");
        drop(other);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rename_modal_renders_live_validation_errors() {
        let (root, mut app) = test_app("rename-live");
        seed(&app, "gs", "tool");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('r'),
            crossterm::event::KeyModifiers::NONE,
        ));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.set_value("bad name");
        }
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("invalid alias name"), "{rendered}");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.modal, Some(Modal::Rename { .. })));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_mode_is_labelled_and_sync_retry_title_is_distinct() {
        let (root, mut app) = test_app("labels");
        seed(&app, "gs", "tool");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('p'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("alias definition"), "{rendered}");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('f'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("whole shell file"), "{rendered}");

        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 1,
                results: Vec::new(),
            },
            scroll: 0,
            retry: true,
            auto: None,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Sync retry results"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn layout_switches_wide_narrow_and_too_small() {
        assert_eq!(
            browser_layout(Rect::new(0, 0, 120, 40)),
            BrowserLayout::Wide
        );
        assert_eq!(
            browser_layout(Rect::new(0, 0, 80, 24)),
            BrowserLayout::Narrow
        );
        assert_eq!(
            browser_layout(Rect::new(0, 0, 40, 15)),
            BrowserLayout::TooSmall
        );
        assert_eq!(
            browser_layout(Rect::new(0, 0, 79, 24)),
            BrowserLayout::TooSmall
        );
        assert_eq!(
            browser_layout(Rect::new(0, 0, 80, 18)),
            BrowserLayout::TooSmall
        );
        assert_eq!(
            browser_layout(Rect::new(0, 0, 119, 40)),
            BrowserLayout::Narrow
        );
    }

    #[test]
    fn too_small_terminal_renders_an_actionable_message_at_40x15() {
        let (root, mut app) = test_app("small");
        seed(&app, "gs", "git");
        app.reload();
        let rendered = render_string(&mut app, 40, 15);
        assert!(rendered.contains("Terminal too small"));
        assert!(rendered.contains("80x24"));
        // The app did not panic and no layout metrics were invented.
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn too_small_state_ignores_destructive_keys_and_clears_modals() {
        let (root, mut app) = test_app("too-small-guard");
        let alias = seed(&app, "gs", "git");
        app.reload();
        app.modal = Some(Modal::ConfirmDelete {
            alias: Box::new(alias.clone()),
        });
        // 80x23 is one row below the advertised 80x24 minimum.
        let rendered = render_string(&mut app, 80, 23);
        assert!(app.too_small);
        assert!(app.modal.is_none(), "invisible modal must be cleared");
        assert!(rendered.contains("Terminal too small"));
        assert!(rendered.contains("80x24"));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.modal.is_none());
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('y'),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert_eq!(app.snapshot.aliases.len(), 1);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.should_quit);

        // 80x24 is usable again.
        app.should_quit = false;
        let rendered = render_string(&mut app, 80, 24);
        assert!(!app.too_small);
        assert!(rendered.contains("gs"));

        // Ctrl+C in a dirty editor at the too-small size cannot arm an
        // invisible confirmation either.
        app.screen = Screen::Editor(Box::new(Editor::new(Some(&alias))));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "dirty".into();
        }
        let rendered = render_string(&mut app, 80, 23);
        assert!(app.too_small);
        assert!(rendered.contains("Terminal too small"));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('c'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        assert!(app.should_quit);
        assert!(app.modal.is_none());
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_scroll_uses_the_narrow_pane_height_and_wrapped_rows() {
        let (root, mut app) = test_app("editor-scroll");
        let alias = seed(&app, "gs", "git");
        app.reload();
        app.screen = Screen::Editor(Box::new(Editor::new(Some(&alias))));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.advanced = true;
            editor.set_field(Field::Tags);
            editor.draft.description = "short".into();
        }
        let _ = render_string(&mut app, 80, 24);
        let short_scroll = match &app.screen {
            Screen::Editor(editor) => editor.scroll,
            _ => panic!("editor"),
        };
        assert!(
            short_scroll > 0,
            "the selected Tags field is below an 11-row narrow viewport"
        );

        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.description = "wrapped description ".repeat(40);
        }
        let _ = render_string(&mut app, 80, 24);
        let long_scroll = match &app.screen {
            Screen::Editor(editor) => editor.scroll,
            _ => panic!("editor"),
        };
        assert!(
            long_scroll > short_scroll,
            "wrapped rows must push the selected field further down"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn empty_list_renders_create_hint() {
        let (root, mut app) = test_app("empty");
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("No aliases yet"));
        assert!(rendered.contains("Press n"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn list_renders_at_both_standard_sizes_with_cjk_and_long_paths() {
        let (root, mut app) = test_app("list");
        let mut alias = seed(&app, "gs", "git");
        alias.fixed_args = vec!["参数 一".into(), String::new()];
        alias.executable = "C:\\very\\long\\path\\with\\spaces\\工具.exe".into();
        alias.description = "中文描述 with a very long line that must not overflow".into();
        alias.tags = vec!["工作".into()];
        AliasService::new(&app.database).update(alias).unwrap();
        app.reload();
        for (width, height) in [(80, 24), (120, 40)] {
            let rendered = render_string(&mut app, width, height);
            assert!(rendered.contains("gs"));
            assert!(rendered.contains("[on]"));
            assert_eq!(rendered.lines().count(), height as usize);
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn detail_masks_environment_values_and_shows_four_layers() {
        let (root, mut app) = test_app("detail");
        let mut alias = AliasRecord {
            name: "secret".into(),
            executable: "git".into(),
            fixed_args: vec!["status".into(), "two words".into()],
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "hunter2".into());
        let saved = AliasService::new(&app.database).create(alias).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("secret"));
        assert!(rendered.contains("TOKEN=***"));
        assert!(!rendered.contains("hunter2"));
        assert!(rendered.contains("current shell"));
        assert!(rendered.contains("argv preview"));
        assert!(rendered.contains("generated"));
        assert!(rendered.contains("loader"));
        assert!(rendered.contains("Reload [bash]"));
        assert!(rendered.contains("two words"));
        let _ = saved;
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_renders_fields_empty_args_and_argv_preview() {
        let (root, mut app) = test_app("editor");
        let alias = seed(&app, "gs", "git");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('e'),
            crossterm::event::KeyModifiers::NONE,
        ));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.fixed_args = vec![String::new(), "with space".into()];
        }
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("Name"));
        assert!(rendered.contains("Fixed args"));
        assert!(rendered.contains("(empty string)"));
        assert!(rendered.contains("argv preview"));
        assert!(rendered.contains("with space"));
        assert!(rendered.contains("Ctrl+S"));
        let _ = alias;
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn status_and_modal_are_visible_as_text_without_colour() {
        let (root, mut app) = test_app("status");
        app.theme = Theme::mono();
        seed(&app, "gs", "git");
        app.reload();
        app.set_status(StatusKind::Error, "something failed");
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("[error] something failed"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn deletion_modal_renders_choices() {
        let (root, mut app) = test_app("modal");
        seed(&app, "gs", "git");
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('d'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("Delete alias"));
        assert!(rendered.contains("y confirm"));
        assert!(rendered.contains("n/Esc cancel"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_render_masks_environment_values() {
        let (root, mut app) = test_app("preview");
        let mut alias = AliasRecord {
            name: "secret".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "hunter2".into());
        AliasService::new(&app.database).create(alias).unwrap();
        app.reload();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('p'),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.screen, Screen::Preview(_)));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("env masked"));
        assert!(rendered.contains("***"));
        assert!(!rendered.contains("hunter2"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doctor_render_shows_findings_and_actions() {
        let (root, mut app) = test_app("doctor");
        seed(&app, "gs", "git");
        app.reload();
        app.screen = Screen::Doctor(DoctorState {
            findings: vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "loader_missing",
                message: "Shell Bash 加载块未安装".into(),
                action: Some("重新安装 Shell 集成".into()),
                detail: Some("profile: /tmp/.bashrc".into()),
            }],
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("[warn]"));
        assert!(rendered.contains("loader_missing"));
        assert!(rendered.contains("action:"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn sync_report_renders_reload_commands_and_never_claims_automatic_reload() {
        let (root, mut app) = test_app("sync-report");
        app.screen = Screen::SyncReport(SyncReportState {
            retry: false,
            auto: None,
            run: SyncRun {
                revision: 3,
                results: vec![aliasmgr_core::sync::ShellSyncOutcome {
                    shell: ShellKind::Bash,
                    status: ShellStatus::Ok,
                    error: None,
                    error_code: None,
                    generated_path: root.join("generated/bash.sh"),
                    loader_installed: true,
                    loader_error_code: None,
                }],
            },
            scroll: 0,
        });
        let rendered = render_string(&mut app, 120, 30);
        assert!(rendered.contains("reload: source"));
        assert!(rendered.contains("NOT executed automatically"));
        assert!(rendered.contains("[ok]"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn leftover_generated_file_does_not_make_the_header_claim_sync_needed() {
        let root = temp_root("orphan-header");
        std::fs::create_dir_all(root.join("generated")).unwrap();
        std::fs::write(
            root.join("generated/bash.sh"),
            "# Alias Manager\n# revision: 1\nghost() { true; }\n",
        )
        .unwrap();
        let mut app = App::new(root.clone()).unwrap();
        app.theme = Theme::color();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: up to date"), "{rendered}");

        // A shell_state-only shell with no file is not syncable either; it must
        // not make the header loop forever.
        app.database
            .upsert_shell_state(&aliasmgr_core::model::ShellState {
                shell: ShellKind::Bash,
                applied_revision: 0,
                file_checksum: String::new(),
                loader_installed: false,
                status: ShellStatus::Ok,
                last_error: None,
            })
            .unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: up to date"), "{rendered}");

        // Removing the leftover (the documented remedy) keeps it up to date.
        std::fs::remove_file(root.join("generated/bash.sh")).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: up to date"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn preview_end_reveals_the_last_wrapped_line() {
        let (root, mut app) = test_app("preview-end");
        let body = (0..100)
            .map(|index| format!("line {index} {}", "x".repeat(120)))
            .chain(std::iter::once("LAST_LINE".to_string()))
            .collect::<Vec<_>>()
            .join("\n");
        app.screen = Screen::Preview(PreviewState {
            alias: Box::new(AliasRecord {
                name: "gs".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }),
            shells: vec![ShellKind::Bash],
            index: 0,
            body,
            error: None,
            scroll: 0,
            mode: crate::app::PreviewMode::Alias,
        });
        let _ = render_string(&mut app, 80, 24);
        // The old line-count bound ignored wrapping and stopped far too early.
        assert!(app.preview_max_scroll > 83);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("LAST_LINE"), "{rendered}");
        let scroll = match &app.screen {
            Screen::Preview(state) => state.scroll,
            _ => panic!("preview"),
        };
        assert_eq!(scroll, app.preview_max_scroll);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Home,
            crossterm::event::KeyModifiers::NONE,
        ));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::PageDown,
            crossterm::event::KeyModifiers::NONE,
        ));
        let scroll = match &app.screen {
            Screen::Preview(state) => state.scroll,
            _ => panic!("preview"),
        };
        assert_eq!(scroll, app.preview_height as u16);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doctor_end_reveals_the_last_short_finding_without_overshoot() {
        let (root, mut app) = test_app("doctor-end");
        let findings = (0..20)
            .map(|index| DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "test",
                message: format!("finding {index}"),
                action: None,
                detail: None,
            })
            .collect::<Vec<_>>();
        app.screen = Screen::Doctor(DoctorState {
            findings,
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let _ = render_string(&mut app, 80, 24);
        // 20 findings x (marker + blank) = 40 rows, pane height 18: max 22.
        assert_eq!(app.doctor_max_scroll, 22);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::End,
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("finding 19"), "{rendered}");
        let scroll = match &app.screen {
            Screen::Doctor(state) => state.scroll,
            _ => panic!("doctor"),
        };
        assert_eq!(scroll, 22);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Home,
            crossterm::event::KeyModifiers::NONE,
        ));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::PageDown,
            crossterm::event::KeyModifiers::NONE,
        ));
        let scroll = match &app.screen {
            Screen::Doctor(state) => state.scroll,
            _ => panic!("doctor"),
        };
        assert_eq!(scroll, app.doctor_height as u16);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn header_tracks_content_after_edit_disable_and_sync() {
        let (root, mut app) = test_app("sync-header");
        let alias = seed(&app, "gs", "git");
        aliasmgr_core::sync::sync_config_dir(&root).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: up to date"), "{rendered}");

        // Saving changes the expected content; the header must notice it.
        let mut edit = alias.clone();
        edit.description = "changed".into();
        AliasService::new(&app.database).update(edit).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: needed"), "{rendered}");

        // A disabled alias still needs the sync that removes its definition.
        let disabled = app.selected_alias_cloned().unwrap();
        AliasService::new(&app.database)
            .set_enabled(&disabled.name, false)
            .unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: needed"), "{rendered}");

        aliasmgr_core::sync::sync_config_dir(&root).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 24);
        assert!(rendered.contains("sync: up to date"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn header_and_detail_agree_after_a_hand_edited_generated_file() {
        let (root, mut app) = test_app("hand-edit-header");
        seed(&app, "gs", "git");
        aliasmgr_core::sync::sync_config_dir(&root).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("sync: up to date"), "{rendered}");

        let path = root.join("generated/bash.sh");
        let mut content = std::fs::read_to_string(&path).unwrap();
        content.push_str("\n# hand edit\n");
        std::fs::write(&path, content).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("sync: needed"), "{rendered}");
        assert!(rendered.contains("checksum mismatch"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn header_and_detail_agree_when_a_delete_does_not_advance_the_revision() {
        let (root, mut app) = test_app("revision-skew-header");
        {
            let service = AliasService::new(&app.database);
            service
                .create(AliasRecord {
                    name: "a".into(),
                    executable: "git".into(),
                    shells: vec![ShellKind::Bash],
                    ..Default::default()
                })
                .unwrap();
            let mut b = service
                .create(AliasRecord {
                    name: "b".into(),
                    executable: "git".into(),
                    shells: vec![ShellKind::Bash],
                    ..Default::default()
                })
                .unwrap();
            for index in 0..4 {
                b.description = format!("edit {index}");
                b = service.update(b).unwrap();
            }
        }
        aliasmgr_core::sync::sync_config_dir(&root).unwrap();
        app.reload();
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("sync: up to date"), "{rendered}");

        // The tombstone revision (2) is below b's revision (5), so the global
        // derived revision stays 5 while the generated file still defines a.
        AliasService::new(&app.database).delete("a").unwrap();
        app.reload();
        assert_eq!(app.snapshot.revision, 5);
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("sync: needed"), "{rendered}");
        assert!(rendered.contains("needs sync"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn narrow_layout_switches_to_detail_and_back() {
        let (root, mut app) = test_app("narrow");
        seed(&app, "gs", "git");
        app.reload();
        let list = render_string(&mut app, 80, 24);
        assert!(list.contains("Aliases"));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.show_detail);
        let detail = render_string(&mut app, 80, 24);
        assert!(detail.contains("Detail"));
        assert!(detail.contains("Executable"));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(!app.show_detail);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wide_layout_enter_focuses_detail_without_switching_to_single_pane() {
        let (root, mut app) = test_app("wide-keys");
        seed(&app, "gs", "git");
        app.reload();
        let _ = render_string(&mut app, 120, 40);
        assert!(app.wide_layout);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.focus, crate::app::Focus::Detail));
        assert!(!app.show_detail);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.focus, crate::app::Focus::List));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_render_lists_keys_and_target_type_semantics() {
        let (root, mut app) = test_app("help");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('?'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rendered = render_string(&mut app, 120, 70);
        assert!(rendered.contains("BROWSE"));
        assert!(rendered.contains("python_script"));
        assert!(rendered.contains("STATUS LAYERS"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn monochrome_render_keeps_text_markers_and_uses_no_colour_cells() {
        let (root, mut app) = test_app("mono");
        app.theme = Theme::mono();
        seed(&app, "gs", "git");
        app.reload();
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        for y in 0..24 {
            for x in 0..80 {
                assert_eq!(buffer[(x, y)].fg, ratatui::style::Color::Reset);
                assert_eq!(buffer[(x, y)].bg, ratatui::style::Color::Reset);
            }
        }
        let text = render_string(&mut app, 80, 24);
        assert!(text.contains("[on]"));
        assert!(text.contains("[info]"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn target_summary_is_unambiguous() {
        let alias = AliasRecord {
            executable: "git".into(),
            fixed_args: vec!["status".into(), "two words".into()],
            ..Default::default()
        };
        assert_eq!(target_summary(&alias), "git +2 args");
        let cd = AliasRecord {
            executable: "/tmp".into(),
            target_type: TargetType::ChangeDirectory,
            path_mode: PathMode::Absolute,
            ..Default::default()
        };
        assert_eq!(target_summary(&cd), "cd /tmp");
    }

    #[test]
    fn path_mode_and_shells_render_in_the_editor() {
        let (root, mut app) = test_app("advanced");
        let alias = seed(&app, "gs", "git");
        app.reload();
        app.screen = Screen::Editor(Box::new(Editor::new(Some(&alias))));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.toggle_advanced();
        }
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("Working dir"));
        assert!(rendered.contains("Environment"));
        assert!(rendered.contains("Path mode"));
        assert!(rendered.contains("Restriction"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_setup_screen_renders_all_four_shells_and_first_run_keys() {
        let (root, mut app) = test_app("shell-setup-render");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let bash = root.join(if cfg!(windows) { "bash.exe" } else { "bash" });
        std::fs::write(&bash, b"").unwrap();
        let mut config = paths.load_config().unwrap();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config
            .shells
            .executables
            .insert("bash".into(), bash.clone());
        config.save(&paths).unwrap();
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(vec![
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::Bash,
                executable: Some(bash),
                detected: true,
                source: aliasmgr_core::detection::ShellDetectionSource::Manual,
                version: None,
                wsl: false,
            },
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::Zsh,
                executable: None,
                detected: false,
                source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            },
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::PowerShell5,
                executable: None,
                detected: false,
                source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            },
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::PowerShell7,
                executable: None,
                detected: false,
                source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
                version: None,
                wsl: false,
            },
        ]);
        app.screen = Screen::ShellSetup(Box::new(setup));
        let rendered = render_string(&mut app, 120, 34);
        assert!(
            rendered.contains("Shell integration (first run)"),
            "{rendered}"
        );
        for label in ["PowerShell 5.1", "PowerShell 7", "Bash", "Zsh"] {
            assert!(rendered.contains(label), "missing {label}: {rendered}");
        }
        assert!(rendered.contains("Enter preview/apply"), "{rendered}");
        assert!(rendered.contains("not found"), "{rendered}");
        assert!(rendered.contains("loader:"), "{rendered}");
        assert!(rendered.contains("e paths"), "{rendered}");
        assert!(rendered.contains("c defaults"), "{rendered}");
        // The target has its own line, so an 80-column frame still shows it.
        let rendered_80 = render_string(&mut app, 80, 24);
        assert!(
            rendered_80.contains("loader:"),
            "loader target is clipped at 80x24: {rendered_80}"
        );
        assert!(rendered_80.contains("Bash"), "{rendered_80}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doctor_shell_setup_key_bar_does_not_advertise_tui_only_keys() {
        let (root, mut app) = test_app("doctor-key-bar");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::Doctor,
            &[],
        )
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
        let rendered = render_string(&mut app, 120, 34);
        assert!(rendered.contains("Space enable"), "{rendered}");
        assert!(!rendered.contains("e paths"), "{rendered}");
        assert!(!rendered.contains("c defaults"), "{rendered}");
        assert!(!rendered.contains("d disable"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shell_notice_and_preflight_modals_render_actions_and_problems() {
        let (root, mut app) = test_app("shell-modals");
        app.modal = Some(Modal::ShellNotice {
            notices: vec![
                crate::app::ShellNotice {
                    kind: crate::app::ShellNoticeKind::InvalidEnabled,
                    shell: ShellKind::PowerShell7,
                },
                crate::app::ShellNotice {
                    kind: crate::app::ShellNoticeKind::NewlyDetected,
                    shell: ShellKind::Zsh,
                },
            ],
            cursor: 0,
        });
        let rendered = render_string(&mut app, 120, 34);
        assert!(
            rendered.contains("PowerShell 7 integration is invalid"),
            "{rendered}"
        );
        assert!(rendered.contains("Zsh was detected"), "{rendered}");
        assert!(rendered.contains("ignore this session"), "{rendered}");
        assert!(rendered.contains("dismiss"), "{rendered}");

        app.modal = Some(Modal::ShellPreflight {
            problems: vec![aliasmgr_core::shell_setup::ShellReadinessProblem {
                kind: ShellKind::Bash,
                code: "shell_disabled",
                message: "Bash integration is not enabled".into(),
                loader_target: None,
            }],
            shells: vec![ShellKind::Bash],
        });
        let rendered = render_string(&mut app, 120, 34);
        assert!(rendered.contains("Not saved"), "{rendered}");
        assert!(
            rendered.contains("Bash integration is not enabled"),
            "{rendered}"
        );
        assert!(rendered.contains("draft is kept"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_report_names_its_reason_and_shows_reload_commands() {
        let (root, mut app) = test_app("auto-sync-report");
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 4,
                results: vec![aliasmgr_core::sync::ShellSyncOutcome {
                    shell: ShellKind::Bash,
                    status: ShellStatus::LoaderMissing,
                    error: None,
                    error_code: None,
                    generated_path: root.join("generated/bash.sh"),
                    loader_installed: false,
                    loader_error_code: Some("loader_missing".into()),
                }],
            },
            scroll: 0,
            retry: false,
            auto: Some("save".into()),
        });
        let rendered = render_string(&mut app, 120, 32);
        assert!(
            rendered.contains("Auto-sync results after save"),
            "{rendered}"
        );
        assert!(rendered.contains("reload:"), "{rendered}");
        assert!(rendered.contains("not installed"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
}
