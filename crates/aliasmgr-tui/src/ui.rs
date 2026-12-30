//! Rendering. Every colour comes from [`Theme`]; status is also expressed as
//! text (`[on]`, `[ok]`, `[warn]`, `[error]`), so monochrome is fully usable.

use crate::{
    app::{
        filter_summary_with_counts_in, parse_tag_input, App, BulkResultState, DoctorState, Focus,
        Modal, PreviewState, Screen, ScrollMetrics, ScrollState, StatusKind, SyncReportState,
    },
    data,
    i18n::{self, Key, Language},
    import_export::{strategy_label_in, ExportPhase, ExportState, ImportPhase, ImportState},
    keybar::{self, Group, Hint},
    model::{
        shell_label, target_type_label_in, target_type_semantics_in, visible_fields, Editor, Field,
    },
    settings::{SettingsField, SettingsState},
    text,
    theme::Theme,
    tr,
};
use aliasmgr_core::{
    bulk::{BulkItemResult, BulkOutcome, BulkSkipReason},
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

pub(crate) const MIN_WIDTH: u16 = 80;
/// Minimum frame height (header + body + footer).
pub(crate) const MIN_FRAME_HEIGHT: u16 = 24;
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

/// Layout for the body after the header/footer are carved out. The top-level
/// `render` gate already rejects frames below 80x24; a two-line warning/error
/// status can leave an 18-row body on a 24-row frame, which is still usable.
fn body_layout(area: Rect) -> BrowserLayout {
    // Only the width decides the body layout here; the frame-height gate ran
    // in `render`, and a taller status area must not re-trigger TooSmall.
    browser_layout(Rect {
        height: area.height.max(MIN_HEIGHT),
        ..area
    })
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
        if app.theme.ascii {
            text::fold_ascii_buffer(frame.buffer_mut());
        }
        return;
    }
    // The footer height depends on the Browse focus/layout (list vs detail
    // key bar), so reconcile the layout against this frame before laying out
    // header/body/footer. Otherwise a resize leaves a stale footer height for
    // one frame and can swallow a whole key-bar line.
    if matches!(app.screen, Screen::Browse) {
        app.wide_layout = area.width >= 120;
        app.reconcile_focus(app.wide_layout);
    }
    let footer_height = footer_line_count(app, area.width as usize) as u16;
    let chunks = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(footer_height),
    ])
    .split(area);
    let body = chunks[1];

    // Update the metrics key handling uses (page size, detail scroll, editor
    // auto-scroll) before taking an immutable view for rendering.
    let language = app.lang;
    let theme = app.theme;
    let alias_count = app.snapshot.aliases.len();
    match &mut app.screen {
        Screen::Browse => {
            app.wide_layout = body_layout(body) == BrowserLayout::Wide;
            match body_layout(body) {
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
            let lines = preview_lines(language, state, theme);
            let (inner_width, inner_height) = pane_inner(body);
            let rows = wrapped_rows(&lines, inner_width);
            app.preview_height = inner_height;
            app.preview_rows = rows;
            app.preview_max_scroll =
                rows.saturating_sub(inner_height).min(u16::MAX as usize) as u16;
            state.scroll = state.scroll.min(app.preview_max_scroll);
        }
        Screen::Doctor(state) => {
            let (lines, ranges) = doctor_content(language, state, theme);
            let (inner_width, inner_height) = pane_inner(body);
            let rows = wrapped_rows(&lines, inner_width);
            let prefix_lines = ranges
                .first()
                .map(|(start, _)| *start)
                .unwrap_or(lines.len());
            let mut row = wrapped_rows(&lines[..prefix_lines], inner_width);
            let mut finding_rows = Vec::with_capacity(ranges.len());
            for (start, len) in ranges {
                let block_rows = wrapped_rows(&lines[start..start + len], inner_width);
                finding_rows.push((row, block_rows));
                row += block_rows;
            }
            app.doctor_height = inner_height;
            app.doctor_rows = rows;
            app.doctor_max_scroll = rows.saturating_sub(inner_height).min(u16::MAX as usize) as u16;
            app.doctor_finding_rows = finding_rows;
            state.scroll = state.scroll.min(app.doctor_max_scroll);
        }
        Screen::Help(state) => {
            let lines = help_render_lines(state);
            app.help_metrics = scroll_metrics(&lines, body);
            state.scroll = state.scroll.min(app.help_metrics.max_scroll);
        }
        Screen::SyncReport(state) => {
            let lines = sync_report_lines(language, state, theme, &app.root);
            let metrics = scroll_metrics(&lines, body);
            state.scroll = state.scroll.min(metrics.max_scroll);
            app.sync_metrics = metrics;
        }
        Screen::BulkResult(state) => {
            let lines = bulk_result_lines(language, state, theme);
            let metrics = scroll_metrics(&lines, body);
            state.scroll = state.scroll.min(metrics.max_scroll);
            app.bulk_metrics = metrics;
        }
        Screen::Import(state) => {
            let lines = import_lines(language, state, theme);
            let metrics = scroll_metrics(&lines, body);
            state.height = metrics.height;
            state.max_scroll = metrics.max_scroll;
            state.scroll = state.scroll.min(metrics.max_scroll);
            app.import_metrics = metrics;
        }
        Screen::Export(state) => {
            let lines = export_lines(language, state, theme, alias_count);
            let metrics = scroll_metrics(&lines, body);
            state.height = metrics.height;
            state.max_scroll = metrics.max_scroll;
            state.scroll = state.scroll.min(metrics.max_scroll);
            app.export_metrics = metrics;
        }
        Screen::Uninstall(state) => {
            crate::uninstall_ui::prepare_metrics(state, body, theme);
        }
        Screen::ShellSetup(state) => {
            crate::shell_setup_ui::prepare_scroll_metrics(state, body, true);
        }
        Screen::Settings(state) => {
            let (inner_width, inner_height) = pane_inner(body);
            let (lines, field_lines, _) = settings_lines(language, state, theme, inner_width);
            let rows = wrapped_rows(&lines, inner_width);
            let max_scroll = rows.saturating_sub(inner_height);
            let mut field_rows = Vec::with_capacity(field_lines.len());
            for line_start in field_lines {
                let line_start = line_start.min(lines.len().saturating_sub(1));
                let start_row = wrapped_rows(&lines[..line_start], inner_width);
                let block_rows = wrapped_rows(&lines[line_start..=line_start], inner_width).max(1);
                field_rows.push((start_row, start_row + block_rows));
            }
            state.field_rows = field_rows;
            state.height = inner_height;
            state.max_scroll = max_scroll.min(u16::MAX as usize) as u16;
            state.scroll = state.scroll.min(state.max_scroll);
            if state.reveal_pending {
                state.run_reveal_pending();
            }
        }
        Screen::Editor(editor) => {
            let (fields, side) = editor_panes(body);
            let inner_width = fields.width.saturating_sub(2).max(1);
            let inner_height = fields.height.saturating_sub(2).max(1) as usize;
            let (lines, selected_line, cursor_line) = editor_lines(editor, language, theme);
            let last = selected_line.min(lines.len().saturating_sub(1));
            let up_to_selected = lines[..=last].to_vec();
            // Paragraph::line_count accounts for word wrapping at the real pane
            // width; the old height-only estimate was wrong in narrow layouts
            // and for wrapped rows.
            let rows = wrapped_rows(&up_to_selected, inner_width as usize);
            let mut scroll = rows.saturating_sub(inner_height);
            // Keep the real cursor row inside the viewport too (for example
            // after Home in a long wrapped field), so the terminal cursor can
            // always be placed where the user is typing.
            if let Some(cursor_line) = cursor_line {
                if let Some(line) = lines.get(cursor_line) {
                    if let Some((line_row, _)) = wrapped_line_cursor(line, inner_width as usize) {
                        let cursor_row =
                            wrapped_rows(&lines[..cursor_line], inner_width as usize) + line_row;
                        if cursor_row < scroll {
                            scroll = cursor_row;
                        } else if cursor_row >= scroll + inner_height {
                            scroll = cursor_row + 1 - inner_height;
                        }
                    }
                }
            }
            editor.scroll = scroll.min(u16::MAX as usize) as u16;
            let side_lines = editor_side_lines(
                editor,
                language,
                theme,
                crate::data::auto_sync_enabled(&app.root),
            );
            let side_metrics = scroll_metrics(&side_lines, side);
            let status_key = editor_side_status_key(editor, language);
            if editor.side_status_key.as_deref() != Some(status_key.as_str()) {
                editor.side_scroll = 0;
                editor.side_status_key = Some(status_key);
            }
            editor.side_height = side_metrics.height;
            editor.side_max_scroll = side_metrics.max_scroll;
            editor.side_scroll = editor.side_scroll.min(side_metrics.max_scroll);
        }
    }

    if matches!(app.screen, Screen::Browse) {
        app.reconcile_focus(app.wide_layout);
        let pane = match body_layout(body) {
            BrowserLayout::Wide => {
                Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)])
                    .split(body)[1]
            }
            _ => body,
        };
        let metrics = match app.selected_alias() {
            Some(alias) => {
                let lines = detail_lines(app, alias);
                scroll_metrics(&lines, pane)
            }
            None => {
                let (_, height) = pane_inner(pane);
                ScrollMetrics {
                    height,
                    rows: 0,
                    max_scroll: 0,
                }
            }
        };
        app.detail_metrics = metrics;
        app.detail_height = metrics.height as u16;
        app.detail_scroll = app.detail_scroll.min(metrics.max_scroll);
    }

    // Message modal scroll bounds are needed by its key handler; compute them
    // from the same wrapped-line rules used by `render_modal`.
    if let Some(Modal::Message { lines, scroll, .. }) = app.modal.clone() {
        let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
        let rendered = lines
            .iter()
            .map(|value| Line::from(value.clone()))
            .collect::<Vec<_>>();
        let content_rows = wrapped_rows(&rendered, width.saturating_sub(2).max(1) as usize);
        let height = message_modal_height(&*app, area, content_rows);
        let inner = height.saturating_sub(2) as usize;
        let max_scroll = content_rows.saturating_sub(inner).min(u16::MAX as usize) as u16;
        app.message_max_scroll = max_scroll;
        app.message_page = inner.max(1) as u16;
        if let Some(Modal::Message { scroll: stored, .. }) = &mut app.modal {
            *stored = scroll.min(max_scroll);
        }
    }

    // Modal scroll bounds use the same wrapped layout the renderer uses, so
    // scrolling keys clamp before drawing. Conflict pins its options below the
    // scrollable diff.
    if let Some(modal) = app.modal.clone() {
        if !matches!(modal, Modal::Message { .. }) {
            let (_, lines) = modal_lines(&modal, app, area);
            let footer_height = footer_line_count(app, area.width as usize) as u16;
            let max_height = area
                .height
                .saturating_sub(footer_height)
                .max(4)
                .min(area.height);
            let max_inner = max_height.saturating_sub(2).max(1) as usize;
            let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
            let layout = modal_layout(&modal, &lines, width, max_inner);
            app.modal_max_scroll = layout.scroll_max;
            app.modal_page = layout.body_viewport.max(1).min(u16::MAX as usize) as u16;
            app.modal_scroll = app.modal_scroll.min(layout.scroll_max);
        }
    }

    let app = &*app;
    let header_cursor = render_header(frame, chunks[0], app);
    match &app.screen {
        Screen::Browse => render_browser(frame, body, app),
        Screen::Editor(editor) => render_editor(frame, body, app, editor),
        Screen::Preview(state) => render_preview(frame, body, app, state),
        Screen::Doctor(state) => render_doctor(frame, body, app, state),
        Screen::Help(state) => render_scroll(frame, body, app, state, true),
        Screen::SyncReport(state) => render_sync_report(frame, body, app, state),
        Screen::BulkResult(state) => render_bulk_result(frame, body, app, state),
        Screen::Import(state) => render_import(frame, body, app, state),
        Screen::Export(state) => render_export(frame, body, app, state),
        Screen::Settings(state) => render_settings(frame, body, app, state),
        Screen::Uninstall(state) => {
            crate::uninstall_ui::render_in(frame, body, state, app.theme);
        }
        Screen::ShellSetup(state) => {
            crate::shell_setup_ui::render_in(frame, body, state, app.theme, true);
        }
    }
    render_footer(frame, chunks[2], app);
    render_modal(frame, area, app);
    if app.theme.ascii {
        text::fold_ascii_buffer(frame.buffer_mut());
    }
    // Place the real terminal cursor over the active input (IME candidate
    // placement, cursor shape, magnifiers/readers). Hidden when no text input
    // is active or a non-text modal covers the screen.
    let cursor = if let Some(modal) = &app.modal {
        modal_cursor_cell(modal, app, area)
    } else {
        screen_cursor_cell(app, body, header_cursor)
    };
    if let Some((x, y)) = cursor {
        frame.set_cursor_position((x, y));
    }
}

/// Geometry for the terminal cursor: absolute cell of the reverse-video cursor
/// rendered by `input_spans` inside a wrapped logical line. Exact wrapping,
/// CJK width and whitespace follow the same Paragraph rules as the screen.
pub(crate) fn wrapped_line_cursor(line: &Line<'static>, width: usize) -> Option<(usize, usize)> {
    if width == 0 {
        return None;
    }
    let rows = wrapped_rows(std::slice::from_ref(line), width).max(1);
    if rows > 1024 {
        return None;
    }
    let area = Rect::new(0, 0, width.min(u16::MAX as usize) as u16, rows as u16);
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    let paragraph = Paragraph::new(Text::from(vec![line.clone()])).wrap(Wrap { trim: false });
    ratatui::widgets::Widget::render(&paragraph, area, &mut buffer);
    for y in 0..area.height {
        for x in 0..area.width {
            if buffer[(x, y)].modifier.contains(Modifier::REVERSED) {
                return Some((y as usize, x as usize));
            }
        }
    }
    None
}

/// Maps a wrapped-line cursor offset into an absolute viewport cell, applying
/// the pane origin, scroll offset and visible bounds.
pub(crate) fn viewport_cursor_cell(
    row: usize,
    col: usize,
    scroll: u16,
    origin: (u16, u16),
    visible_height: usize,
    inner_width: usize,
) -> Option<(u16, u16)> {
    let scroll = scroll as usize;
    let view_row = row.checked_sub(scroll)?;
    if visible_height == 0 || view_row >= visible_height || col >= inner_width.max(1) {
        return None;
    }
    Some((
        origin.0.saturating_add(col as u16),
        origin.1.saturating_add(view_row as u16),
    ))
}

/// Cursor cell for a specific logical line in a wrapped, scrolled pane.
fn cursor_for_lines(
    lines: &[Line<'static>],
    cursor_line: usize,
    width: usize,
    origin: (u16, u16),
    scroll: u16,
    visible_height: usize,
) -> Option<(u16, u16)> {
    if width == 0 || visible_height == 0 {
        return None;
    }
    let line = lines.get(cursor_line)?;
    let rows_before = wrapped_rows(&lines[..cursor_line], width);
    let (line_row, col) = wrapped_line_cursor(line, width)?;
    viewport_cursor_cell(
        rows_before + line_row,
        col,
        scroll,
        origin,
        visible_height,
        width,
    )
}

/// Cursor cell inside a text-input modal (Rename, BulkTag).
fn modal_cursor_cell(modal: &Modal, app: &App, area: Rect) -> Option<(u16, u16)> {
    if !matches!(modal, Modal::Rename { .. } | Modal::BulkTag { .. }) {
        return None;
    }
    let (_, lines) = modal_lines(modal, app, area);
    let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
    let footer_height = footer_line_count(app, area.width as usize) as u16;
    let above_footer = area.height.saturating_sub(footer_height);
    let max_height = above_footer.max(4).min(area.height);
    let max_inner = max_height.saturating_sub(2).max(1) as usize;
    let layout = modal_layout(modal, &lines, width, max_inner);
    let height = (layout.inner_height as u16 + 2).min(area.height);
    let scroll = app.modal_scroll.min(layout.scroll_max);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + above_footer.saturating_sub(height) / 2;
    let inner_width = width.saturating_sub(2).max(1) as usize;
    let inner_height = height.saturating_sub(2) as usize;
    cursor_for_lines(&lines, 0, inner_width, (x + 1, y + 1), scroll, inner_height)
}

/// Cursor cell for the active screen text input, or None when no input is
/// active (or the input is not currently visible).
fn screen_cursor_cell(
    app: &App,
    body: Rect,
    header_cursor: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    let pane_inner = |rect: Rect| -> (usize, usize) {
        (
            rect.width.saturating_sub(2).max(1) as usize,
            rect.height.saturating_sub(2).max(1) as usize,
        )
    };
    match &app.screen {
        Screen::Browse => {
            if app.filter.active {
                header_cursor
            } else {
                None
            }
        }
        Screen::Editor(editor) => {
            let (fields, _) = editor_panes(body);
            let (inner_width, inner_height) = pane_inner(fields);
            let (lines, _, cursor_line) = editor_lines(editor, app.lang, app.theme);
            cursor_for_lines(
                &lines,
                cursor_line?,
                inner_width,
                (fields.x + 1, fields.y + 1),
                editor.scroll,
                inner_height,
            )
        }
        Screen::Settings(state) => {
            if !state.field.is_text() {
                return None;
            }
            let (inner_width, inner_height) = pane_inner(body);
            let (lines, field_lines, _) = settings_lines(app.lang, state, app.theme, inner_width);
            let index = SettingsField::ALL
                .iter()
                .position(|field| *field == state.field)?;
            let cursor_line = *field_lines.get(index)?;
            cursor_for_lines(
                &lines,
                cursor_line,
                inner_width,
                (body.x + 1, body.y + 1),
                state.scroll,
                inner_height,
            )
        }
        Screen::Import(state) if state.phase == ImportPhase::Input && !state.busy => {
            let (inner_width, inner_height) = pane_inner(body);
            let lines = import_lines(app.lang, state, app.theme);
            cursor_for_lines(
                &lines,
                0,
                inner_width,
                (body.x + 1, body.y + 1),
                state.scroll,
                inner_height,
            )
        }
        Screen::Export(state) if state.phase == ExportPhase::Input && !state.busy => {
            let (inner_width, inner_height) = pane_inner(body);
            let lines = export_lines(app.lang, state, app.theme, app.snapshot.aliases.len());
            cursor_for_lines(
                &lines,
                0,
                inner_width,
                (body.x + 1, body.y + 1),
                state.scroll,
                inner_height,
            )
        }
        Screen::ShellSetup(state) => {
            // Embedded layout: 2-row title + panel filling the rest of body.
            let panel = Rect::new(
                body.x,
                body.y.saturating_add(2),
                body.width,
                body.height.saturating_sub(2),
            );
            let (inner_width, inner_height) = pane_inner(panel);
            let (lines, cursor_line) = state.cursor_lines(app.theme, true)?;
            cursor_for_lines(
                &lines,
                cursor_line,
                inner_width,
                (panel.x + 1, panel.y + 1),
                0,
                inner_height,
            )
        }
        _ => None,
    }
}

fn pane_inner(area: Rect) -> (usize, usize) {
    (
        area.width.saturating_sub(2).max(1) as usize,
        area.height.saturating_sub(2).max(1) as usize,
    )
}

/// Wrapped-row metrics for a bordered scroll pane: `height` is the inner
/// viewport used for paging, `rows` the wrapped content height and
/// `max_scroll` the largest non-blank scroll offset.
fn scroll_metrics(lines: &[Line<'static>], area: Rect) -> ScrollMetrics {
    let (width, height) = pane_inner(area);
    let rows = wrapped_rows(lines, width);
    ScrollMetrics {
        height,
        rows,
        max_scroll: rows.saturating_sub(height).min(u16::MAX as usize) as u16,
    }
}

fn help_render_lines(state: &ScrollState) -> Vec<Line<'static>> {
    state
        .lines
        .iter()
        .map(|value| Line::from(value.clone()))
        .collect()
}

/// Shared too-small screen copy and layout. Used by the main TUI and the
/// standalone Shell setup screen so both explain the same minimum size.
pub(crate) fn render_too_small_message(
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
    language: Language,
) {
    let lines = vec![
        line(vec![span(tr!(language, Key::AppName), theme.title())]),
        Line::default(),
        line(vec![span(
            tr!(language, Key::TooSmallHeading),
            theme.error(),
        )]),
        line(vec![span(
            tr!(
                language,
                Key::TooSmallDetail,
                area.width,
                area.height,
                MIN_WIDTH,
                MIN_FRAME_HEIGHT
            ),
            theme.muted(),
        )]),
        line(vec![span(tr!(language, Key::TooSmallExit), theme.muted())]),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        area,
    );
}

fn render_too_small(frame: &mut Frame, area: Rect, app: &App) {
    render_too_small_message(frame, area, app.theme, app.lang);
}

fn screen_label(app: &App) -> &'static str {
    let key = match &app.screen {
        Screen::Browse if app.show_detail && !app.wide_layout => Key::ScreenAliasDetail,
        Screen::Browse => Key::ScreenAliases,
        Screen::Editor(_) => Key::ScreenEditAlias,
        Screen::Preview(_) => Key::ScreenPreview,
        Screen::Doctor(_) => Key::ScreenDoctor,
        Screen::Help(_) => Key::ScreenHelp,
        Screen::SyncReport(_) => Key::ScreenSyncResults,
        Screen::BulkResult(_) => Key::ScreenBulkResults,
        Screen::Import(_) => Key::ScreenImport,
        Screen::Export(_) => Key::ScreenExport,
        Screen::Settings(_) => Key::ScreenSettings,
        Screen::Uninstall(_) => Key::ScreenUninstall,
        Screen::ShellSetup(_) => Key::ScreenShellIntegration,
    };
    app.lang.text(key)
}

fn focus_label(app: &App) -> String {
    let language = app.lang;
    if app.modal.is_some() {
        return tr!(language, Key::FocusModal).to_string();
    }
    match &app.screen {
        Screen::Browse => match app.focus {
            Focus::List => tr!(language, Key::FocusList).to_string(),
            Focus::Detail => tr!(language, Key::FocusDetail).to_string(),
        },
        Screen::Editor(editor) => {
            tr!(language, Key::FocusField, editor.field.label_in(language))
        }
        Screen::Preview(_) => tr!(language, Key::FocusPreview).to_string(),
        Screen::Doctor(_) => tr!(language, Key::FocusDoctor).to_string(),
        Screen::Help(_) => tr!(language, Key::FocusHelp).to_string(),
        Screen::SyncReport(_) => tr!(language, Key::FocusSyncReport).to_string(),
        Screen::BulkResult(_) => tr!(language, Key::FocusBulkResult).to_string(),
        Screen::Import(_) => tr!(language, Key::FocusImport).to_string(),
        Screen::Export(_) => tr!(language, Key::FocusExport).to_string(),
        Screen::Uninstall(_) => tr!(language, Key::FocusUninstall).to_string(),
        Screen::Settings(settings) => tr!(
            language,
            Key::FocusSettingsField,
            settings.field.label_in(language)
        ),
        Screen::ShellSetup(_) => tr!(language, Key::FocusShellIntegration).to_string(),
    }
}

struct HeaderPart {
    /// Lower numbers are more important and survive when the line is too
    /// narrow for every field.
    priority: u8,
    spans: Vec<Span<'static>>,
    width: usize,
    /// Cell offset within this part of the active input cursor, when any.
    cursor: Option<usize>,
}

fn header_part(priority: u8, spans: Vec<Span<'static>>) -> HeaderPart {
    let width = spans
        .iter()
        .map(|span| text::display_width(span.content.as_ref()))
        .sum();
    HeaderPart {
        priority,
        spans,
        width,
        cursor: None,
    }
}

/// Takes up to `width` display cells from the end of `value`.
fn take_tail_width(value: &str, width: usize) -> String {
    let mut used = 0usize;
    let mut kept = Vec::new();
    for character in value.chars().rev() {
        let character_width = if character.is_control() {
            0
        } else {
            unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)
        };
        if used + character_width > width {
            break;
        }
        used += character_width;
        kept.push(character);
    }
    kept.reverse();
    kept.into_iter().collect()
}

/// Renders `before` + cursor (`_`) + `after` within `budget` cells. When the
/// full value is too wide the window is centred on the cursor, adding an
/// ellipsis on each clipped side, so typing at the start/middle/end of a long
/// query always shows the real cursor position.
/// Renders the cursor-centred search window and returns the cell offset of
/// the cursor `_` inside the returned string.
fn search_window(before: &str, after: &str, budget: usize, ascii: bool) -> (String, usize) {
    let before = text::one_line(before);
    let after = text::one_line(after);
    if budget <= 1 {
        return ("_".to_string(), 0);
    }
    let left_w = text::display_width(&before);
    let right_w = text::display_width(&after);
    if left_w + 1 + right_w <= budget {
        return (format!("{before}_{after}"), left_w);
    }
    let marker = text::ellipsis(ascii);
    let marker_w = text::display_width(marker).max(1);
    let avail = budget - 1;
    let mut left_budget = if left_w == 0 {
        0
    } else if right_w == 0 {
        avail
    } else {
        (avail / 2).min(left_w)
    };
    let mut right_budget = avail - left_budget;
    if right_budget > right_w && left_budget < left_w {
        left_budget = (avail - right_w).min(left_w);
        right_budget = avail - left_budget;
    }
    let left = if left_w <= left_budget {
        before
    } else if left_budget == 0 {
        String::new()
    } else if left_budget <= marker_w {
        take_tail_width(&before, left_budget)
    } else {
        format!(
            "{}{}",
            marker,
            take_tail_width(&before, left_budget - marker_w)
        )
    };
    let right = if right_w <= right_budget {
        after
    } else if right_budget == 0 {
        String::new()
    } else if right_budget <= marker_w {
        text::take_width(&after, right_budget)
    } else {
        format!(
            "{}{}",
            text::take_width(&after, right_budget - marker_w),
            marker
        )
    };
    let cursor_offset = text::display_width(&left);
    (format!("{left}_{right}"), cursor_offset)
}

/// Draws the two-line header and returns the cell of the active filter cursor
/// (second header row) when search input is active.
fn render_header(frame: &mut Frame, area: Rect, app: &App) -> Option<(u16, u16)> {
    let language = app.lang;
    let width = area.width as usize;
    let revision = tr!(language, Key::RevLabel, app.snapshot.revision);
    let prefix = format!(
        "{}  |  {}  |  {}",
        tr!(language, Key::AppName),
        screen_label(app),
        tr!(language, Key::RootLabel)
    );
    let suffix = format!("  |  {revision}");
    let root_width =
        width.saturating_sub(text::display_width(&prefix) + text::display_width(&suffix));
    let root = text::truncate_display(&app.root.display().to_string(), root_width, app.theme.ascii);
    let first = line(vec![
        span(tr!(language, Key::AppName), app.theme.title()),
        span("  |  ", app.theme.muted()),
        span(screen_label(app), app.theme.focus()),
        span(
            format!("  |  {}", tr!(language, Key::RootLabel)),
            app.theme.muted(),
        ),
        span(root, Style::default()),
        span(suffix, app.theme.muted()),
    ]);
    let sync = sync_status(app);
    let sync_width = text::display_width(&sync.0);
    let refreshed = app.last_refresh.elapsed().as_secs();
    let searching = app.filter.active;
    let mut parts: Vec<HeaderPart> = Vec::new();
    parts.push(header_part(
        if searching { 15 } else { 5 },
        vec![span(
            tr!(language, Key::FocusPrefix, focus_label(app)),
            app.theme.accent(),
        )],
    ));
    if searching {
        let label = tr!(language, Key::SearchHighlight);
        let label_width = text::display_width(label);
        // Search input + cursor are always kept visible together with sync;
        // long queries scroll from the left so the cursor stays on screen.
        let budget = width
            .saturating_sub(sync_width + 5 + 4)
            .max(label_width + 2);
        let query_budget = budget.saturating_sub(label_width + 1);
        let (before, after) = app.filter.input.split_at_cursor();
        let (window, window_cursor) = search_window(&before, &after, query_budget, app.theme.ascii);
        let mut search_part = header_part(
            1,
            vec![span(format!("{label}{window}"), app.theme.accent())],
        );
        search_part.cursor = Some(label_width + window_cursor);
        parts.push(search_part);
    }
    parts.push(header_part(
        30,
        vec![span(
            tr!(language, Key::RefreshedAgo, refreshed),
            app.theme.muted(),
        )],
    ));
    let summary_filter = if searching {
        let mut filter = app.filter.clone();
        filter.input.clear();
        filter
    } else {
        app.filter.clone()
    };
    parts.push(header_part(
        if searching { 40 } else { 10 },
        vec![span(
            filter_summary_with_counts_in(language, &summary_filter, &app.tag_counts),
            app.theme.muted(),
        )],
    ));
    if app.selection_mode {
        parts.push(header_part(
            3,
            vec![span(
                tr!(language, Key::SelectionHeader, app.marked.len()),
                app.theme.accent(),
            )],
        ));
    }
    parts.push(header_part(
        1,
        vec![span(
            sync.0,
            if sync.1 {
                app.theme.warning()
            } else {
                app.theme.success()
            },
        )],
    ));
    if let Some(busy) = app.busy_label() {
        parts.push(header_part(
            2,
            vec![span(
                tr!(language, Key::BusyPrefix, busy),
                app.theme.warning(),
            )],
        ));
    }
    if app.external_pending {
        parts.push(header_part(
            4,
            vec![span(
                tr!(language, Key::ExternalChangeSeen),
                app.theme.warning(),
            )],
        ));
    }

    let separator = "  |  ";
    let separator_width = text::display_width(separator);
    let mut selected = vec![true; parts.len()];
    loop {
        let mut total = 0usize;
        let mut count = 0usize;
        for (index, part) in parts.iter().enumerate() {
            if selected[index] {
                total += part.width;
                count += 1;
            }
        }
        if count > 1 {
            total += (count - 1) * separator_width;
        }
        if total <= width {
            break;
        }
        let victim = parts
            .iter()
            .enumerate()
            .filter(|(index, part)| selected[*index] && part.priority > 1)
            .max_by_key(|(index, part)| (part.priority, *index))
            .map(|(index, _)| index);
        match victim {
            Some(index) => selected[index] = false,
            None => break,
        }
    }
    let mut second_spans: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    let mut search_cursor_x: Option<usize> = None;
    for (index, part) in parts.iter().enumerate() {
        if !selected[index] {
            continue;
        }
        if !second_spans.is_empty() {
            second_spans.push(span(separator, app.theme.muted()));
            used += separator_width;
        }
        if let Some(offset) = part.cursor {
            search_cursor_x = Some(used + offset);
        }
        second_spans.extend(part.spans.iter().cloned());
        used += part.width;
    }
    if selected.iter().any(|kept| !kept) {
        let marker = app.theme.ellipsis();
        let marker_width = text::display_width(marker);
        if used + separator_width + marker_width <= width {
            second_spans.push(span(separator, app.theme.muted()));
            second_spans.push(span(marker, app.theme.muted()));
        } else if used + marker_width <= width {
            second_spans.push(span(marker, app.theme.muted()));
        }
    }
    frame.render_widget(
        Paragraph::new(Text::from(vec![first, line(second_spans)])),
        area,
    );
    search_cursor_x
        .filter(|x| *x < width)
        .map(|x| (area.x + x as u16, area.y + 1))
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
        (tr!(app.lang, Key::SyncNeeded).to_string(), true)
    } else {
        (tr!(app.lang, Key::SyncUpToDate).to_string(), false)
    }
}

fn render_browser(frame: &mut Frame, area: Rect, app: &App) {
    match body_layout(area) {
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
    let language = app.lang;
    let focus = if app.focus == Focus::List {
        tr!(language, Key::FocusTag)
    } else {
        ""
    };
    let title = tr!(language, Key::ListTitle, app.visible.len(), position, focus);
    let container = block(&title, app.theme);
    let inner = container.inner(area);
    if app.visible.is_empty() {
        let message = if app.snapshot.aliases.is_empty() {
            vec![
                line(vec![span(
                    tr!(language, Key::EmptyNoAliases),
                    app.theme.muted(),
                )]),
                line(vec![span(
                    tr!(language, Key::EmptyNoAliasesHint),
                    app.theme.muted(),
                )]),
            ]
        } else {
            vec![
                line(vec![span(
                    tr!(language, Key::EmptyNoMatches),
                    app.theme.muted(),
                )]),
                line(vec![span(
                    tr!(language, Key::EmptyNoMatchesHint),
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
        .map(|alias| {
            let marked = app.selection_mode.then(|| app.marked.contains(&alias.id));
            ListItem::new(list_line(
                alias,
                inner.width as usize,
                app.theme,
                language,
                marked,
            ))
        })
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

fn list_line(
    alias: &AliasRecord,
    width: usize,
    theme: Theme,
    language: Language,
    marked: Option<bool>,
) -> Line<'static> {
    let mut spans = Vec::new();
    let mut used = 0usize;
    if let Some(marked) = marked {
        spans.push(span(
            if marked { "[x]" } else { "[ ]" },
            if marked {
                theme.accent()
            } else {
                theme.muted()
            },
        ));
        spans.push(span(" ", Style::default()));
        used += 4;
    }
    let marker_style = if alias.enabled {
        theme.success()
    } else {
        theme.muted()
    };
    spans.push(span(theme.enabled_marker(alias.enabled), marker_style));
    spans.push(span(" ", Style::default()));
    used += 5;
    let name_width = width.saturating_sub(used).clamp(8, 24);
    spans.push(span(
        text::fit(&alias.name, name_width, theme.ascii),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    used += name_width + 1;
    // Extra columns appear when the bordered list pane itself is at least
    // 90 / 110 columns wide (the inner text width is two cells narrower).
    let pane_width = width.saturating_add(2);
    let show_shells = pane_width >= 90;
    let show_tags = pane_width >= 110;
    let shells_width = if show_shells { 18 } else { 0 };
    let tags_width = if show_tags { 20 } else { 0 };
    let target_width = width.saturating_sub(used + shells_width + tags_width + 2);
    if target_width > 0 {
        spans.push(span(" ", Style::default()));
        spans.push(span(
            text::truncate_display(
                &target_summary_in(language, alias),
                target_width,
                theme.ascii,
            ),
            Style::default(),
        ));
    }
    // Extra wide-list columns carry a short localized prefix (`sh:` / `tg:`)
    // so appended values are not mistaken for part of the target column.
    if show_shells {
        spans.push(span(" ", Style::default()));
        let prefix = tr!(language, Key::ListShellsPrefix);
        let prefix_width = text::display_width(prefix);
        spans.push(span(prefix, theme.muted()));
        spans.push(span(
            text::truncate_display(
                &shell_summary(&alias.shells),
                shells_width.saturating_sub(prefix_width),
                theme.ascii,
            ),
            theme.muted(),
        ));
    }
    if show_tags {
        spans.push(span(" ", Style::default()));
        let prefix = tr!(language, Key::ListTagsPrefix);
        let prefix_width = text::display_width(prefix);
        spans.push(span(prefix, theme.muted()));
        spans.push(span(
            text::truncate_display(
                &alias.tags.join(","),
                tags_width.saturating_sub(prefix_width),
                theme.ascii,
            ),
            theme.muted(),
        ));
    }
    line(spans)
}

#[allow(dead_code)]
pub fn target_summary(alias: &AliasRecord) -> String {
    target_summary_in(Language::En, alias)
}

pub fn target_summary_in(language: Language, alias: &AliasRecord) -> String {
    if alias.target_type == TargetType::ChangeDirectory {
        return tr!(
            language,
            Key::TargetSummaryCd,
            alias
                .working_directory
                .as_deref()
                .unwrap_or(&alias.executable)
        );
    }
    let mut summary = alias.executable.clone();
    let count = alias.fixed_args.len();
    if count > 0 {
        summary.push_str(&if count == 1 {
            tr!(language, Key::TargetSummaryArgOne, count)
        } else {
            tr!(language, Key::TargetSummaryArgs, count)
        });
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
    let language = app.lang;
    let focus = if app.focus == Focus::Detail {
        tr!(language, Key::FocusTag)
    } else {
        ""
    };
    let mut title = match &app.screen {
        Screen::Browse if app.wide_layout || !app.show_detail => {
            tr!(language, Key::DetailTitleEnter, focus)
        }
        _ => tr!(language, Key::DetailTitleBack, focus),
    };
    let metrics = app.detail_metrics;
    let range = if metrics.rows == 0 {
        tr!(language, Key::RowsZero).to_string()
    } else {
        let first_row = (app.detail_scroll as usize + 1).min(metrics.rows);
        let last_row = (app.detail_scroll as usize + metrics.height).min(metrics.rows);
        tr!(language, Key::RowsRange, first_row, last_row, metrics.rows)
    };
    title = format!("{title}  {range}");
    let container = block(&title, app.theme);
    let Some(alias) = app.selected_alias() else {
        frame.render_widget(
            Paragraph::new(Text::from(vec![line(vec![span(
                tr!(language, Key::NoAliasSelected),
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

fn path_mode_label_in(language: Language, mode: &aliasmgr_core::model::PathMode) -> &'static str {
    match mode {
        aliasmgr_core::model::PathMode::Absolute => Key::PathModeAbsolute.text(language),
        aliasmgr_core::model::PathMode::RelativeToWorkingDirectory => {
            Key::PathModeRelative.text(language)
        }
    }
}

fn restriction_mode_label_in(
    language: Language,
    mode: Option<aliasmgr_core::model::RestrictionMode>,
) -> &'static str {
    match mode {
        None => Key::RestrictionNone.text(language),
        Some(aliasmgr_core::model::RestrictionMode::Whitelist) => {
            Key::RestrictionWhitelist.text(language)
        }
        Some(aliasmgr_core::model::RestrictionMode::Blacklist) => {
            Key::RestrictionBlacklist.text(language)
        }
    }
}

fn restriction_text_in(
    language: Language,
    restriction: &Option<aliasmgr_core::model::PathRestriction>,
) -> String {
    match restriction {
        Some(value) => tr!(
            language,
            Key::RestrictionValue,
            restriction_mode_label_in(language, Some(value.mode)),
            value.paths.join(", ")
        ),
        None => Key::RestrictionNone.text(language).to_string(),
    }
}

/// Display value for an environment entry: sensitive keys are always `***`
/// (even when empty, and never their length); non-sensitive values are shown
/// sanitized with an explicit empty marker.
fn env_display_value(language: Language, key: &str, value: &str) -> String {
    if crate::text::is_sensitive_key(key) {
        "***".to_string()
    } else if value.is_empty() {
        Key::EmptyEntry.text(language).to_string()
    } else {
        text::one_line(value)
    }
}

fn detail_lines(app: &App, alias: &AliasRecord) -> Vec<Line<'static>> {
    let language = app.lang;
    let theme = app.theme;
    let mut lines = Vec::new();
    lines.push(line(vec![
        span(alias.name.clone(), theme.title()),
        span("  ", Style::default()),
        span(theme.enabled_marker(alias.enabled), theme.success()),
        span(
            tr!(language, Key::DBRevision, alias.revision),
            theme.muted(),
        ),
    ]));
    if !alias.description.is_empty() {
        lines.push(line(vec![
            span(tr!(language, Key::DescriptionLabel), theme.label()),
            span(text::one_line(&alias.description), Style::default()),
        ]));
    }
    lines.push(line(vec![
        span(tr!(language, Key::TargetTypeLabel), theme.label()),
        span(
            target_type_label_in(language, &alias.target_type),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span("  ", Style::default()),
        span(
            target_type_semantics_in(language, &alias.target_type).to_string(),
            theme.muted(),
        ),
    ]));
    lines.push(line(vec![
        span(tr!(language, Key::ExecutableLabel), theme.label()),
        span(text::one_line(&alias.executable), Style::default()),
    ]));
    lines.push(line(vec![
        span(tr!(language, Key::FixedArgsLabel), theme.label()),
        span(
            tr!(language, Key::FixedArgsSummary, alias.fixed_args.len()),
            theme.muted(),
        ),
    ]));
    for (index, argument) in alias.fixed_args.iter().enumerate() {
        lines.push(line(vec![
            span(format!("  [{index}] "), theme.muted()),
            if argument.is_empty() {
                span(tr!(language, Key::EmptyString), theme.warning())
            } else {
                span(text::one_line(argument), Style::default())
            },
        ]));
    }
    lines.push(line(vec![
        span(tr!(language, Key::PassUserArgsLabel), theme.label()),
        span(
            if alias.pass_args {
                tr!(language, Key::Yes)
            } else {
                tr!(language, Key::No)
            }
            .to_string(),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![span(
        tr!(language, Key::ArgvPreviewHeading),
        theme.label(),
    )]));
    match render_argv(alias, &["<arg1>".to_string(), "<arg2>".to_string()]) {
        Ok(argv) => {
            for (index, value) in argv.iter().enumerate() {
                lines.push(line(vec![
                    span(format!("  {index}: "), theme.muted()),
                    if value.is_empty() {
                        span(tr!(language, Key::EmptyString), theme.warning())
                    } else {
                        span(text::one_line(value), Style::default())
                    },
                ]));
            }
            lines.push(line(vec![span(
                tr!(language, Key::ArgvInsertHint),
                theme.muted(),
            )]));
        }
        Err(error) => lines.push(line(vec![span(
            tr!(
                language,
                Key::ArgvUnavailable,
                text::one_line(&error.to_string())
            ),
            theme.error(),
        )])),
    }
    lines.push(line(vec![
        span(tr!(language, Key::ShellsLabel), theme.label()),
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
        span(tr!(language, Key::TagsLabel), theme.label()),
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
        span(tr!(language, Key::WorkingDirLabel), theme.label()),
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
        span(tr!(language, Key::PathModeLabel), theme.label()),
        span(
            path_mode_label_in(language, &alias.path_mode).to_string(),
            Style::default(),
        ),
    ]));
    match &alias.restriction {
        Some(restriction) => {
            lines.push(line(vec![
                span(tr!(language, Key::RestrictionLabel), theme.label()),
                span(
                    tr!(
                        language,
                        Key::RestrictionValue,
                        restriction_mode_label_in(language, Some(restriction.mode)),
                        restriction.paths.join(", ")
                    ),
                    Style::default(),
                ),
            ]));
        }
        None => lines.push(line(vec![
            span(tr!(language, Key::RestrictionLabel), theme.label()),
            span(tr!(language, Key::RestrictionNone), theme.muted()),
        ])),
    }
    lines.push(line(vec![span(
        tr!(language, Key::EnvironmentDetail, alias.environment.len()),
        theme.label(),
    )]));
    for (key, value) in &alias.environment {
        // M-21: only sensitive keys are masked (shared CLI rule); other values
        // stay visible like CLI `get`/`list`.
        lines.push(line(vec![
            span(format!("  {}=", text::one_line(key)), Style::default()),
            span(
                env_display_value(language, key, value),
                if crate::text::is_sensitive_key(key) {
                    theme.muted()
                } else {
                    Style::default()
                },
            ),
        ]));
    }
    lines.push(line(vec![span(
        tr!(language, Key::StatusLayersHeading),
        theme.title(),
    )]));
    for status in data::four_layer_lines_in(language, &app.snapshot, alias) {
        lines.push(line(vec![span(
            format!("  {}", text::one_line(&status)),
            theme.muted(),
        )]));
    }
    for shell in &alias.shells {
        lines.push(line(vec![
            span(
                tr!(language, Key::ReloadLabel, shell_label(shell)),
                theme.muted(),
            ),
            span(
                text::one_line(&sync::reload_command(&app.root, shell)),
                Style::default(),
            ),
        ]));
    }
    let saving_note = if crate::data::auto_sync_enabled(&app.root) {
        Key::SavingNoteAuto
    } else {
        Key::SavingNote
    };
    lines.push(line(vec![span(
        tr!(language, saving_note),
        theme.warning(),
    )]));
    lines.push(line(vec![span(
        tr!(language, Key::UpdatedLabel, alias.updated_at.to_rfc3339()),
        theme.muted(),
    )]));
    lines
}

/// Wrapped row count using ratatui's own `Paragraph::line_count` (WordWrapper
/// with grapheme and UnicodeWidthStr rules), so scroll bounds match what
/// actually renders for grapheme clusters (ZWJ emoji), NBSP, indentation and
/// long tokens. All wrapped panes use `Wrap { trim: false }`.
pub(crate) fn wrapped_rows(lines: &[Line<'static>], width: usize) -> usize {
    if width == 0 {
        return lines.len().max(1);
    }
    let text = Text::from(lines.to_vec());
    Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .line_count(width.min(u16::MAX as usize) as u16)
}

fn wrapped_text_rows(text: &str, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let line = Line::from(text.to_string());
    wrapped_rows(std::slice::from_ref(&line), width).max(1)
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
    let language = app.lang;
    let focus = tr!(
        language,
        Key::EditorFocusTag,
        editor.field.label_in(language)
    );
    let title = if editor.is_dirty() {
        format!("{} *{focus}", editor.title_in(language))
    } else {
        format!("{}{focus}", editor.title_in(language))
    };
    let (fields, side) = editor_panes(area);
    let (lines, _, _) = editor_lines(editor, language, app.theme);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((editor.scroll, 0)),
        fields,
    );
    let info = editor_side_lines(
        editor,
        language,
        app.theme,
        crate::data::auto_sync_enabled(&app.root),
    );
    let side_title = format!("{}  PgUp/PgDn", tr!(language, Key::DraftChecksTitle));
    frame.render_widget(
        Paragraph::new(Text::from(info))
            .block(block(&side_title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((editor.side_scroll, 0)),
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

pub(crate) fn input_spans(input: &crate::input::TextInput, theme: Theme) -> Vec<Span<'static>> {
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

fn editor_lines(
    editor: &Editor,
    language: Language,
    theme: Theme,
) -> (Vec<Line<'static>>, usize, Option<usize>) {
    let mut lines = Vec::new();
    let mut selected_line = 0;
    let mut cursor_line = None;
    if let Some(error) = &editor.error {
        let label = error
            .field
            .map(|field| field.label_in(language))
            .unwrap_or(tr!(language, Key::RecordFallback));
        lines.push(line(vec![span(
            format!("! {}: {}", label, text::one_line(&error.message)),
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
                    span(format!("{}: ", field.label_in(language)), theme.label()),
                ];
                if selected {
                    cursor_line = Some(lines.len());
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
                    span(tr!(language, Key::TargetTypeLabel), theme.label()),
                    span(
                        tr!(
                            language,
                            Key::TargetTypeChangeHint,
                            target_type_label_in(language, &editor.draft.target_type)
                        ),
                        Style::default(),
                    ),
                ]));
            }
            Field::FixedArgs => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        tr!(
                            language,
                            Key::FixedArgsFieldLabel,
                            editor.draft.fixed_args.len()
                        ),
                        theme.label(),
                    ),
                    span(tr!(language, Key::ListEditHint), theme.muted()),
                ]));
                if editor.draft.fixed_args.is_empty() {
                    lines.push(line(vec![span(
                        tr!(language, Key::NoneEntry),
                        theme.muted(),
                    )]));
                }
                for (index, argument) in editor.draft.fixed_args.iter().enumerate() {
                    let row_selected = selected && index == editor.cursor;
                    let style = if row_selected {
                        theme.selected()
                    } else {
                        Style::default()
                    };
                    let value = if argument.is_empty() {
                        tr!(language, Key::EmptyString).to_string()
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
                        let mut spans =
                            vec![span(tr!(language, Key::EditListPrefix), theme.accent())];
                        spans.extend(input_spans(input, theme));
                        cursor_line = Some(lines.len());
                        lines.push(line(spans));
                    }
                }
            }
            Field::PassArgs => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        tr!(
                            language,
                            Key::PassArgsToggleLine,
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
                    span(tr!(language, Key::ShellsFieldLabel), theme.label()),
                    span(tr!(language, Key::ShellsToggleHint), theme.muted()),
                ]));
                for (index, shell) in choices.iter().enumerate() {
                    let checked = editor.draft.shells.contains(shell);
                    let row_selected = selected && index == editor.shell_cursor;
                    let state = editor
                        .shell_choice_states
                        .get(shell)
                        .map(|state| state.label_in(language))
                        .unwrap_or(tr!(language, Key::NotChecked));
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
                        tr!(language, Key::TagsFieldLabel, editor.draft.tags.len()),
                        theme.label(),
                    ),
                    span(tr!(language, Key::ListEditHint), theme.muted()),
                ]));
                if editor.draft.tags.is_empty() {
                    lines.push(line(vec![span(
                        tr!(language, Key::NoneEntry),
                        theme.muted(),
                    )]));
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
                        let mut spans =
                            vec![span(tr!(language, Key::EditListPrefix), theme.accent())];
                        spans.extend(input_spans(input, theme));
                        cursor_line = Some(lines.len());
                        lines.push(line(spans));
                    }
                }
            }
            Field::Environment => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        tr!(
                            language,
                            Key::EnvironmentEditorLabel,
                            editor.draft.environment.len()
                        ),
                        theme.label(),
                    ),
                    span(tr!(language, Key::EnvironmentEditHint), theme.muted()),
                ]));
                if editor.draft.environment.is_empty() {
                    lines.push(line(vec![span(
                        tr!(language, Key::NoneEntry),
                        theme.muted(),
                    )]));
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
                                    tr!(language, Key::EmptyKey).to_string()
                                } else {
                                    text::one_line(key)
                                },
                                env_display_value(language, key, value)
                            ),
                            style,
                        ),
                    ]));
                }
                if selected && editor.field == Field::Environment {
                    if let Some(input) = &editor.list_input {
                        let mut spans = vec![span(
                            if editor.list_input_stage == crate::model::ListInputStage::EnvKey {
                                tr!(language, Key::EnvEditKeyHint)
                            } else {
                                tr!(language, Key::EnvEditValueHint)
                            },
                            theme.accent(),
                        )];
                        spans.extend(input_spans(input, theme));
                        cursor_line = Some(lines.len());
                        lines.push(line(spans));
                    }
                }
            }
            Field::PathMode => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(tr!(language, Key::PathModeLabel), theme.label()),
                    span(
                        path_mode_label_in(language, &editor.draft.path_mode).to_string(),
                        Style::default(),
                    ),
                    span(tr!(language, Key::PathModeToggleHint), theme.muted()),
                ]));
            }
            Field::RestrictionMode => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(tr!(language, Key::RestrictionLabel), theme.label()),
                    span(
                        restriction_mode_label_in(language, editor.draft.restriction_mode)
                            .to_string(),
                        Style::default(),
                    ),
                    span(tr!(language, Key::RestrictionChangeHint), theme.muted()),
                ]));
            }
            Field::RestrictionPaths => {
                lines.push(line(vec![
                    span(field_prefix(selected), theme.accent()),
                    span(
                        tr!(
                            language,
                            Key::RestrictionPathsLabel,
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
                                tr!(language, Key::EmptyEntry).to_string()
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
                        let mut spans =
                            vec![span(tr!(language, Key::EditListPrefix), theme.accent())];
                        spans.extend(input_spans(input, theme));
                        cursor_line = Some(lines.len());
                        lines.push(line(spans));
                    }
                }
            }
        }
    }
    lines.push(line(vec![span(
        if editor.advanced {
            tr!(language, Key::F3Hide)
        } else {
            tr!(language, Key::F3Show)
        },
        theme.muted(),
    )]));
    (lines, selected_line, cursor_line)
}

fn editor_side_status_key(editor: &Editor, language: Language) -> String {
    let validation = match editor.validate_now_in(language) {
        Ok(_) => "ok".to_string(),
        Err(error) => format!("err:{:?}:{}", error.field, error.message),
    };
    format!("{validation}|{:?}", editor.conflict_revision)
}

fn editor_side_lines(
    editor: &Editor,
    language: Language,
    theme: Theme,
    auto_sync: bool,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    // Validation first: in a narrow 80x24 frame the side pane is only a few
    // rows tall, and the live core validation result plus any conflict must
    // never be pushed below the argv preview. Target semantics follows, then
    // the argv preview, then the save/sync notes (reachable with PgUp/PgDn).
    match editor.validate_now_in(language) {
        Ok(_) => lines.push(line(vec![span(
            tr!(language, Key::CoreValidateOk),
            theme.success(),
        )])),
        Err(error) => {
            let label = error
                .field
                .map(|field| field.label_in(language))
                .unwrap_or(tr!(language, Key::RecordFallback));
            lines.push(line(vec![span(
                format!("! {}: {}", label, text::one_line(&error.message)),
                theme.error(),
            )]));
        }
    }
    if let Some(revision) = editor.conflict_revision {
        lines.push(line(vec![span(
            tr!(language, Key::ConflictRevision, revision),
            theme.warning(),
        )]));
    }
    lines.push(line(vec![span(
        tr!(language, Key::TargetSemanticsHeading),
        theme.title(),
    )]));
    lines.push(line(vec![span(
        target_type_semantics_in(language, &editor.draft.target_type).to_string(),
        theme.muted(),
    )]));
    lines.push(Line::default());
    lines.push(line(vec![span(
        tr!(language, Key::ArgvPreviewHeading),
        theme.title(),
    )]));
    lines.push(line(vec![span(
        tr!(language, Key::ArgvPreviewHint),
        theme.muted(),
    )]));
    match editor.draft.argv_preview_in(language, &editor.base) {
        Ok(argv) => {
            for (index, value) in argv.iter().enumerate() {
                lines.push(line(vec![
                    span(format!("{index}: "), theme.muted()),
                    if value.is_empty() {
                        span(tr!(language, Key::EmptyString), theme.warning())
                    } else {
                        span(text::one_line(value), Style::default())
                    },
                ]));
            }
        }
        Err(error) => {
            let label = error
                .field
                .map(|field| field.label_in(language))
                .unwrap_or(tr!(language, Key::RecordFallback));
            lines.push(line(vec![span(
                format!("! {}: {}", label, text::one_line(&error.message)),
                theme.error(),
            )]));
        }
    }
    lines.push(Line::default());
    // M-05: copy follows the effective runtime.auto_sync setting instead of
    // always claiming Sync is a separate manual step.
    if auto_sync {
        lines.push(line(vec![span(
            tr!(language, Key::CtrlSWritesNoteAuto),
            theme.muted(),
        )]));
        lines.push(line(vec![span(
            tr!(language, Key::SyncReloadNoteAuto),
            theme.muted(),
        )]));
    } else {
        lines.push(line(vec![span(
            tr!(language, Key::CtrlSWritesNote),
            theme.muted(),
        )]));
        lines.push(line(vec![span(
            tr!(language, Key::SyncReloadNote),
            theme.muted(),
        )]));
    }
    lines
}

fn names_line(
    language: Language,
    label: &str,
    names: &[String],
    theme: Theme,
) -> Option<Line<'static>> {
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
        tr!(language, Key::NamesMore, names.len() - 8)
    } else {
        String::new()
    };
    Some(line(vec![
        span(format!("{label}: "), theme.label()),
        span(format!("{shown}{suffix}"), Style::default()),
    ]))
}

fn import_title(language: Language, state: &ImportState) -> &'static str {
    match state.phase {
        ImportPhase::Input => tr!(language, Key::ImportTitleInput),
        ImportPhase::Preview if state.busy => tr!(language, Key::ImportTitlePreviewWorking),
        ImportPhase::Preview => tr!(language, Key::ImportTitlePreview),
        ImportPhase::Confirming => tr!(language, Key::ImportTitleConfirming),
        ImportPhase::Result => tr!(language, Key::ImportTitleResult),
    }
}

fn import_lines(language: Language, state: &ImportState, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut path_spans = vec![span(tr!(language, Key::LabelFile), theme.label())];
    if state.phase == ImportPhase::Input {
        path_spans.extend(input_spans(&state.path_input, theme));
    } else {
        path_spans.push(span(
            state
                .path
                .as_ref()
                .map(|path| text::one_line(&path.display().to_string()))
                .unwrap_or_else(|| tr!(language, Key::NoneValue).to_string()),
            Style::default(),
        ));
    }
    lines.push(line(path_spans));
    lines.push(line(vec![
        span(tr!(language, Key::LabelFormat), theme.label()),
        span(
            if state.path.is_some() {
                tr!(language, Key::FormatExtension, state.format())
            } else {
                tr!(language, Key::FormatHint).to_string()
            },
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span(tr!(language, Key::LabelConflictStrategy), theme.label()),
        span(
            strategy_label_in(language, state.strategy).to_string(),
            Style::default(),
        ),
        span(tr!(language, Key::StrategyHint), theme.muted()),
    ]));
    if state.busy {
        lines.push(Line::default());
        lines.push(line(vec![span(
            tr!(language, Key::ImportBusyHint),
            theme.warning(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(Line::default());
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            theme.error(),
        )]));
    }
    if let Some(report) = &state.report {
        lines.push(Line::default());
        lines.push(line(vec![span(
            tr!(
                language,
                Key::ReportCounts,
                report.imported.len(),
                report.skipped.len(),
                report.unsupported.len(),
                report.warnings.len()
            ),
            theme.title(),
        )]));
        for (label, names) in [
            (tr!(language, Key::LabelImported), &report.imported),
            (tr!(language, Key::LabelSkipped), &report.skipped),
            (tr!(language, Key::LabelUnsupported), &report.unsupported),
        ] {
            if let Some(value) = names_line(language, label, names, theme) {
                lines.push(value);
            }
        }
        if !report.warnings.is_empty() {
            lines.push(line(vec![span(
                tr!(language, Key::LabelWarnings),
                theme.warning(),
            )]));
            for warning in &report.warnings {
                lines.push(line(vec![
                    span("  ! ", theme.warning()),
                    span(text::one_line(warning), Style::default()),
                ]));
            }
        }
        match state.phase {
            ImportPhase::Preview if !state.busy => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    tr!(language, Key::ImportPreviewOnlyHint),
                    theme.warning(),
                )]));
            }
            ImportPhase::Preview => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    tr!(language, Key::ImportRefreshingHint),
                    theme.warning(),
                )]));
            }
            ImportPhase::Confirming => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    tr!(language, Key::ImportConfirmingHint),
                    theme.warning(),
                )]));
            }
            ImportPhase::Result => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    tr!(language, Key::ImportCommittedHint),
                    theme.success(),
                )]));
            }
            ImportPhase::Input => {}
        }
    } else if state.phase == ImportPhase::Input {
        lines.push(Line::default());
        lines.push(line(vec![span(
            tr!(language, Key::ImportInputHint),
            theme.muted(),
        )]));
    }
    lines
}

fn render_import(frame: &mut Frame, area: Rect, app: &App, state: &ImportState) {
    let language = app.lang;
    let title = import_title(language, state);
    let lines = import_lines(language, state, app.theme);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn export_title(language: Language, state: &ExportState) -> &'static str {
    match state.phase {
        ExportPhase::Input => tr!(language, Key::ExportTitleInput),
        ExportPhase::ConfirmOverwrite => tr!(language, Key::ExportTitleOverwrite),
        ExportPhase::Result => tr!(language, Key::ExportTitleResult),
    }
}

fn export_lines(
    language: Language,
    state: &ExportState,
    theme: Theme,
    alias_count: usize,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut path_spans = vec![span(tr!(language, Key::LabelFile), theme.label())];
    if state.phase == ExportPhase::Input {
        path_spans.extend(input_spans(&state.path_input, theme));
    } else {
        path_spans.push(span(
            state
                .path
                .as_ref()
                .map(|path| text::one_line(&path.display().to_string()))
                .unwrap_or_else(|| tr!(language, Key::NoneValue).to_string()),
            Style::default(),
        ));
    }
    lines.push(line(path_spans));
    lines.push(line(vec![
        span(tr!(language, Key::LabelFormat), theme.label()),
        span(
            if state.path.is_some() {
                tr!(language, Key::FormatExtension, state.format())
            } else {
                tr!(language, Key::FormatHint).to_string()
            },
            Style::default(),
        ),
    ]));
    lines.push(line(vec![
        span(tr!(language, Key::LabelScope), theme.label()),
        span(
            tr!(language, Key::ExportScopeAll, alias_count),
            Style::default(),
        ),
    ]));
    lines.push(line(vec![span(
        tr!(language, Key::ExportSensitiveHint),
        theme.muted(),
    )]));
    if state.busy {
        lines.push(Line::default());
        lines.push(line(vec![span(
            tr!(language, Key::ExportBusyHint),
            theme.warning(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(Line::default());
        lines.push(line(vec![span(
            format!("! {}", text::one_line(error)),
            theme.error(),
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
                    tr!(language, Key::ExportInputHint),
                    theme.muted(),
                )]));
            }
            ExportPhase::ConfirmOverwrite => {
                lines.push(Line::default());
                lines.push(line(vec![span(
                    tr!(language, Key::ExportOverwriteHint),
                    theme.warning(),
                )]));
            }
            ExportPhase::Result => {
                if let Some(summary) = &state.summary {
                    lines.push(Line::default());
                    lines.push(line(vec![span(
                        tr!(
                            language,
                            Key::ExportResult,
                            summary.count,
                            summary.format,
                            text::one_line(&summary.path.display().to_string())
                        ),
                        theme.success(),
                    )]));
                    lines.push(line(vec![span(
                        tr!(language, Key::EscReturnsHint),
                        theme.muted(),
                    )]));
                }
            }
        }
    }
    lines
}

fn render_export(frame: &mut Frame, area: Rect, app: &App, state: &ExportState) {
    let language = app.lang;
    let title = export_title(language, state);
    let lines = export_lines(language, state, app.theme, app.snapshot.aliases.len());
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn settings_lines(
    language: Language,
    state: &SettingsState,
    theme: Theme,
    width: usize,
) -> (Vec<Line<'static>>, Vec<usize>, Option<usize>) {
    let mut lines = vec![
        line(vec![
            span(tr!(language, Key::SettingsConfigDir), theme.label()),
            span(
                text::one_line(&state.config_dir.display().to_string()),
                Style::default(),
            ),
            span(tr!(language, Key::SettingsFixedAtStartup), theme.muted()),
        ]),
        line(vec![span(
            tr!(language, Key::SettingsConfigRootHint),
            theme.muted(),
        )]),
        line(vec![span(
            tr!(language, Key::SettingsSharedHint),
            theme.muted(),
        )]),
        Line::default(),
    ];
    let mut error_line = None;
    if let Some(error) = &state.error {
        let label = error
            .field
            .map(|field| field.label_in(language))
            .unwrap_or_else(|| tr!(language, Key::ConfigToml).to_string());
        error_line = Some(lines.len());
        lines.push(line(vec![span(
            format!("! {}: {}", label, text::one_line(&error.message)),
            theme.error(),
        )]));
        lines.push(Line::default());
    }
    let mut field_lines = Vec::with_capacity(SettingsField::ALL.len());
    for field in SettingsField::ALL {
        let selected = state.field == field;
        field_lines.push(lines.len());
        let mut spans = vec![
            span(if selected { "> " } else { "  " }, theme.accent()),
            span(format!("{}: ", field.label_in(language)), theme.label()),
        ];
        if selected && field.is_text() {
            spans.extend(input_spans(&state.input, theme));
        } else {
            spans.push(span(
                text::one_line(&state.draft.display_in(language, field)),
                if selected {
                    theme.selected()
                } else {
                    Style::default()
                },
            ));
        }
        lines.push(line(spans));
    }
    lines.push(Line::default());
    lines.push(line(vec![span(
        tr!(language, Key::SettingsEffectsHeading),
        theme.title(),
    )]));
    let auto_sync_effect = if state.draft.auto_sync {
        Key::EffectAutoSync
    } else {
        Key::EffectAutoSyncOff
    };
    for effect in [
        Key::EffectBackups,
        Key::EffectDefaultShell,
        Key::EffectLanguage,
        Key::EffectAllowRelative,
        auto_sync_effect,
        Key::EffectShellPanel,
    ] {
        // M-17: long Effects paragraphs wrap with a hanging indent instead of
        // starting continuation rows at column 0.
        lines.extend(crate::text::wrap_hanging(
            line(vec![span(effect.text(language), theme.muted())]),
            width.max(1),
        ));
    }
    (lines, field_lines, error_line)
}

fn render_settings(frame: &mut Frame, area: Rect, app: &App, state: &SettingsState) {
    let language = app.lang;
    let title = tr!(language, Key::SettingsTitle, state.field.label_in(language));
    let width = area.width.saturating_sub(2).max(1) as usize;
    let (lines, _, _) = settings_lines(language, state, app.theme, width);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn preview_lines(language: Language, state: &PreviewState, theme: Theme) -> Vec<Line<'static>> {
    if let Some(error) = &state.error {
        vec![line(vec![span(
            tr!(language, Key::PreviewUnavailable, text::one_line(error)),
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
    let language = app.lang;
    let shell = state.shell().map(shell_label).unwrap_or("-");
    let rows = app.preview_rows;
    let first_row = (state.scroll as usize + 1).min(rows);
    let last_row = (state.scroll as usize + app.preview_height).min(rows);
    let position = if rows == 0 {
        tr!(language, Key::RowsZero).to_string()
    } else {
        tr!(language, Key::RowsRange, first_row, last_row, rows)
    };
    // Keep the mode and row labels before the (possibly long) alias name so a
    // narrow title can never hide which preview mode is active.
    let name = text::truncate_display(&state.alias.name, 24, app.theme.ascii);
    let title = tr!(
        language,
        Key::PreviewTitle,
        shell,
        state.mode.label_in(language),
        position,
        name
    );
    frame.render_widget(
        Paragraph::new(Text::from(preview_lines(language, state, app.theme)))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

/// Doctor body lines plus the `[start, len)` line range of each finding
/// (including its trailing blank separator) so selection tracking can use the
/// finding's real wrapped height instead of a one-row approximation.
fn doctor_content(
    language: Language,
    state: &DoctorState,
    theme: Theme,
) -> (Vec<Line<'static>>, Vec<(usize, usize)>) {
    let mut lines = Vec::new();
    let mut ranges = Vec::new();
    if state.busy {
        lines.push(line(vec![span(
            tr!(language, Key::DoctorScanning),
            theme.muted(),
        )]));
    }
    if let Some(error) = &state.error {
        lines.push(line(vec![span(
            tr!(language, Key::DoctorFailed, text::one_line(error)),
            theme.error(),
        )]));
    }
    if !state.busy && state.findings.is_empty() && state.error.is_none() {
        lines.push(line(vec![span(
            tr!(language, Key::DoctorNoFindings),
            theme.success(),
        )]));
        lines.push(line(vec![span(
            tr!(language, Key::DoctorNoFindingsHint),
            theme.muted(),
        )]));
    }
    for (index, finding) in state.findings.iter().enumerate() {
        let start = lines.len();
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
            text::one_line(&i18n::doctor_message(language, finding)),
            if selected {
                theme.selected()
            } else {
                Style::default()
            },
        ));
        spans.push(span(format!("  ({})", finding.code), theme.muted()));
        lines.push(line(spans));
        if let Some(action) = i18n::doctor_action(language, finding) {
            lines.push(line(vec![span(
                tr!(language, Key::DoctorActionPrefix, text::one_line(&action)),
                theme.success(),
            )]));
        }
        if let Some(detail) = &finding.detail {
            lines.push(line(vec![span(
                tr!(language, Key::DoctorDetailPrefix, text::one_line(detail)),
                theme.muted(),
            )]));
        }
        lines.push(Line::default());
        ranges.push((start, lines.len() - start));
    }
    (lines, ranges)
}

fn doctor_lines(language: Language, state: &DoctorState, theme: Theme) -> Vec<Line<'static>> {
    doctor_content(language, state, theme).0
}

fn render_doctor(frame: &mut Frame, area: Rect, app: &App, state: &DoctorState) {
    let language = app.lang;
    let position = if state.findings.is_empty() {
        "0/0".to_string()
    } else {
        format!("{}/{}", state.selected + 1, state.findings.len())
    };
    let rows = app.doctor_rows;
    let first_row = (state.scroll as usize + 1).min(rows);
    let last_row = (state.scroll as usize + app.doctor_height).min(rows);
    let range = if rows == 0 {
        tr!(language, Key::RowsZero).to_string()
    } else {
        tr!(language, Key::RowsRange, first_row, last_row, rows)
    };
    let title = tr!(
        language,
        Key::DoctorTitle,
        state.findings.len(),
        position,
        range
    );
    frame.render_widget(
        Paragraph::new(Text::from(doctor_lines(language, state, app.theme)))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn render_scroll(frame: &mut Frame, area: Rect, app: &App, state: &ScrollState, wrap: bool) {
    let lines = help_render_lines(state);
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

fn sync_report_title(language: Language, state: &SyncReportState) -> String {
    let heading = match &state.auto {
        Some(reason) => tr!(
            language,
            Key::SyncAutoTitle,
            i18n::reason_label(language, reason)
        ),
        None if state.retry => tr!(language, Key::SyncRetryTitle).to_string(),
        None => tr!(language, Key::SyncResultsTitle).to_string(),
    };
    tr!(
        language,
        Key::SyncTitleRevision,
        heading,
        state.run.revision
    )
}

fn sync_report_lines(
    language: Language,
    state: &SyncReportState,
    theme: Theme,
    root: &std::path::Path,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for result in &state.run.results {
        let (marker, style) = match result.status {
            ShellStatus::Ok => ("[ok]", theme.success()),
            ShellStatus::Failed => ("[error]", theme.error()),
            ShellStatus::Stale => ("[warn]", theme.warning()),
            ShellStatus::LoaderMissing | ShellStatus::Unknown => ("[warn]", theme.warning()),
        };
        let status_key = match result.status {
            ShellStatus::Ok => Key::SyncStatusOk,
            ShellStatus::Failed => Key::SyncStatusFailed,
            ShellStatus::Stale => Key::SyncStatusStale,
            ShellStatus::LoaderMissing => Key::SyncStatusLoaderMissing,
            ShellStatus::Unknown => Key::SyncStatusUnknown,
        };
        lines.push(line(vec![
            span(format!("{marker} "), style),
            span(
                format!(
                    "{}: {}",
                    shell_label(&result.shell),
                    status_key.text(language)
                ),
                style,
            ),
        ]));
        lines.push(line(vec![
            span(tr!(language, Key::SyncGeneratedLabel), theme.label()),
            span(
                result.generated_path.display().to_string(),
                Style::default(),
            ),
        ]));
        lines.push(line(vec![
            span(tr!(language, Key::SyncLoaderLabel), theme.label()),
            span(
                if result.loader_installed {
                    tr!(language, Key::SyncLoaderInstalled).to_string()
                } else {
                    let mut message = tr!(language, Key::SyncLoaderNotInstalled).to_string();
                    if let Some(code) = result.loader_error_code.as_deref() {
                        message.push_str(&tr!(language, Key::SyncLoaderCode, code));
                    }
                    message
                },
                theme.muted(),
            ),
        ]));
        if let Some(error) = &result.error {
            lines.push(line(vec![span(format!("  ! {error}"), theme.error())]));
        }
        lines.push(line(vec![
            span(tr!(language, Key::SyncReloadLabel), theme.label()),
            span(
                text::one_line(&sync::reload_command(root, &result.shell)),
                Style::default(),
            ),
        ]));
        lines.push(Line::default());
    }
    lines.push(line(vec![span(
        tr!(language, Key::ReloadNotExecuted),
        theme.warning(),
    )]));
    lines
}

fn render_sync_report(frame: &mut Frame, area: Rect, app: &App, state: &SyncReportState) {
    let language = app.lang;
    let title = sync_report_title(language, state);
    let lines = sync_report_lines(language, state, app.theme, &app.root);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn bulk_skip_label_in(language: Language, reason: BulkSkipReason) -> &'static str {
    let key = match reason {
        BulkSkipReason::AlreadyEnabled => Key::BulkSkipAlreadyEnabled,
        BulkSkipReason::AlreadyDisabled => Key::BulkSkipAlreadyDisabled,
        BulkSkipReason::TagAlreadyPresent => Key::BulkSkipTagAlreadyPresent,
        BulkSkipReason::TagNotPresent => Key::BulkSkipTagNotPresent,
    };
    key.text(language)
}

fn bulk_outcome_text(language: Language, result: &BulkItemResult) -> String {
    match &result.outcome {
        BulkOutcome::Updated => tr!(language, Key::BulkItemUpdated).to_string(),
        BulkOutcome::Skipped(reason) => tr!(
            language,
            Key::BulkItemSkipped,
            bulk_skip_label_in(language, *reason)
        ),
        BulkOutcome::Conflict(message) => {
            tr!(language, Key::BulkItemConflict, text::one_line(message))
        }
        BulkOutcome::NotFound => tr!(language, Key::BulkItemNotFound).to_string(),
        BulkOutcome::Error(message) => {
            tr!(language, Key::BulkItemError, text::one_line(message))
        }
    }
}

fn bulk_result_lines(
    language: Language,
    state: &BulkResultState,
    theme: Theme,
) -> Vec<Line<'static>> {
    let updated = state.results.iter().filter(|r| r.is_updated()).count();
    let skipped = state
        .results
        .iter()
        .filter(|r| matches!(r.outcome, BulkOutcome::Skipped(_)))
        .count();
    let failed = state
        .results
        .iter()
        .filter(|r| r.outcome.is_failed())
        .count();
    let mut lines = vec![
        line(vec![span(
            tr!(language, Key::BulkSummary, updated, skipped, failed),
            theme.title(),
        )]),
        line(vec![span(
            tr!(language, Key::BulkSyncNote, text::one_line(&state.sync)),
            theme.muted(),
        )]),
        Line::default(),
    ];
    for result in &state.results {
        let (marker, style) = match &result.outcome {
            BulkOutcome::Updated => ("[ok]", theme.success()),
            BulkOutcome::Skipped(_) => ("[skip]", theme.muted()),
            BulkOutcome::Conflict(_) | BulkOutcome::NotFound => ("[warn]", theme.warning()),
            BulkOutcome::Error(_) => ("[error]", theme.error()),
        };
        lines.push(line(vec![
            span(format!("{marker} "), style),
            span(text::one_line(&result.name), theme.label()),
            span(": ", theme.muted()),
            span(bulk_outcome_text(language, result), Style::default()),
        ]));
    }
    lines
}

fn render_bulk_result(frame: &mut Frame, area: Rect, app: &App, state: &BulkResultState) {
    let language = app.lang;
    let title = tr!(
        language,
        Key::BulkResultTitle,
        state.operation.label_in(language)
    );
    let lines = bulk_result_lines(language, state, app.theme);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(block(&title, app.theme))
            .wrap(Wrap { trim: false })
            .scroll((state.scroll, 0)),
        area,
    );
}

fn footer_status_text(app: &App) -> String {
    // The embedded setup screen keeps its status in this one place instead of
    // rendering a duplicate status panel inside the body.
    if let Screen::ShellSetup(state) = &app.screen {
        if state.is_result() {
            // The full multi-line result lives in the body; keep the footer to
            // a one-line pointer (m opens the same summary in the message view).
            return format!("[info] {}", tr!(state.lang, Key::SetupResultStatusSummary));
        }
        return format!("[info] {}", text::one_line(state.status_text()));
    }
    let (prefix, _) = match app.status.kind {
        StatusKind::Info => ("[info]", app.theme.muted()),
        StatusKind::Success => ("[ok]", app.theme.success()),
        StatusKind::Warning => ("[warn]", app.theme.warning()),
        StatusKind::Error => ("[error]", app.theme.error()),
    };
    let busy = app
        .busy_label()
        .map(|busy| format!("  |  {}", tr!(app.lang, Key::BusyPrefix, busy)))
        .unwrap_or_default();
    format!("{prefix} {}{busy}", text::one_line(&app.status.text))
}

/// Warnings and errors may use a second line so trailing recovery guidance
/// (`press s to retry`, …) is not silently cut off; other statuses stay on
/// one line. The full message remains available through `!`/`m`.
fn footer_status_rows(app: &App, width: usize) -> usize {
    let text = footer_status_text(app);
    let rows = wrapped_text_rows(&text, width.max(1));
    if matches!(app.screen, Screen::ShellSetup(_)) {
        // Setup prompts (for example the WSL native-path instructions) can be
        // long; give them room instead of truncating the action at the end.
        return rows.clamp(1, 3);
    }
    match app.status.kind {
        StatusKind::Warning | StatusKind::Error => rows.clamp(1, 2),
        _ => 1,
    }
}

fn footer_line_count(app: &App, width: usize) -> usize {
    keybar::render_groups(app.theme, &footer_groups(app), width, 2).len()
        + footer_status_rows(app, width)
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let width = area.width as usize;
    let keys = keybar::render_groups(app.theme, &footer_groups(app), width, 2);
    // The embedded Shell setup status is always its own `[info]` text; style
    // it with the info (muted) style regardless of the old App status kind.
    let style = if matches!(app.screen, Screen::ShellSetup(_)) {
        app.theme.muted()
    } else {
        match app.status.kind {
            StatusKind::Info => app.theme.muted(),
            StatusKind::Success => app.theme.success(),
            StatusKind::Warning => app.theme.warning(),
            StatusKind::Error => app.theme.error(),
        }
    };
    let status = footer_status_text(app);
    let status_rows = footer_status_rows(app, width) as u16;
    let key_height = (keys.len() as u16).min(area.height.saturating_sub(status_rows));
    if key_height > 0 {
        let key_area = Rect::new(area.x, area.y, area.width, key_height);
        frame.render_widget(Paragraph::new(Text::from(keys)), key_area);
    }
    let status_area = Rect::new(
        area.x,
        area.y + key_height,
        area.width,
        status_rows.min(area.height.saturating_sub(key_height)),
    );
    if status_rows > 1 {
        frame.render_widget(
            Paragraph::new(Text::from(vec![Line::from(Span::styled(status, style))]))
                .wrap(Wrap { trim: false }),
            status_area,
        );
    } else {
        frame.render_widget(
            Paragraph::new(Text::from(vec![Line::from(Span::styled(
                text::truncate_display(&status, width, app.theme.ascii),
                style,
            ))])),
            status_area,
        );
    }
}

fn hint(language: Language, key: &str, label: Key) -> Hint {
    Hint::new(key, label.text(language))
}

fn note(language: Language, label: Key) -> Hint {
    Hint::note(label.text(language))
}

fn key_group(priority: u8, hints: Vec<Hint>) -> Group {
    Group::new(priority, hints)
}

/// Logical key groups for the current context. Higher-priority groups survive
/// when the footer has to drop whole groups on a narrow terminal; the
/// destructive delete hint always carries `(!)` text.
fn footer_groups(app: &App) -> Vec<Group> {
    let mut groups = footer_groups_inner(app);
    if app.modal.is_none() && app.has_stashed_sync_report() && !groups.is_empty() {
        groups.push(key_group(
            99,
            vec![hint(app.lang, "F6", Key::KeySyncReport)],
        ));
    }
    groups
}

fn footer_groups_inner(app: &App) -> Vec<Group> {
    let language = app.lang;
    if let Some(modal) = &app.modal {
        return match modal {
            Modal::ConfirmDelete { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "y", Key::KeyConfirmDeleteLabel).destructive(),
                    hint(language, "n/Esc", Key::KeyCancel),
                ],
            )],
            Modal::ConfirmBulkDelete { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "y", Key::KeyConfirmDeleteLabel).destructive(),
                    hint(language, "n/Esc", Key::KeyCancel),
                ],
            )],
            Modal::BulkTag { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "Enter", Key::KeyApply),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            )],
            Modal::ConfirmQuit => vec![key_group(
                100,
                vec![
                    hint(language, "y", Key::KeyDiscardAndQuit),
                    hint(language, "n/Esc", Key::KeyKeepEditing),
                ],
            )],
            Modal::ConfirmQuitBusy { read_only, .. } => vec![key_group(
                100,
                vec![
                    hint(
                        language,
                        "y",
                        if *read_only {
                            Key::ModalBusyQuitDiscard
                        } else {
                            Key::ModalBusyQuitWait
                        },
                    ),
                    hint(language, "n/Esc", Key::ModalBusyQuitKeep),
                ],
            )],
            Modal::ConfirmDiscard => vec![key_group(
                100,
                vec![
                    hint(language, "y", Key::KeyDiscard),
                    hint(language, "n/Esc", Key::KeyKeepEditing),
                ],
            )],
            Modal::Rename { .. } => vec![key_group(
                100,
                vec![
                    note(language, Key::KeyTypeNewName),
                    hint(language, "Enter", Key::KeyRenameAction),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            )],
            Modal::Deleted { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "d/Esc", Key::KeyDiscardDraft),
                    hint(language, "r", Key::KeyRecreate),
                ],
            )],
            Modal::TagFilter { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyMove),
                    hint(language, "Space", Key::KeyToggle),
                    hint(language, "c", Key::KeyClear),
                    hint(language, "Enter", Key::KeyApply),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            )],
            Modal::Conflict { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "r", Key::KeyReloadLatest),
                    hint(language, "d", Key::KeyDiscardDraft),
                    hint(language, "o", Key::KeyOverwriteExplicit),
                    hint(language, "Esc", Key::KeyKeepDraft),
                ],
            )],
            Modal::ShellNotice { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyMove),
                    hint(language, "Enter", Key::KeyReenableSetup),
                    hint(language, "i", Key::KeyIgnoreSession),
                    hint(language, "d", Key::KeyDisableDismiss),
                    hint(language, "Esc", Key::KeyClose),
                ],
            )],
            Modal::ShellPreflight { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "e", Key::KeyEnableSetup),
                    hint(language, "Esc", Key::KeyKeepDraftNotSaved),
                ],
            )],
            Modal::Message { .. } => vec![key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyScroll),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                    hint(language, "Home/End", Key::KeyEnds),
                    hint(language, "Esc/Enter", Key::KeyCloseModal),
                ],
            )],
        };
    }
    match &app.screen {
        Screen::Browse if app.filter.active => vec![key_group(
            100,
            vec![
                hint(
                    language,
                    Key::KeyTypeSearch.text(language),
                    Key::KeyTypeToSearch,
                ),
                hint(language, "Up/Down", Key::KeyMove),
                hint(language, "Enter", Key::KeyApply),
                hint(language, "Esc", Key::KeyClear),
            ],
        )],
        Screen::Browse if app.selection_mode => vec![
            key_group(
                100,
                vec![
                    Hint::note(tr!(language, Key::SelectedCount, app.marked.len())),
                    hint(language, "Space", Key::KeyMark),
                    hint(language, "a", Key::KeySelectAll),
                    hint(language, "Esc", Key::KeyExitSelect),
                ],
            ),
            key_group(
                98,
                vec![
                    hint(language, "e", Key::KeyEnable),
                    hint(language, "u", Key::KeyDisable),
                    hint(language, "d", Key::KeyDeleteDestructive).destructive(),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "t", Key::KeyAddTag),
                    hint(language, "T", Key::KeyRemoveTag),
                ],
            ),
        ],
        Screen::Browse if app.focus == Focus::Detail && (app.wide_layout || app.show_detail) => {
            vec![
                key_group(
                    100,
                    vec![
                        hint(language, "j/k", Key::KeyScroll),
                        hint(language, "PgUp/PgDn", Key::KeyPage),
                        hint(language, "Home/End", Key::KeyEnds),
                    ],
                ),
                key_group(95, vec![hint(language, "Esc/Tab", Key::KeyBack)]),
                key_group(80, vec![hint(language, "!", Key::KeyMessages)]),
                key_group(
                    99,
                    vec![
                        hint(language, "?", Key::KeyHelpMore),
                        hint(language, "q", Key::KeyQuit),
                    ],
                ),
            ]
        }
        Screen::Browse => vec![
            key_group(
                100,
                vec![
                    hint(language, "Up/Down", Key::KeyMove),
                    hint(language, "Enter", Key::KeyDetail),
                    hint(language, "/", Key::KeySearch),
                ],
            ),
            key_group(
                92,
                vec![
                    hint(language, "s", Key::KeySync),
                    hint(language, "p", Key::KeyPreview),
                ],
            ),
            key_group(
                98,
                vec![
                    hint(language, "n", Key::KeyNew),
                    hint(language, "e", Key::KeyEdit),
                    hint(language, "r", Key::KeyRename),
                    hint(language, "Space", Key::KeyOnOff),
                    hint(language, "d", Key::KeyDeleteDestructive).destructive(),
                ],
            ),
            // Doctor is its own group so it survives the 80-column footer
            // while the lower-priority config group is dropped whole.
            key_group(91, vec![hint(language, "D", Key::KeyDoctor)]),
            key_group(
                70,
                vec![
                    hint(language, "I", Key::KeyImport),
                    hint(language, "X", Key::KeyExport),
                    hint(language, "S", Key::KeySettings),
                    hint(language, "U", Key::KeyUninstall),
                    hint(language, "L", Key::KeyLanguage),
                    hint(language, "R", Key::KeyRefresh),
                    hint(language, "v", Key::KeySelectMode),
                ],
            ),
            key_group(80, vec![hint(language, "!", Key::KeyMessages)]),
            key_group(
                99,
                vec![
                    hint(language, "?", Key::KeyHelpMore),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::Editor(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "Tab", Key::KeyField),
                    hint(language, "Ctrl+S", Key::KeySave),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "Up/Down", Key::KeySelect),
                    hint(language, "Enter", Key::KeyEdit),
                    hint(language, "Space", Key::KeyToggle),
                    hint(language, "a", Key::KeyAdd),
                    hint(language, "d", Key::KeyDelete),
                    hint(language, "J/K", Key::KeyReorder),
                ],
            ),
            key_group(
                85,
                vec![
                    hint(language, "F3", Key::KeyAdvanced),
                    hint(language, "PgUp/PgDn", Key::KeyScroll),
                ],
            ),
        ],
        Screen::Preview(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyScroll),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                    hint(language, "Home/End", Key::KeyEnds),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "f", Key::KeyMode),
                    hint(language, "Tab/[ ]", Key::KeyShell),
                ],
            ),
            key_group(
                90,
                vec![
                    hint(language, "Esc", Key::KeyBack),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::Doctor(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyMove),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                    hint(language, "Home/End", Key::KeyEnds),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "s", Key::KeySync),
                    hint(language, "r", Key::KeyRescan),
                ],
            ),
            key_group(
                90,
                vec![
                    hint(language, "Esc", Key::KeyBack),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::Help(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyScroll),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                    hint(language, "Home/End", Key::KeyEnds),
                ],
            ),
            key_group(
                90,
                vec![
                    hint(language, "Esc", Key::KeyBack),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::SyncReport(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyScroll),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "r", Key::KeyRetryFailed),
                    hint(language, "s", Key::KeySyncRetry),
                ],
            ),
            key_group(
                90,
                vec![
                    hint(language, "Esc", Key::KeyBack),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::BulkResult(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "j/k", Key::KeyScroll),
                    hint(language, "PgUp/PgDn", Key::KeyPage),
                    hint(language, "Home/End", Key::KeyEnds),
                ],
            ),
            key_group(95, vec![hint(language, "s", Key::KeySyncRetry)]),
            key_group(
                90,
                vec![
                    hint(language, "Esc", Key::KeyBack),
                    hint(language, "q", Key::KeyQuit),
                ],
            ),
        ],
        Screen::Import(state) if state.busy => {
            let mut hints = vec![note(
                language,
                if state.phase == ImportPhase::Confirming {
                    Key::FooterImportConfirmBusyNote
                } else {
                    Key::FooterImportBusyNote
                },
            )];
            if state.phase == ImportPhase::Preview {
                // Only the read-only preview can be abandoned with Esc; a
                // confirming import writes and must finish.
                hints.push(hint(language, "Esc", Key::KeyAbandonPreview));
            }
            vec![key_group(100, hints)]
        }
        Screen::Import(state) => match state.phase {
            ImportPhase::Input => vec![key_group(
                100,
                vec![
                    hint(
                        language,
                        Key::KeyFilterInput.text(language),
                        Key::KeyAFilePath,
                    ),
                    hint(language, "Enter", Key::KeyEnterPreview),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            )],
            ImportPhase::Preview => vec![
                key_group(
                    100,
                    vec![
                        hint(language, "y", Key::KeyImport),
                        hint(language, "c", Key::KeyConflictStrategy),
                    ],
                ),
                key_group(95, vec![hint(language, "j/k", Key::KeyScroll)]),
                key_group(90, vec![hint(language, "Esc", Key::KeyCancel)]),
            ],
            ImportPhase::Confirming => vec![key_group(
                100,
                vec![note(language, Key::FooterImportConfirmBusyNote)],
            )],
            ImportPhase::Result => vec![
                key_group(100, vec![hint(language, "j/k", Key::KeyScroll)]),
                key_group(95, vec![hint(language, "Esc", Key::KeyBack)]),
            ],
        },
        Screen::Export(state) if state.busy => vec![key_group(
            100,
            vec![note(language, Key::FooterExportBusyNote)],
        )],
        Screen::Export(state) => match state.phase {
            ExportPhase::Input => vec![key_group(
                100,
                vec![
                    hint(
                        language,
                        Key::KeyFilterInput.text(language),
                        Key::KeyAFilePath,
                    ),
                    hint(language, "Enter", Key::KeyEnterExport),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            )],
            ExportPhase::ConfirmOverwrite => vec![key_group(
                100,
                vec![
                    hint(language, "y", Key::KeyOverwrite),
                    hint(language, "n/Esc", Key::KeyBack),
                ],
            )],
            ExportPhase::Result => vec![
                key_group(100, vec![hint(language, "j/k", Key::KeyScroll)]),
                key_group(95, vec![hint(language, "Esc", Key::KeyBack)]),
            ],
        },
        Screen::Uninstall(state) => crate::uninstall_ui::key_groups(state, language),
        Screen::Settings(_) => vec![
            key_group(
                100,
                vec![
                    hint(language, "Tab", Key::KeyField),
                    hint(language, "Left/Right", Key::KeyToggle),
                    hint(language, "Space", Key::KeySpaceToggle),
                    hint(language, "Enter", Key::KeyOpenShellPanel),
                ],
            ),
            key_group(
                95,
                vec![
                    hint(language, "Ctrl+S", Key::KeySave),
                    hint(language, "Esc", Key::KeyCancel),
                ],
            ),
            key_group(90, vec![hint(language, "PgUp/PgDn", Key::KeyScroll)]),
        ],
        Screen::ShellSetup(state) => state.key_groups_for_mode(),
    }
}

/// Height for the scrollable status-message modal: wrapped content plus the
/// block border, capped so the global footer (key bar + status, including a
/// two-line error) stays visible below the centred popup.
fn message_modal_height(app: &App, area: Rect, content_rows: usize) -> u16 {
    let footer_height = footer_line_count(app, area.width as usize) as u16;
    let max_height = area
        .height
        .saturating_sub(footer_height.saturating_mul(2))
        .max(4);
    (content_rows as u16 + 2).min(max_height).min(area.height)
}

/// The Conflict modal pins its decision block (choose heading, r/d/o
/// options, blank line, Esc keep-editing) below the scrollable diff. Count
/// the source lines built by `modal_lines` for that block.
const MODAL_PINNED_CONFLICT_LINES: usize = 7;

/// Wrapped-row geometry for a modal. `pinned_rows` are always drawn at the
/// bottom of the popup; the remaining rows form a scrollable body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ModalLayout {
    body_rows: usize,
    body_viewport: usize,
    pinned_rows: usize,
    pinned_start: usize,
    scroll_max: u16,
    inner_height: usize,
}

fn modal_layout(
    modal: &Modal,
    lines: &[Line<'static>],
    width: u16,
    max_inner: usize,
) -> ModalLayout {
    let inner_width = width.saturating_sub(2).max(1) as usize;
    let max_inner = max_inner.max(1);
    let (pinned_start, pinned_rows) = if matches!(modal, Modal::Conflict { .. }) {
        let split = lines.len().saturating_sub(MODAL_PINNED_CONFLICT_LINES);
        let pinned = wrapped_rows(&lines[split..], inner_width);
        if pinned > 0 && pinned < max_inner {
            (split, pinned)
        } else {
            (lines.len(), 0)
        }
    } else {
        (lines.len(), 0)
    };
    let body_rows = wrapped_rows(&lines[..pinned_start], inner_width);
    let body_viewport = max_inner.saturating_sub(pinned_rows).max(1);
    let inner_height = if pinned_rows > 0 {
        body_rows.min(body_viewport) + pinned_rows
    } else {
        body_rows.min(body_viewport)
    }
    .max(1);
    ModalLayout {
        body_rows,
        body_viewport,
        pinned_rows,
        pinned_start,
        scroll_max: body_rows
            .saturating_sub(body_viewport)
            .min(u16::MAX as usize) as u16,
        inner_height,
    }
}

fn render_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(modal) = &app.modal else {
        return;
    };
    let (title, lines) = modal_lines(modal, app, area);
    let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
    if matches!(modal, Modal::Message { .. }) {
        // The status message view shows the full wrapped error text; its
        // height follows wrapped rows and leaves the footer uncovered.
        let content_rows = wrapped_rows(&lines, width.saturating_sub(2).max(1) as usize);
        let height = message_modal_height(app, area, content_rows);
        let scroll = match modal {
            Modal::Message { scroll, .. } => {
                let inner = height.saturating_sub(2) as usize;
                (*scroll).min(content_rows.saturating_sub(inner).min(u16::MAX as usize) as u16)
            }
            _ => 0,
        };
        let x = area.x + area.width.saturating_sub(width) / 2;
        let y = area.y + area.height.saturating_sub(height) / 2;
        let popup = Rect::new(x, y, width, height);
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(Text::from(lines))
                .block(block(&format!("[modal] {title}"), app.theme))
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0)),
            popup,
        );
        return;
    }
    // Every other modal is bounded by the wrapped rows and never covers the
    // global footer, so key hints stay visible below the popup.
    let footer_height = footer_line_count(app, area.width as usize) as u16;
    // Center within the rows above the footer so the popup can never cover it.
    let above_footer = area.height.saturating_sub(footer_height);
    let max_height = above_footer.max(4).min(area.height);
    let max_inner = max_height.saturating_sub(2).max(1) as usize;
    let layout = modal_layout(modal, &lines, width, max_inner);
    let height = (layout.inner_height as u16 + 2).min(area.height);
    let scroll = app.modal_scroll.min(layout.scroll_max);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + above_footer.saturating_sub(height) / 2;
    let popup = Rect::new(x, y, width, height);
    let title = if layout.scroll_max > 0 {
        let first = scroll as usize + 1;
        let last = (scroll as usize + layout.body_viewport).min(layout.body_rows);
        let range = tr!(app.lang, Key::RowsRange, first, last, layout.body_rows);
        format!("{title}  {range}")
    } else {
        title
    };
    frame.render_widget(Clear, popup);
    frame.render_widget(block(&format!("[modal] {title}"), app.theme), popup);
    let inner = Rect::new(
        popup.x.saturating_add(1),
        popup.y.saturating_add(1),
        popup.width.saturating_sub(2),
        popup.height.saturating_sub(2),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let pinned_height = (layout.pinned_rows as u16).min(inner.height);
    let body_height = inner.height.saturating_sub(pinned_height);
    if body_height > 0 && layout.pinned_start > 0 {
        let body_area = Rect::new(inner.x, inner.y, inner.width, body_height);
        frame.render_widget(
            Paragraph::new(Text::from(lines[..layout.pinned_start].to_vec()))
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0)),
            body_area,
        );
    }
    if pinned_height > 0 && layout.pinned_start < lines.len() {
        let pinned_area = Rect::new(
            inner.x,
            inner.y + inner.height - pinned_height,
            inner.width,
            pinned_height,
        );
        frame.render_widget(
            Paragraph::new(Text::from(lines[layout.pinned_start..].to_vec()))
                .wrap(Wrap { trim: false }),
            pinned_area,
        );
    }
}

fn diff_value(language: Language, value: &str, ascii: bool) -> String {
    if value.is_empty() {
        Key::EmptyEntry.text(language).to_string()
    } else {
        text::truncate_display(value, 48, ascii)
    }
}

/// Field-level diff for the conflict modal. Environment values are deliberately
/// never shown; only key additions/removals and a masked "changed" marker.
fn conflict_diff_lines(
    base: &AliasRecord,
    current: &AliasRecord,
    language: Language,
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
        Key::ModalDiffName.text(language),
        base.name.clone(),
        current.name.clone(),
    );
    push(
        &mut changes,
        Key::ModalDiffDescription.text(language),
        base.description.clone(),
        current.description.clone(),
    );
    push(
        &mut changes,
        Key::ModalDiffTargetType.text(language),
        target_type_label_in(language, &base.target_type).to_string(),
        target_type_label_in(language, &current.target_type).to_string(),
    );
    push(
        &mut changes,
        Key::ModalDiffExecutable.text(language),
        base.executable.clone(),
        current.executable.clone(),
    );
    push(
        &mut changes,
        Key::ModalDiffFixedArgs.text(language),
        base.fixed_args.join(" | "),
        current.fixed_args.join(" | "),
    );
    push(
        &mut changes,
        Key::ModalDiffPassArgs.text(language),
        base.pass_args.to_string(),
        current.pass_args.to_string(),
    );
    push(
        &mut changes,
        Key::ModalDiffWorkingDir.text(language),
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
        fn short_keys(language: Language, keys: &[String]) -> String {
            let shown = keys.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
            if keys.len() > 2 {
                format!("{shown}{}", tr!(language, Key::NamesMore, keys.len() - 2))
            } else {
                shown
            }
        }
        changes.push((
            Key::ModalDiffEnv.text(language).to_string(),
            Key::ModalDiffMasked.text(language).to_string(),
            tr!(
                language,
                Key::ModalDiffEnvChanged,
                short_keys(language, &added),
                short_keys(language, &removed)
            ),
        ));
    }
    push(
        &mut changes,
        Key::ModalDiffShells.text(language),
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
        Key::ModalDiffTags.text(language),
        base.tags.join(", "),
        current.tags.join(", "),
    );
    push(
        &mut changes,
        Key::ModalDiffPathMode.text(language),
        path_mode_label_in(language, &base.path_mode).to_string(),
        path_mode_label_in(language, &current.path_mode).to_string(),
    );
    push(
        &mut changes,
        Key::ModalDiffRestriction.text(language),
        restriction_text_in(language, &base.restriction),
        restriction_text_in(language, &current.restriction),
    );
    push(
        &mut changes,
        Key::ModalDiffEnabled.text(language),
        base.enabled.to_string(),
        current.enabled.to_string(),
    );
    if changes.is_empty() {
        return vec![line(vec![span(
            Key::ModalDiffIdentical.text(language),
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
                    format!(
                        "{} -> {}",
                        diff_value(language, &old, ascii),
                        diff_value(language, &new, ascii)
                    ),
                    Style::default(),
                ),
            ])
        })
        .collect()
}

fn modal_lines(modal: &Modal, app: &App, area: Rect) -> (String, Vec<Line<'static>>) {
    let theme = app.theme;
    let language = app.lang;
    match modal {
        Modal::ConfirmDelete { alias } => {
            let shells = alias
                .shells
                .iter()
                .map(shell_label)
                .collect::<Vec<_>>()
                .join(", ");
            (
                tr!(language, Key::ModalConfirmDeleteTitle).to_string(),
                vec![
                    line(vec![span(
                        tr!(
                            language,
                            Key::ModalConfirmDeleteQuestion,
                            text::one_line(&alias.name)
                        ),
                        theme.title(),
                    )]),
                    Line::default(),
                    line(vec![span(
                        tr!(
                            language,
                            Key::ModalAffectedShells,
                            alias.shells.len(),
                            shells
                        ),
                        theme.label(),
                    )]),
                    line(vec![span(
                        tr!(
                            language,
                            Key::ModalTombstones,
                            text::one_line(&alias.name),
                            alias.revision.saturating_add(1)
                        ),
                        theme.muted(),
                    )]),
                    line(vec![span(
                        tr!(language, Key::ModalDeleteWarning),
                        theme.warning(),
                    )]),
                ],
            )
        }
        Modal::ConfirmBulkDelete { aliases } => {
            let mut shells: std::collections::BTreeSet<ShellKind> =
                std::collections::BTreeSet::new();
            let mut tombstone_entries = 0usize;
            let mut min_rev = i64::MAX;
            let mut max_rev = i64::MIN;
            for alias in aliases {
                for shell in &alias.shells {
                    shells.insert(shell.clone());
                }
                tombstone_entries += alias.shells.len();
                let revision = alias.revision.saturating_add(1);
                min_rev = min_rev.min(revision);
                max_rev = max_rev.max(revision);
            }
            if aliases.is_empty() {
                min_rev = 0;
                max_rev = 0;
            }
            let shell_list = shells
                .iter()
                .map(shell_label)
                .collect::<Vec<_>>()
                .join(", ");
            let mut lines = vec![
                line(vec![span(
                    tr!(language, Key::ModalConfirmBulkDeleteQuestion, aliases.len()),
                    theme.title(),
                )]),
                Line::default(),
            ];
            let max_names = 4usize;
            for alias in aliases.iter().take(max_names) {
                let alias_shells = alias
                    .shells
                    .iter()
                    .map(shell_label)
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(line(vec![span(
                    tr!(
                        language,
                        Key::ModalBulkNameLine,
                        text::one_line(&alias.name),
                        alias_shells,
                        alias.revision,
                        alias.revision.saturating_add(1)
                    ),
                    theme.muted(),
                )]));
            }
            if aliases.len() > max_names {
                lines.push(line(vec![span(
                    tr!(language, Key::ModalBulkMoreNames, aliases.len() - max_names),
                    theme.muted(),
                )]));
            }
            lines.extend([
                Line::default(),
                line(vec![span(
                    tr!(language, Key::ModalAffectedShells, shells.len(), shell_list),
                    theme.label(),
                )]),
                line(vec![span(
                    tr!(
                        language,
                        Key::ModalBulkTombstones,
                        tombstone_entries,
                        min_rev,
                        max_rev
                    ),
                    theme.muted(),
                )]),
                line(vec![span(
                    tr!(language, Key::ModalDeleteWarning),
                    theme.warning(),
                )]),
            ]);
            (
                tr!(language, Key::ModalConfirmBulkDeleteTitle, aliases.len()).to_string(),
                lines,
            )
        }
        Modal::BulkTag {
            operation,
            targets,
            input,
        } => {
            let normalized = parse_tag_input(input.value());
            let mut spans = vec![span(tr!(language, Key::ModalBulkTagLabel), theme.label())];
            spans.extend(input_spans(input, theme));
            let mut lines = vec![
                line(spans),
                line(vec![span(
                    tr!(language, Key::ModalBulkTagTargets, targets.len()),
                    theme.muted(),
                )]),
            ];
            if normalized.is_empty() {
                lines.push(line(vec![span(
                    tr!(language, Key::ModalBulkTagEmptyHint),
                    theme.error(),
                )]));
            } else {
                lines.push(line(vec![span(
                    tr!(
                        language,
                        Key::ModalBulkTagPreview,
                        normalized
                            .iter()
                            .map(|tag| text::one_line(tag))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    theme.success(),
                )]));
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                tr!(language, Key::ModalBulkTagHint),
                theme.muted(),
            )]));
            (operation.label_in(language).to_string(), lines)
        }
        Modal::ConfirmQuit => (
            tr!(language, Key::ModalUnsavedTitle).to_string(),
            vec![line(vec![span(
                tr!(language, Key::ModalUnsavedBody),
                theme.title(),
            )])],
        ),
        Modal::ConfirmQuitBusy { job, read_only } => {
            let job = text::one_line(job);
            (
                tr!(language, Key::ModalBusyQuitTitle).to_string(),
                vec![line(vec![span(
                    if *read_only {
                        tr!(language, Key::ModalBusyQuitBodyReadOnly, job)
                    } else {
                        tr!(language, Key::ModalBusyQuitBodyWrite, job)
                    },
                    theme.title(),
                )])],
            )
        }
        Modal::ConfirmDiscard => (
            tr!(language, Key::ModalDiscardTitle).to_string(),
            vec![line(vec![span(
                tr!(language, Key::ModalDiscardBody),
                theme.title(),
            )])],
        ),
        Modal::Rename {
            alias,
            input,
            error,
        } => {
            let mut spans = vec![span(tr!(language, Key::ModalNewNameLabel), theme.label())];
            spans.extend(input_spans(input, theme));
            let mut lines = vec![line(spans)];
            match error {
                Some(message) => lines.push(line(vec![span(
                    format!("! {}", text::one_line(message)),
                    theme.error(),
                )])),
                None => lines.push(line(vec![span(
                    tr!(language, Key::ModalNameAccepted),
                    theme.success(),
                )])),
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                tr!(language, Key::ModalRenameKeys),
                theme.muted(),
            )]));
            (
                tr!(language, Key::ModalRenameTitle, text::one_line(&alias.name)),
                lines,
            )
        }
        Modal::Deleted { name } => (
            tr!(language, Key::ModalDeletedTitle).to_string(),
            vec![
                line(vec![span(
                    tr!(language, Key::ModalDeletedBody, text::one_line(name)),
                    theme.warning(),
                )]),
                Line::default(),
                line(vec![span(
                    tr!(language, Key::ModalDraftNotSaved),
                    theme.title(),
                )]),
                line(vec![span(
                    tr!(language, Key::ModalDiscardDraftOption),
                    theme.muted(),
                )]),
                line(vec![span(
                    tr!(language, Key::ModalRecreateOption),
                    theme.warning(),
                )]),
            ],
        ),
        Modal::TagFilter { entries, cursor } => {
            let mut lines = Vec::new();
            let visible = area.height.saturating_sub(6).max(1) as usize;
            let start = cursor.saturating_sub(visible.saturating_sub(1));
            for (index, entry) in entries.iter().enumerate().skip(start).take(visible) {
                let selected = index == *cursor;
                lines.push(line(vec![
                    span(if selected { "> " } else { "  " }, theme.accent()),
                    span(
                        format!(
                            "{} {} ({})",
                            theme.checkbox(entry.selected),
                            text::one_line(&entry.tag),
                            entry.count
                        ),
                        if selected {
                            theme.selected()
                        } else {
                            Style::default()
                        },
                    ),
                ]));
            }
            (tr!(language, Key::ModalTagFilterTitle).to_string(), lines)
        }
        Modal::Conflict { base, current } => {
            let mut lines = vec![
                line(vec![span(
                    tr!(
                        language,
                        Key::ModalConflictBody,
                        text::one_line(&current.name),
                        current.revision
                    ),
                    theme.warning(),
                )]),
                Line::default(),
                line(vec![span(
                    tr!(language, Key::ModalChangedFields),
                    theme.title(),
                )]),
            ];
            lines.extend(conflict_diff_lines(base, current, language, theme));
            lines.push(Line::default());
            lines.push(line(vec![span(
                tr!(language, Key::ModalConflictChoose),
                theme.title(),
            )]));
            lines.push(line(vec![span(
                tr!(language, Key::ModalReloadLatestOption),
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                tr!(language, Key::ModalDiscardDraftGoBack),
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                tr!(language, Key::ModalOverwriteOption),
                theme.warning(),
            )]));
            lines.push(Line::default());
            lines.push(line(vec![span(
                tr!(language, Key::ModalKeepEditingOption),
                theme.muted(),
            )]));
            (tr!(language, Key::ModalConflictTitle).to_string(), lines)
        }
        Modal::ShellNotice { notices, cursor } => {
            let mut lines = vec![
                line(vec![span(
                    tr!(language, Key::ModalShellNoticeHeading),
                    theme.title(),
                )]),
                Line::default(),
            ];
            for (index, notice) in notices.iter().enumerate() {
                let selected = index == *cursor;
                let label = match notice.kind {
                    crate::app::ShellNoticeKind::InvalidEnabled => {
                        tr!(language, Key::ModalShellNoticeInvalid, notice.shell.label())
                    }
                    crate::app::ShellNoticeKind::NewlyDetected => tr!(
                        language,
                        Key::ModalShellNoticeDetected,
                        notice.shell.label()
                    ),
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
                tr!(language, Key::ModalShellNoticeConsequence),
                theme.muted(),
            )]));
            (tr!(language, Key::ModalShellNoticeTitle).to_string(), lines)
        }
        Modal::ShellPreflight { problems, .. } => {
            let mut lines = vec![line(vec![span(
                tr!(language, Key::ModalShellPreflightHeading),
                theme.warning(),
            )])];
            lines.push(Line::default());
            for problem in problems {
                lines.push(line(vec![span(
                    format!(
                        "{}: {}",
                        problem.kind.label(),
                        text::one_line(&i18n::readiness_problem_message(language, problem))
                    ),
                    theme.error(),
                )]));
            }
            lines.push(Line::default());
            lines.push(line(vec![span(
                tr!(language, Key::ModalShellPreflightHint1),
                theme.muted(),
            )]));
            lines.push(line(vec![span(
                tr!(language, Key::ModalShellPreflightHint2),
                theme.muted(),
            )]));
            (
                tr!(language, Key::ModalShellPreflightTitle).to_string(),
                lines,
            )
        }
        Modal::Message { title, lines, .. } => (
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

    fn wait_for_jobs(app: &mut App) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            app.poll_jobs();
            if !app.jobs.is_busy() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "background job did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn render_string(app: &mut App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut output = String::new();
        for y in 0..height {
            // Ratatui's TestBackend stores a blank symbol in the second cell of
            // a wide glyph; skip that continuation cell so logical text (for
            // example Chinese) stays contiguous for substring assertions.
            let mut continuation = 0usize;
            for x in 0..width {
                if continuation > 0 {
                    continuation -= 1;
                    continue;
                }
                let symbol = buffer[(x, y)].symbol();
                output.push_str(symbol);
                if symbol.chars().count() == 1 && text::display_width(symbol) == 2 {
                    continuation = 1;
                }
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("preview in progress"), "{rendered}");
        assert!(rendered.contains("Esc abandon preview"), "{rendered}");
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
        });
        let rendered = render_string(&mut app, 100, 30);
        assert!(
            rendered.contains("Importing accepted records"),
            "{rendered}"
        );
        assert!(rendered.contains("import in progress"), "{rendered}");
        assert!(
            !rendered.contains("abandon preview"),
            "confirming import must not advertise Esc abandon: {rendered}"
        );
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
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
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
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
        wait_for_jobs(&mut app);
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
        wait_for_jobs(&mut app);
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
        wait_for_jobs(&mut app);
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
        assert!(rendered.contains("r retry failed"), "{rendered}");
        assert!(rendered.contains("s sync/retry"), "{rendered}");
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
        // 20 findings x (marker + blank) = 40 rows; with the 2-line footer at
        // 80x24 the pane inner height is 17: max 23.
        assert_eq!(app.doctor_max_scroll, 23);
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
        assert_eq!(scroll, 23);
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
        crate::test_support::mark_executable(&bash);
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
        for label in ["Zsh", "PowerShell 5.1", "PowerShell 7"] {
            assert!(
                rendered_80.contains(label),
                "missing {label} at 80x24: {rendered_80}"
            );
        }
        assert!(rendered_80.contains("[1/4]"), "{rendered_80}");
        // The embedded screen uses the global footer/status only: no duplicate
        // Keys/Status panes and every key group appears once.
        assert_eq!(
            rendered_80.matches("Enter preview/apply").count(),
            1,
            "{rendered_80}"
        );
        assert!(!rendered_80.contains("╭Keys"), "{rendered_80}");
        assert!(!rendered_80.contains("╭Status"), "{rendered_80}");
        assert!(
            rendered_80.contains("Detecting shells"),
            "setup status must be surfaced in the footer: {rendered_80}"
        );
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
        assert!(rendered.contains("i ignore session"), "{rendered}");
        assert!(rendered.contains("d disable/dismiss"), "{rendered}");
        assert!(rendered.contains("persist in config.toml"), "{rendered}");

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

    fn test_app_zh(label: &str) -> (PathBuf, App) {
        let root = temp_root(label);
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.runtime.language = "zh".into();
        config.save(&paths).unwrap();
        let mut app = App::new(root.clone()).unwrap();
        app.theme = Theme::color();
        (root, app)
    }

    fn press(app: &mut App, code: crossterm::event::KeyCode) {
        app.handle_key(crossterm::event::KeyEvent::new(
            code,
            crossterm::event::KeyModifiers::NONE,
        ));
    }

    #[test]
    fn footer_groups_are_logical_ordered_styled_and_drop_whole_groups_when_narrow() {
        let (root, mut app) = test_app("footer-groups");
        seed(&app, "gs", "tool");
        app.reload();
        let groups = footer_groups(&app);
        assert_eq!(groups.len(), 7);
        let keys = |group: &Group| -> Vec<String> {
            group
                .hints
                .iter()
                .map(|hint| hint.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&groups[0]), vec!["Up/Down", "Enter", "/"]);
        assert_eq!(keys(&groups[1]), vec!["s", "p"]);
        assert_eq!(keys(&groups[2]), vec!["n", "e", "r", "Space", "d"]);
        assert!(groups[2].hints.last().unwrap().destructive);
        assert_eq!(keys(&groups[3]), vec!["D"]);
        assert_eq!(keys(&groups[4]), vec!["I", "X", "S", "U", "L", "R", "v"]);
        assert_eq!(keys(&groups[5]), vec!["!"]);
        assert_eq!(keys(&groups[6]), vec!["?", "q"]);

        // 120 columns keeps every group; labels use `·` inside a group and
        // `│` only between groups (never between every command).
        let wide = keybar::render_groups(Theme::color(), &groups, 120, 2);
        assert!(wide.len() <= 2, "{:?}", keybar::plain_text(&wide));
        let wide_text = keybar::plain_text(&wide).join("\n");
        for token in [
            "Up/Down move",
            "Enter detail",
            "/ search",
            "n new",
            "e edit",
            "r rename",
            "Space on/off",
            "d delete (!)",
            "s sync",
            "p preview",
            "D doctor",
            "I import",
            "X export",
            "S settings",
            "U uninstall",
            "R refresh",
            "? help/more",
            "! msg",
            "L lang",
            "q quit",
        ] {
            assert!(wide_text.contains(token), "missing {token}: {wide_text}");
        }
        assert!(wide_text.contains(" │ "), "{wide_text}");
        assert!(wide_text.contains(" · "), "{wide_text}");
        assert!(!wide_text.contains("Enter detail │"), "{wide_text}");
        assert!(!wide_text.contains(" · │"), "{wide_text}");
        for line in keybar::plain_text(&wide) {
            assert!(text::display_width(&line) <= 120, "{line}");
            assert!(!line.contains('…') && !line.contains("..."));
        }

        // 80 columns drops the low-priority config group whole (including the
        // language hint), keeps the essential sync/view group and the
        // `? help / more` cue so every hidden action stays discoverable, and
        // never truncates a token.
        let narrow = keybar::render_groups(Theme::mono(), &groups, 80, 2);
        assert!(narrow.len() <= 2, "{:?}", keybar::plain_text(&narrow));
        let narrow_text = keybar::plain_text(&narrow).join("\n");
        for token in [
            "Up/Down move",
            "Enter detail",
            "/ search",
            "n new",
            "e edit",
            "r rename",
            "Space on/off",
            "d delete (!)",
            "s sync",
            "p preview",
            "D doctor",
            "? help/more",
            "! msg",
            "q quit",
        ] {
            assert!(
                narrow_text.contains(token),
                "essential token {token} must stay visible at 80x24: {narrow_text}"
            );
        }
        for token in [
            "I import",
            "X export",
            "S settings",
            "U uninstall",
            "L lang",
            "R refresh",
            "v select",
        ] {
            assert!(
                !narrow_text.contains(token),
                "config group must be dropped whole, found {token}: {narrow_text}"
            );
        }
        // Every action dropped from the 80-column bar is still listed in Help.
        let help = crate::app::help_lines().join("\n");
        for token in [
            "I: type a path",
            "X: type a path",
            "S: Tab/Up/Down field",
            "Doctor:",
            "! or m opens full recent warning/error messages",
        ] {
            assert!(help.contains(token), "help lost {token}: {help}");
        }
        assert!(!narrow_text.contains('…') && !narrow_text.contains("..."));
        for line in keybar::plain_text(&narrow) {
            assert!(text::display_width(&line) <= 80, "{line}");
        }

        // Rendered footer preserves status at both standard sizes.
        app.set_status(StatusKind::Info, "status stays visible");
        for (width, height) in [(80, 24), (120, 40)] {
            let rendered = render_string(&mut app, width, height);
            assert!(rendered.contains("status stays visible"));
            assert!(rendered.contains("d delete (!)"), "{rendered}");
            assert!(rendered.contains("q quit"), "{rendered}");
            assert!(
                rendered.contains("D doctor"),
                "D doctor must stay visible at {width}x{height}: {rendered}"
            );
            assert_eq!(rendered.lines().count(), height as usize);
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Chinese keeps the same group retention/removal rules at 80x24.
        let (zh_root, mut zh_app) = test_app_zh("footer-groups-zh");
        seed(&zh_app, "gs", "tool");
        zh_app.reload();
        let zh_groups = footer_groups(&zh_app);
        assert_eq!(keys(&zh_groups[1]), vec!["s", "p"]);
        assert_eq!(keys(&zh_groups[2]), vec!["n", "e", "r", "Space", "d"]);
        assert_eq!(keys(&zh_groups[3]), vec!["D"]);
        assert_eq!(keys(&zh_groups[4]), vec!["I", "X", "S", "U", "L", "R", "v"]);
        assert_eq!(keys(&zh_groups[5]), vec!["!"]);
        assert_eq!(keys(&zh_groups[6]), vec!["?", "q"]);
        let zh_narrow = keybar::render_groups(Theme::mono(), &zh_groups, 80, 2);
        assert!(zh_narrow.len() <= 2, "{:?}", keybar::plain_text(&zh_narrow));
        let zh_text = keybar::plain_text(&zh_narrow).join("\n");
        for token in [
            "Up/Down 移动",
            "Enter 详情",
            "/ 搜索",
            "n 新建",
            "e 编辑",
            "r 重命名",
            "Space 启停",
            "d 删除 (!)",
            "s 同步",
            "p 预览",
            "? 帮助/更多",
            "! 消息",
            "q 退出",
            "D 诊断",
        ] {
            assert!(
                zh_text.contains(token),
                "essential zh token {token} must stay visible at 80x24: {zh_text}"
            );
        }
        for token in ["I 导入", "X 导出", "S 设置", "L 语言", "R 刷新"] {
            assert!(
                !zh_text.contains(token),
                "zh config group must be dropped whole, found {token}: {zh_text}"
            );
        }
        for line in keybar::plain_text(&zh_narrow) {
            assert!(text::display_width(&line) <= 80, "{line}");
            assert!(!line.contains('…') && !line.contains("..."));
        }
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn footer_ascii_and_no_color_modes_keep_text_meaning_and_separators() {
        let (root, mut app) = test_app("footer-ascii");
        seed(&app, "gs", "tool");
        app.reload();
        app.theme = Theme::ascii_only();
        app.set_status(StatusKind::Warning, "mono status visible");
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("d delete (!)"), "{rendered}");
        assert!(rendered.contains("q quit"), "{rendered}");
        assert!(rendered.contains("mono status visible"), "{rendered}");
        assert!(rendered.contains("[warn]"), "{rendered}");
        assert!(rendered.contains(" | "), "{rendered}");
        assert!(rendered.contains(" - "), "{rendered}");
        for unicode in ['│', '·', '╭', '╮', '╰', '╯'] {
            assert!(
                !rendered.contains(unicode),
                "ascii leaked {unicode}: {rendered}"
            );
        }

        // NO_COLOR/monochrome rendering has no colour cells and still carries
        // bold keys, text markers and the destructive `(!)` marker.
        app.theme = Theme::mono();
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut bold_cells = 0usize;
        for y in 0..24 {
            for x in 0..80 {
                let cell = &buffer[(x, y)];
                assert_eq!(cell.fg, ratatui::style::Color::Reset);
                assert_eq!(cell.bg, ratatui::style::Color::Reset);
                if cell.modifier.contains(ratatui::style::Modifier::BOLD) {
                    bold_cells += 1;
                }
            }
        }
        assert!(
            bold_cells > 0,
            "footer keys should stay bold without colour"
        );
        assert!(render_string(&mut app, 80, 24).contains("d delete (!)"));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn modal_and_shell_setup_key_bars_use_grouped_hints_and_destructive_marker() {
        let (root, mut app) = test_app("footer-modal");
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('d'));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("y confirm delete (!)"), "{rendered}");
        assert!(rendered.contains("n/Esc cancel"), "{rendered}");
        assert!(!rendered.contains("I import"), "{rendered}");
        assert!(!rendered.contains("Up/Down move"), "{rendered}");
        press(&mut app, crossterm::event::KeyCode::Esc);

        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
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
        app.theme = Theme::ascii_only();
        app.screen = Screen::ShellSetup(Box::new(setup));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("Space select"), "{rendered}");
        assert!(rendered.contains("Enter preview/apply"), "{rendered}");
        assert!(rendered.contains("q skip/back"), "{rendered}");
        assert!(rendered.contains(" | "), "{rendered}");
        assert!(rendered.contains(" - "), "{rendered}");
        for unicode in ['│', '·'] {
            assert!(
                !rendered.contains(unicode),
                "ascii leaked {unicode}: {rendered}"
            );
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn zh_browse_detail_help_and_editor_screens_are_localized() {
        let (root, mut app) = test_app_zh("zh-primary");
        seed(&app, "gs", "git");
        app.reload();
        let browse = render_string(&mut app, 120, 40);
        for expected in [
            "别名（1） 1/1 [焦点]",
            "焦点：列表",
            "根目录：",
            "Up/Down 移动",
            "新建",
            "重命名",
            "启停",
            "删除 (!)",
            "同步",
            "预览",
            "诊断",
            "导入",
            "导出",
            "设置",
            "刷新",
            "帮助",
            "语言",
            "退出",
        ] {
            assert!(browse.contains(expected), "missing {expected}: {browse}");
        }
        for old in [
            "Aliases (",
            "focus: list",
            "Up/Down move",
            "delete (!)",
            "q quit",
        ] {
            assert!(!browse.contains(old), "english leak {old}: {browse}");
        }

        press(&mut app, crossterm::event::KeyCode::Enter);
        let detail = render_string(&mut app, 120, 40);
        for expected in [
            "目标类型：",
            "固定参数：",
            "传递用户参数：",
            "argv 预览",
            "Shell：",
            "标签：",
            "工作目录：",
            "路径模式：",
            "限制：",
            "状态层",
            "1 DB：已保存",
            "2 生成文件",
            "3 加载器",
            "4 当前 Shell：未知",
            "重载 [bash]：",
            "保存只会写入数据库",
        ] {
            assert!(detail.contains(expected), "missing {expected}: {detail}");
        }
        for old in [
            "Target type:",
            "Pass user args:",
            "Status layers",
            "Saving writes the database",
            "current shell: unknown",
        ] {
            assert!(!detail.contains(old), "english leak {old}: {detail}");
        }

        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('?'));
        let help = render_string(&mut app, 120, 90);
        for expected in [
            "浏览",
            "编辑",
            "预览 / 诊断",
            "导入 / 导出 / 设置",
            "Shell 集成",
            "目标类型",
            "状态层",
            "Python 脚本",
            "当前 Shell 未知",
            "从不运行 source/Invoke-Expression",
        ] {
            assert!(help.contains(expected), "missing {expected}: {help}");
        }
        for old in ["BROWSE", "STATUS LAYERS", "python_script", "Current shell"] {
            assert!(!help.contains(old), "english leak {old}: {help}");
        }

        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let editor = render_string(&mut app, 120, 40);
        for expected in [
            "编辑 gs",
            "名称:",
            "目标类型：",
            "可执行文件:",
            "固定参数（1）：",
            "传递用户参数",
            "Shell：",
            "描述:",
            "标签（0）：",
            "草稿检查",
            "argv 预览",
            "每行一个元素",
            "目标类型语义",
            "[ok] 核心 validate_alias 已接受此草稿",
            "Ctrl+S 只写入数据库。",
            "F3 显示高级字段",
        ] {
            assert!(editor.contains(expected), "missing {expected}: {editor}");
        }
        for old in [
            "Edit gs",
            "Draft checks",
            "Pass user args",
            "target semantics",
            "Ctrl+S writes the database only",
            "F3 show advanced fields",
        ] {
            assert!(!editor.contains(old), "english leak {old}: {editor}");
        }
        press(&mut app, crossterm::event::KeyCode::F(3));
        let advanced = render_string(&mut app, 120, 40);
        for expected in [
            "工作目录",
            "环境变量",
            "路径模式",
            "限制路径",
            "F3 隐藏高级字段",
        ] {
            assert!(
                advanced.contains(expected),
                "missing {expected}: {advanced}"
            );
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn zh_import_export_settings_modals_and_shell_setup_are_localized() {
        let (root, mut app) = test_app_zh("zh-secondary");
        seed(&app, "gs", "git");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('I'));
        let import = render_string(&mut app, 120, 40);
        for expected in [
            "导入别名",
            "文件：",
            "格式：",
            ".toml => TOML，其他 => JSON",
            "冲突策略：",
            "询问（预览后跳过冲突）",
            "Enter 预览",
            "Esc 取消",
            "按 Enter 预览导入/跳过/警告",
        ] {
            assert!(import.contains(expected), "missing {expected}: {import}");
        }
        for old in [
            "Import aliases",
            "Conflict strategy:",
            "Enter preview",
            "Esc cancel",
        ] {
            assert!(!import.contains(old), "english leak {old}: {import}");
        }

        app.screen = Screen::Import(crate::import_export::ImportState {
            path_input: crate::input::TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: crate::import_export::ImportPhase::Preview,
            report: Some(data::ImportReportSummary {
                imported: vec!["gs".into()],
                skipped: vec!["taken".into()],
                unsupported: vec![],
                warnings: vec!["warning text".into()],
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
                path: PathBuf::from("in.json"),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            }),
            error: None,
            busy: false,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::Zh,
        });
        let report = render_string(&mut app, 120, 40);
        for expected in [
            "导入预览",
            "已导入=1 已跳过=1 不支持=0 警告=1",
            "已导入: gs",
            "已跳过: taken",
            "警告：",
            "仅预览：数据库尚未更改",
            "y 导入",
            "c 冲突策略",
        ] {
            assert!(report.contains(expected), "missing {expected}: {report}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('X'));
        let export = render_string(&mut app, 120, 40);
        for expected in [
            "导出别名",
            "文件：",
            "格式：",
            "范围：",
            "共享数据库中的全部别名（已加载 1 条）",
            "核心会省略敏感环境变量",
            "Enter 导出",
            "Esc 取消",
            "按 Enter 导出",
        ] {
            assert!(export.contains(expected), "missing {expected}: {export}");
        }
        for old in ["Export aliases", "Scope:", "Enter export", "Esc cancel"] {
            assert!(!export.contains(old), "english leak {old}: {export}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        press(&mut app, crossterm::event::KeyCode::Char('S'));
        let settings = render_string(&mut app, 120, 40);
        for expected in [
            "设置 [字段：runtime.default_shell]",
            "配置目录：",
            "启动时固定",
            "这些设置与 CLI 和 GUI 共享",
            "作用",
            "runtime.language 是共享语言模式",
            "Ctrl+S 保存",
        ] {
            assert!(
                settings.contains(expected),
                "missing {expected}: {settings}"
            );
        }
        for old in [
            "Settings [field:",
            "Config dir:",
            "fixed at startup",
            "Effects",
            "not localized yet",
            "Ctrl+S save",
        ] {
            assert!(!settings.contains(old), "english leak {old}: {settings}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        press(&mut app, crossterm::event::KeyCode::Char('d'));
        let delete = render_string(&mut app, 120, 40);
        for expected in [
            "[modal] 删除别名",
            "删除“gs”？",
            "受影响的 Shell",
            "墓碑",
            "目标可执行文件/文件不会被删除",
            "y 确认删除 (!)",
            "n/Esc 取消",
        ] {
            assert!(delete.contains(expected), "missing {expected}: {delete}");
        }
        for old in [
            "Delete alias",
            "Affected shells",
            "Tombstones",
            "NOT deleted",
        ] {
            assert!(!delete.contains(old), "english leak {old}: {delete}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(vec![
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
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
        let setup_rendered = render_string(&mut app, 120, 34);
        for expected in [
            "Shell 集成（首次运行）",
            "未找到",
            "Space 选择",
            "Enter 预览/应用",
            "e 路径",
            "c 默认值",
            "q 跳过/返回",
            "[1/4]",
            "正在检测 Shell",
        ] {
            assert!(
                setup_rendered.contains(expected),
                "missing {expected}: {setup_rendered}"
            );
        }
        // Embedded setup has a single key bar and status line (the global
        // footer); the internal duplicate panes are gone.
        assert_eq!(
            setup_rendered.matches("Enter 预览/应用").count(),
            1,
            "{setup_rendered}"
        );
        assert!(!setup_rendered.contains("╭Keys"), "{setup_rendered}");
        assert!(!setup_rendered.contains("╭Status"), "{setup_rendered}");
        for old in [
            "Shell integration (first run)",
            "Space select",
            "Enter preview/apply",
            "e paths",
            "c defaults",
            "not found",
        ] {
            assert!(
                !setup_rendered.contains(old),
                "english leak {old}: {setup_rendered}"
            );
        }
        // All four shells are visible at the minimum 80x24 frame now that the
        // duplicate panels no longer consume most of the body.
        let setup_80 = render_string(&mut app, 80, 24);
        for label in ["Bash", "Zsh", "PowerShell 5.1", "PowerShell 7"] {
            assert!(setup_80.contains(label), "missing {label}: {setup_80}");
        }
        assert!(setup_80.contains("[1/4]"), "{setup_80}");
        assert_eq!(setup_80.matches("Enter 预览/应用").count(), 1, "{setup_80}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn zh_preview_sync_doctor_states_tiny_terminal_and_widths_are_localized() {
        let (root, mut app) = test_app_zh("zh-more");
        let mut alias = seed(&app, "gs", "git");
        alias.executable = "C:\\长路径\\工具.exe".into();
        alias.tags = vec!["中文".into()];
        AliasService::new(&app.database).update(alias).unwrap();
        app.reload();

        let browse = render_string(&mut app, 80, 24);
        assert!(browse.contains("删除 (!)"), "{browse}");
        assert!(browse.contains("退出"), "{browse}");
        assert_eq!(browse.lines().count(), 24);
        let groups = footer_groups(&app);
        for width in [80usize, 120] {
            let lines = keybar::render_groups(Theme::mono(), &groups, width, 2);
            assert!(lines.len() <= 2);
            for line in keybar::plain_text(&lines) {
                assert!(text::display_width(&line) <= width, "{line}");
                assert!(!line.contains('…'));
            }
        }

        press(&mut app, crossterm::event::KeyCode::Char('p'));
        let preview = render_string(&mut app, 120, 40);
        for expected in [
            "预览 [bash] 别名定义",
            "（敏感环境变量已隐藏）",
            "行 1-",
            "f 模式",
            "j/k 滚动",
        ] {
            assert!(preview.contains(expected), "missing {expected}: {preview}");
        }
        for old in ["Preview [", "env masked", "alias definition", "f mode"] {
            assert!(!preview.contains(old), "english leak {old}: {preview}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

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
        let sync = render_string(&mut app, 120, 32);
        for expected in [
            "自动同步结果（来自保存）（修订 4）",
            "缺少加载器",
            "生成文件：",
            "加载器：",
            "未安装",
            "重载：",
            "重载不会自动执行",
        ] {
            assert!(sync.contains(expected), "missing {expected}: {sync}");
        }
        for old in [
            "Auto-sync results after save",
            "NOT executed automatically",
            "not installed",
            "reload:",
        ] {
            assert!(!sync.contains(old), "english leak {old}: {sync}");
        }

        app.screen = Screen::Doctor(DoctorState {
            findings: vec![
                DoctorFinding {
                    shell: None,
                    severity: "error",
                    code: "database_missing",
                    message: "CORE FALLBACK MESSAGE".into(),
                    action: Some("CORE FALLBACK ACTION".into()),
                    detail: None,
                },
                DoctorFinding {
                    shell: Some(ShellKind::Bash),
                    severity: "warning",
                    code: "loader_missing",
                    message: "CORE FALLBACK MESSAGE".into(),
                    action: Some("CORE FALLBACK ACTION".into()),
                    detail: None,
                },
            ],
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let doctor = render_string(&mut app, 120, 34);
        for expected in [
            "诊断（2 个问题）",
            "配置目录中缺少别名数据库文件。",
            "创建配置目录或运行任意别名命令以初始化数据库。",
            "此 Shell 配置文件中未安装 Alias Manager 加载器。",
            "重新安装 Shell 集成。",
            "操作：",
        ] {
            assert!(doctor.contains(expected), "missing {expected}: {doctor}");
        }
        assert!(!doctor.contains("CORE FALLBACK"), "{doctor}");
        for old in [
            "Doctor (",
            "No findings.",
            "The Alias Manager loader is not installed",
        ] {
            assert!(!doctor.contains(old), "english leak {old}: {doctor}");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (empty_root, mut empty) = test_app_zh("zh-empty");
        let empty_rendered = render_string(&mut empty, 80, 24);
        assert!(empty_rendered.contains("还没有别名。"), "{empty_rendered}");
        assert!(
            empty_rendered.contains("按 n 新建别名。"),
            "{empty_rendered}"
        );
        assert!(
            !empty_rendered.contains("No aliases yet."),
            "{empty_rendered}"
        );
        drop(empty);
        let _ = std::fs::remove_dir_all(empty_root);

        let (small_root, mut small) = test_app_zh("zh-small");
        let small_rendered = render_string(&mut small, 40, 15);
        assert!(small_rendered.contains("终端窗口过小"), "{small_rendered}");
        assert!(
            small_rendered.contains("至少需要 80x24"),
            "{small_rendered}"
        );
        assert!(
            small_rendered.contains("按 q / Ctrl+C 退出"),
            "{small_rendered}"
        );
        assert!(
            !small_rendered.contains("Terminal too small"),
            "{small_rendered}"
        );
        drop(small);
        let _ = std::fs::remove_dir_all(small_root);
    }

    #[test]
    fn language_shortcut_repaints_and_external_config_change_applies_on_refresh() {
        let (root, mut app) = test_app("lang-switch-ui");
        seed(&app, "gs", "git");
        app.reload();
        let en = render_string(&mut app, 120, 40);
        assert!(en.contains("Aliases (1)"), "{en}");
        assert!(en.contains("Up/Down move"), "{en}");
        assert!(en.contains("q quit"), "{en}");

        press(&mut app, crossterm::event::KeyCode::Char('L'));
        assert_eq!(app.lang, crate::i18n::Language::Zh);
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        assert_eq!(paths.load_config().unwrap().runtime.language, "zh");
        let zh = render_string(&mut app, 120, 40);
        assert!(zh.contains("别名（1）"), "{zh}");
        assert!(zh.contains("Up/Down 移动"), "{zh}");
        assert!(zh.contains("退出"), "{zh}");
        assert!(!zh.contains("Aliases ("), "{zh}");
        assert!(
            app.status.text.contains("语言已设置为 zh"),
            "{}",
            app.status.text
        );

        press(&mut app, crossterm::event::KeyCode::Char('L'));
        assert_eq!(app.lang, crate::i18n::Language::En);
        assert_eq!(paths.load_config().unwrap().runtime.language, "en");
        let en_again = render_string(&mut app, 120, 40);
        assert!(en_again.contains("Aliases (1)"), "{en_again}");

        // Simulate an external CLI/GUI write to the shared config; a manual
        // refresh picks it up and repaints without restarting.
        let mut config = paths.load_config().unwrap();
        config.runtime.language = "zh".into();
        config.save(&paths).unwrap();
        app.manual_refresh();
        assert_eq!(app.lang, crate::i18n::Language::Zh);
        assert!(
            app.status.text.contains("语言已更新为 zh"),
            "{}",
            app.status.text
        );
        let refreshed = render_string(&mut app, 120, 40);
        assert!(refreshed.contains("别名（1）"), "{refreshed}");

        // Opening Settings reloads config.toml, so an external switch back to
        // English is also visible without pressing R first.
        let mut config = paths.load_config().unwrap();
        config.runtime.language = "en".into();
        config.save(&paths).unwrap();
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        assert_eq!(app.lang, crate::i18n::Language::En);
        assert!(matches!(app.screen, Screen::Settings(_)));
        let settings = render_string(&mut app, 120, 40);
        assert!(settings.contains("Settings [field:"), "{settings}");
        // Opening Settings after an external language change resets the old
        // Chinese status to the new language's localized Ready line.
        assert!(
            settings.contains("[info] Ready. Press ? for help."),
            "{settings}"
        );
        assert!(!settings.contains("就绪"), "{settings}");

        // Reverse direction: Chinese was written externally while Settings was
        // clean; opening Settings resets the English Ready status too.
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(matches!(app.screen, Screen::Browse));
        let mut config = paths.load_config().unwrap();
        config.runtime.language = "zh".into();
        config.save(&paths).unwrap();
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        assert_eq!(app.lang, crate::i18n::Language::Zh);
        let settings_zh = render_string(&mut app, 120, 40);
        assert!(
            settings_zh.contains("[info] 就绪。按 ? 查看帮助。"),
            "{settings_zh}"
        );
        assert!(
            !settings_zh.contains("Ready. Press ? for help."),
            "{settings_zh}"
        );
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Next startup reads the same persisted Chinese mode.
        drop(app);
        let reopened = App::new(root.clone()).unwrap();
        assert_eq!(reopened.lang, crate::i18n::Language::Zh);
        drop(reopened);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_language_field_repaints_immediately_persists_and_keeps_clean_state() {
        let (root, mut app) = test_app("settings-lang-ui");
        seed(&app, "gs", "git");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        assert_eq!(app.lang, crate::i18n::Language::En);
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert!(matches!(
            &app.screen,
            Screen::Settings(state) if state.field == crate::settings::SettingsField::Language
        ));
        press(&mut app, crossterm::event::KeyCode::Right);
        assert_eq!(app.lang, crate::i18n::Language::Zh);
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        assert_eq!(paths.load_config().unwrap().runtime.language, "zh");
        let zh = render_string(&mut app, 100, 34);
        assert!(zh.contains("设置 [字段：runtime.language]"), "{zh}");
        assert!(zh.contains("配置目录："), "{zh}");
        assert!(zh.contains("作用"), "{zh}");
        assert!(!zh.contains("Settings [field:"), "{zh}");
        // The language was persisted immediately and original/base were
        // updated, so Esc leaves without a dirty-draft confirmation.
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(matches!(app.screen, Screen::Browse));
        assert!(!matches!(app.modal, Some(Modal::ConfirmDiscard)));
        let browse = render_string(&mut app, 80, 24);
        assert!(browse.contains("别名"), "{browse}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn english_doctor_findings_localize_by_code_and_keep_unknown_fallback() {
        let (root, mut app) = test_app("doctor-i18n");
        seed(&app, "gs", "git");
        app.reload();
        app.screen = Screen::Doctor(DoctorState {
            findings: vec![
                DoctorFinding {
                    shell: Some(ShellKind::Bash),
                    severity: "warning",
                    code: "loader_missing",
                    message: "Shell Bash 加载块未安装".into(),
                    action: Some("重新安装 Shell 集成".into()),
                    detail: Some("profile: /tmp/.bashrc".into()),
                },
                DoctorFinding {
                    shell: None,
                    severity: "info",
                    code: "unknown_future_code",
                    message: "核心原始消息".into(),
                    action: Some("核心原始操作".into()),
                    detail: None,
                },
            ],
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let en = render_string(&mut app, 120, 30);
        assert!(
            en.contains("The Alias Manager loader is not installed in this shell profile."),
            "{en}"
        );
        assert!(en.contains("Reinstall shell integration."), "{en}");
        assert!(!en.contains("加载块未安装"), "{en}");
        assert!(!en.contains("重新安装 Shell 集成"), "{en}");
        assert!(en.contains("核心原始消息"), "{en}");
        assert!(en.contains("核心原始操作"), "{en}");
        assert!(en.contains("profile: /tmp/.bashrc"), "{en}");

        app.lang = crate::i18n::Language::Zh;
        app.screen = Screen::Doctor(DoctorState {
            findings: vec![DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "loader_missing",
                message: "CORE EN MESSAGE".into(),
                action: Some("CORE EN ACTION".into()),
                detail: None,
            }],
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let zh = render_string(&mut app, 120, 30);
        assert!(
            zh.contains("此 Shell 配置文件中未安装 Alias Manager 加载器。"),
            "{zh}"
        );
        assert!(zh.contains("重新安装 Shell 集成。"), "{zh}");
        assert!(!zh.contains("CORE EN MESSAGE"), "{zh}");
        assert!(!zh.contains("CORE EN ACTION"), "{zh}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn filter_import_export_footers_use_localized_type_key_in_both_languages() {
        // Chinese: the instruction "type ..." uses the localized key text
        // ("输入"), never the hard-coded English key name.
        let (root, mut app) = test_app_zh("type-key-zh");
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        let groups = footer_groups(&app);
        assert_eq!(groups[0].hints[0].key, "输入");
        assert_eq!(groups[0].hints[0].label, "搜索");
        let filter_zh = render_string(&mut app, 80, 24);
        assert!(filter_zh.contains("输入 搜索"), "{filter_zh}");
        assert!(!filter_zh.contains("type "), "{filter_zh}");
        press(&mut app, crossterm::event::KeyCode::Esc);

        press(&mut app, crossterm::event::KeyCode::Char('I'));
        let import_groups = footer_groups(&app);
        assert_eq!(import_groups[0].hints[0].key, "输入");
        assert_eq!(import_groups[0].hints[0].label, "文件路径");
        let import_zh = render_string(&mut app, 80, 24);
        assert!(import_zh.contains("输入 文件路径"), "{import_zh}");
        assert!(!import_zh.contains("type "), "{import_zh}");
        press(&mut app, crossterm::event::KeyCode::Esc);

        press(&mut app, crossterm::event::KeyCode::Char('X'));
        let export_groups = footer_groups(&app);
        assert_eq!(export_groups[0].hints[0].key, "输入");
        assert_eq!(export_groups[0].hints[0].label, "文件路径");
        let export_zh = render_string(&mut app, 80, 24);
        assert!(export_zh.contains("输入 文件路径"), "{export_zh}");
        assert!(!export_zh.contains("type "), "{export_zh}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // English keeps the localized English key text ("type") with the same
        // structure.
        let (en_root, mut en_app) = test_app("type-key-en");
        seed(&en_app, "gs", "tool");
        en_app.reload();
        press(&mut en_app, crossterm::event::KeyCode::Char('/'));
        let groups = footer_groups(&en_app);
        assert_eq!(groups[0].hints[0].key, "type");
        assert_eq!(groups[0].hints[0].label, "to search");
        let filter_en = render_string(&mut en_app, 80, 24);
        assert!(filter_en.contains("type to search"), "{filter_en}");
        press(&mut en_app, crossterm::event::KeyCode::Esc);

        press(&mut en_app, crossterm::event::KeyCode::Char('I'));
        let import_groups = footer_groups(&en_app);
        assert_eq!(import_groups[0].hints[0].key, "type");
        assert_eq!(import_groups[0].hints[0].label, "a file path");
        let import_en = render_string(&mut en_app, 80, 24);
        assert!(import_en.contains("type a file path"), "{import_en}");
        press(&mut en_app, crossterm::event::KeyCode::Esc);

        press(&mut en_app, crossterm::event::KeyCode::Char('X'));
        let export_groups = footer_groups(&en_app);
        assert_eq!(export_groups[0].hints[0].key, "type");
        assert_eq!(export_groups[0].hints[0].label, "a file path");
        let export_en = render_string(&mut en_app, 80, 24);
        assert!(export_en.contains("type a file path"), "{export_en}");
        drop(en_app);
        let _ = std::fs::remove_dir_all(en_root);
    }

    fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            press(app, crossterm::event::KeyCode::Char(character));
        }
    }

    fn seed_tagged(app: &App, name: &str, tags: &[&str]) -> AliasRecord {
        AliasService::new(&app.database)
            .create(AliasRecord {
                name: name.into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
                ..Default::default()
            })
            .unwrap()
    }

    #[test]
    fn tag_facet_modal_renders_counts_and_header_shows_active_counts() {
        let (root, mut app) = test_app("tag-render");
        seed_tagged(&app, "alpha", &["git", "work"]);
        seed_tagged(&app, "beta", &["git"]);
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('t'));
        let rendered = render_string(&mut app, 100, 30);
        assert!(rendered.contains("Tag filter"), "{rendered}");
        assert!(rendered.contains("[ ] git (2)"), "{rendered}");
        assert!(rendered.contains("[ ] work (1)"), "{rendered}");
        assert!(rendered.contains("Space toggle"), "{rendered}");
        assert!(rendered.contains("c clear"), "{rendered}");
        assert!(rendered.contains("Enter apply"), "{rendered}");

        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Enter);
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("tags: git(2)"), "{rendered}");
        assert!(rendered.contains("sort: name"), "{rendered}");
        assert!(rendered.contains("Aliases (2)"), "{rendered}");

        // Apply both tags and verify the active counts and sort indicator.
        press(&mut app, crossterm::event::KeyCode::Char('t'));
        press(&mut app, crossterm::event::KeyCode::Down);
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Enter);
        press(&mut app, crossterm::event::KeyCode::Char('o'));
        press(&mut app, crossterm::event::KeyCode::Char('O'));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("tags: git(2),work(1)"), "{rendered}");
        assert!(rendered.contains("sort: updated_at desc"), "{rendered}");
        assert!(rendered.contains("Aliases (1)"), "{rendered}");
        press(&mut app, crossterm::event::KeyCode::Esc);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn multi_select_and_bulk_modals_render_en_zh_ascii_and_mono() {
        let (root, mut app) = test_app("bulk-render");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));

        for (width, height) in [(80u16, 24u16), (120, 40)] {
            let rendered = render_string(&mut app, width, height);
            for token in [
                "selected: 2",
                "selected 2",
                "Space mark",
                "a all visible",
                "Esc exit",
                "e enable",
                "u disable",
                "d delete (!)",
                "t add tag",
                "T remove tag",
                "[x] [on] alpha",
            ] {
                assert!(
                    rendered.contains(token),
                    "{width}x{height} missing {token}: {rendered}"
                );
            }
        }

        // Bulk delete confirmation lists count, shells, tombstones and target
        // safety; it never claims target files are deleted.
        press(&mut app, crossterm::event::KeyCode::Char('d'));
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "Delete 2 aliases",
            "Delete 2 selected aliases?",
            "Affected shells (1): bash",
            "Tombstones:",
            "revision+1",
            "NOT deleted",
            "y confirm delete (!)",
            "n/Esc cancel",
        ] {
            assert!(rendered.contains(token), "missing {token}: {rendered}");
        }
        press(&mut app, crossterm::event::KeyCode::Char('n'));

        // Bulk tag input previews normalized tags and blocks an empty submit.
        press(&mut app, crossterm::event::KeyCode::Char('t'));
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "Bulk add tag",
            "Tags (comma-separated): ",
            "Targets: 2 selected alias(es)",
            "enter at least one non-empty tag",
            "Enter apply",
            "Esc cancel",
        ] {
            assert!(rendered.contains(token), "missing {token}: {rendered}");
        }
        type_text(&mut app, " work , work ");
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("[ok] tags to apply: work"), "{rendered}");
        press(&mut app, crossterm::event::KeyCode::Esc);

        // ASCII + monochrome selection mode keeps text markers and separators.
        app.theme = Theme::ascii_only();
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("selected: 2"), "{rendered}");
        assert!(rendered.contains(" | "), "{rendered}");
        assert!(rendered.contains(" - "), "{rendered}");
        assert!(rendered.contains("[x]"), "{rendered}");
        for unicode in ['│', '·', '╭', '╮', '╰', '╯'] {
            assert!(
                !rendered.contains(unicode),
                "ascii leaked {}: {rendered}",
                unicode
            );
        }
        app.theme = Theme::mono();
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        for y in 0..24 {
            for x in 0..80 {
                let cell = &buffer[(x, y)];
                assert_eq!(cell.fg, ratatui::style::Color::Reset);
                assert_eq!(cell.bg, ratatui::style::Color::Reset);
            }
        }
        assert!(render_string(&mut app, 80, 24).contains("d delete (!)"));
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(!app.selection_mode);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Chinese selection, delete confirmation and tag input are localized.
        let (zh_root, mut zh_app) = test_app_zh("bulk-render-zh");
        seed(&zh_app, "alpha", "tool");
        seed(&zh_app, "beta", "tool");
        zh_app.reload();
        press(&mut zh_app, crossterm::event::KeyCode::Char('v'));
        press(&mut zh_app, crossterm::event::KeyCode::Char('a'));
        let rendered = render_string(&mut zh_app, 80, 24);
        for token in [
            "已选：2",
            "已选 2",
            "Space 标记",
            "a 全选可见",
            "Esc 退出",
            "e 启用",
            "u 禁用",
            "d 删除 (!)",
            "t 加标签",
            "T 去标签",
        ] {
            assert!(rendered.contains(token), "zh missing {token}: {rendered}");
        }
        assert!(!rendered.contains("Space mark"), "{rendered}");
        assert!(!rendered.contains("selected: 2"), "{rendered}");

        press(&mut zh_app, crossterm::event::KeyCode::Char('d'));
        let rendered = render_string(&mut zh_app, 80, 24);
        for token in [
            "删除 2 个别名",
            "删除所选的 2 个别名？",
            "受影响的 Shell（1）：bash",
            "墓碑：",
            "不会被删除",
            "y 确认删除 (!)",
        ] {
            assert!(
                rendered.contains(token),
                "zh modal missing {token}: {rendered}"
            );
        }
        assert!(!rendered.contains("Affected shells"), "{rendered}");
        press(&mut zh_app, crossterm::event::KeyCode::Char('n'));

        press(&mut zh_app, crossterm::event::KeyCode::Char('t'));
        type_text(&mut zh_app, " 工作 , 工作 ");
        let rendered = render_string(&mut zh_app, 80, 24);
        for token in [
            "批量添加标签",
            "标签（逗号分隔）：",
            "目标：已选 2 个别名",
            "[ok] 将应用标签：工作",
            "Enter 应用",
            "Esc 取消",
        ] {
            assert!(
                rendered.contains(token),
                "zh tag modal missing {token}: {rendered}"
            );
        }
        assert!(!rendered.contains("Bulk add tag"), "{rendered}");
        press(&mut zh_app, crossterm::event::KeyCode::Esc);
        press(&mut zh_app, crossterm::event::KeyCode::Esc);
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn bulk_result_screen_renders_every_outcome_in_both_languages() {
        let (root, mut app) = test_app("bulk-result-render");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();
        // Enable all: both are already enabled -> skipped, no auto-sync.
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char('a'));
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "Bulk enable results",
            "updated 0  skipped 2  failed 0",
            "auto-sync: no successful changes",
            "[skip] alpha: skipped (already enabled)",
            "[skip] beta: skipped (already enabled)",
            "Bulk enable: updated 0, skipped 2, failed 0",
            "j/k scroll",
            "s sync/retry",
            "Esc back",
        ] {
            assert!(rendered.contains(token), "missing {token}: {rendered}");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Disable one row: updated, auto-sync off suffix.
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Char('u'));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("Bulk disable results"), "{rendered}");
        assert!(rendered.contains("[ok] alpha: updated"), "{rendered}");
        assert!(
            rendered.contains("auto-sync: auto-sync is off"),
            "{rendered}"
        );
        press(&mut app, crossterm::event::KeyCode::Esc);
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // All outcome kinds in one deterministic result screen (English).
        let (root, mut app) = test_app("bulk-result-mixed");
        app.screen = Screen::BulkResult(BulkResultState {
            operation: crate::app::BulkOperation::AddTag,
            results: vec![
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "one".into(),
                    outcome: BulkOutcome::Updated,
                    shells: vec![ShellKind::Bash],
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "two".into(),
                    outcome: BulkOutcome::Skipped(BulkSkipReason::TagAlreadyPresent),
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "three".into(),
                    outcome: BulkOutcome::Conflict("changed externally".into()),
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "four".into(),
                    outcome: BulkOutcome::NotFound,
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "five".into(),
                    outcome: BulkOutcome::Error("disk full".into()),
                    shells: Vec::new(),
                },
            ],
            sync: "auto-sync is off; press s to sync".into(),
            scroll: 0,
        });
        let rendered = render_string(&mut app, 120, 40);
        for token in [
            "Bulk add tag results",
            "updated 1  skipped 1  failed 3",
            "auto-sync: auto-sync is off; press s to sync",
            "[ok] one: updated",
            "[skip] two: skipped (tag already present)",
            "[warn] three: conflict: changed externally",
            "[warn] four: not found",
            "[error] five: error: disk full",
        ] {
            assert!(rendered.contains(token), "missing {token}: {rendered}");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        // Chinese result screen has no English outcome leakage.
        let (zh_root, mut zh_app) = test_app_zh("bulk-result-zh");
        zh_app.screen = Screen::BulkResult(BulkResultState {
            operation: crate::app::BulkOperation::Enable,
            results: vec![
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "one".into(),
                    outcome: BulkOutcome::Updated,
                    shells: vec![ShellKind::Bash],
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "two".into(),
                    outcome: BulkOutcome::Skipped(BulkSkipReason::AlreadyDisabled),
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "three".into(),
                    outcome: BulkOutcome::Conflict("changed externally".into()),
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "four".into(),
                    outcome: BulkOutcome::NotFound,
                    shells: Vec::new(),
                },
                BulkItemResult {
                    id: uuid::Uuid::new_v4(),
                    name: "five".into(),
                    outcome: BulkOutcome::Error("disk full".into()),
                    shells: Vec::new(),
                },
            ],
            sync: "自动同步已关闭；按 s 同步".into(),
            scroll: 0,
        });
        let rendered = render_string(&mut zh_app, 120, 40);
        for token in [
            "批量启用结果",
            "已更新 1  已跳过 1  失败 3",
            "自动同步：自动同步已关闭；按 s 同步",
            "[ok] one: 已更新",
            "[skip] two: 已跳过（已禁用）",
            "[warn] three: 冲突：changed externally",
            "[warn] four: 未找到",
            "[error] five: 错误：disk full",
            "滚动",
            "s 同步/重试",
            "返回",
        ] {
            assert!(rendered.contains(token), "zh missing {token}: {rendered}");
        }
        for old in ["Bulk enable results", "updated 1", "not found", "Esc back"] {
            assert!(!rendered.contains(old), "english leak {old}: {rendered}");
        }
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    /// Joins a rendered frame into flush text that survives word/CJK wrapping
    /// across pane rows: border glyphs are dropped, wrapped rows are joined
    /// with a space for Latin text and directly at CJK/CJK-punctuation
    /// boundaries, and whitespace is collapsed. Long temp paths differ between
    /// platforms, so prose assertions must never depend on where a row wraps.
    fn normalized_screen(rendered: &str) -> String {
        fn is_cjk(ch: char) -> bool {
            matches!(ch as u32, 0x3000..=0x303f | 0x4e00..=0x9fff | 0xff00..=0xffef)
        }
        let mut out = String::new();
        for line in rendered.lines() {
            let content: String = line
                .trim()
                .chars()
                .filter(|ch| {
                    !matches!(
                        ch,
                        '│' | '|'
                            | '╭'
                            | '╮'
                            | '╰'
                            | '╯'
                            | '─'
                            | '┌'
                            | '┐'
                            | '└'
                            | '┘'
                            | '═'
                            | '║'
                            | '╔'
                            | '╗'
                            | '╚'
                            | '╝'
                            | '+'
                    )
                })
                .collect();
            let piece = content.split_whitespace().collect::<Vec<_>>().join(" ");
            if piece.is_empty() || piece.chars().all(|ch| ch == '-') {
                continue;
            }
            if out.is_empty() {
                out.push_str(&piece);
                continue;
            }
            let last = out.chars().last().unwrap_or(' ');
            let first = piece.chars().next().unwrap_or(' ');
            if is_cjk(last) || is_cjk(first) {
                out.push_str(&piece);
            } else {
                out.push(' ');
                out.push_str(&piece);
            }
        }
        out
    }

    /// Compact wrap-tolerant view used for path assertions: strips border
    /// glyphs and rule-only rows, trims each row, and concatenates the rows
    /// without inserting spaces so a long path broken across wrapped rows is
    /// reconstructed exactly (unlike `normalized_screen`, which preserves word
    /// boundaries for prose).
    fn compact_screen(rendered: &str) -> String {
        let mut out = String::new();
        for line in rendered.lines() {
            let content: String = line
                .trim()
                .chars()
                .filter(|ch| {
                    !matches!(
                        ch,
                        '│' | '|'
                            | '╭'
                            | '╮'
                            | '╰'
                            | '╯'
                            | '─'
                            | '┌'
                            | '┐'
                            | '└'
                            | '┘'
                            | '═'
                            | '║'
                            | '╔'
                            | '╗'
                            | '╚'
                            | '╝'
                            | '+'
                    )
                })
                .collect();
            let trimmed = content.trim();
            if trimmed.is_empty() || trimmed.chars().all(|ch| ch == '-' || ch.is_whitespace()) {
                continue;
            }
            out.push_str(trimmed);
        }
        out
    }

    fn press_key(app: &mut App, code: crossterm::event::KeyCode) {
        app.handle_key(crossterm::event::KeyEvent::new(
            code,
            crossterm::event::KeyModifiers::NONE,
        ));
    }

    #[test]
    fn uninstall_screen_renders_plan_confirm_blockers_and_result_en_zh_ascii() {
        let _home = crate::test_support::HomeGuard::new("uninstall-render");
        let (root, mut app) = test_app("uninstall-render");
        let profile = root.join("bashrc");
        std::fs::write(root.join("generated/bash.sh"), "generated\n").unwrap();
        std::fs::write(root.join("aliases.db"), "db\n").unwrap();
        std::fs::write(root.join("operation.journal"), "state=completed\n").unwrap();
        std::fs::create_dir_all(root.join("backups/rc")).unwrap();
        std::fs::write(root.join("backups/rc/old.bak"), "old\n").unwrap();
        let target = root.join("target.py");
        std::fs::write(&target, "print(1)\n").unwrap();

        press_key(&mut app, crossterm::event::KeyCode::Char('U'));
        assert!(matches!(app.screen, Screen::Uninstall(_)));
        // The 120x40 layout keeps the title, mode line, impact header and key
        // bar visible; the full plan (all candidates with isolated HOME paths)
        // is verified in a taller frame and via the scrollable body.
        let wide40 = render_string(&mut app, 120, 40);
        let wide40_text = normalized_screen(&wide40);
        for token in [
            "Uninstall — choose mode",
            "[x] Retain (default)",
            "Loader blocks:",
            "r retain",
            "p purge",
            "Enter preview",
            "Esc cancel",
            "focus: uninstall",
        ] {
            assert!(
                wide40_text.contains(token),
                "missing `{token}` in 120x40:
{wide40}"
            );
        }
        let en = render_string(&mut app, 120, 60);
        let en_text = normalized_screen(&en);
        for token in [
            "Uninstall — choose mode",
            "Mode: ",
            "[x] Retain (default)",
            "[ ] Purge",
            "Loader blocks:",
            "will be removed",
            "Retained data files (4):",
            "Retained backups:",
            "Retained config:",
            "Referenced target files are never deleted or modified.",
            "r retain",
            "p purge",
            "Enter preview",
            "Esc cancel",
            "focus: uninstall",
        ] {
            assert!(en_text.contains(token), "missing `{token}` in:\n{en}");
        }
        assert!(
            en_text.contains("bash: managed block will be removed"),
            "configured loader state missing:\n{en}"
        );
        assert!(
            compact_screen(&en).contains("aliases.db.open.lock"),
            "retained lock file missing:\n{en}"
        );
        for path_token in ["aliases.db", "config.toml"] {
            assert!(
                compact_screen(&en).contains(path_token),
                "retained path token {path_token} missing:\n{en}"
            );
        }
        assert!(
            compact_screen(&en).contains(&profile.display().to_string()),
            "configured profile path missing after wrap compaction:\n{en}"
        );

        // 80x24 stays readable and keeps the essential key bar visible.
        let narrow = render_string(&mut app, 80, 24);
        let narrow_text = normalized_screen(&narrow);
        assert!(narrow_text.contains("Uninstall — choose mode"), "{narrow}");
        assert!(narrow_text.contains("r retain"), "{narrow}");
        assert!(narrow_text.contains("p purge"), "{narrow}");
        assert!(narrow_text.contains("Esc cancel"), "{narrow}");

        // Purge preview lists the exact deletions and still protects targets.
        press_key(&mut app, crossterm::event::KeyCode::Char('p'));
        let purge = render_string(&mut app, 120, 60);
        let purge_text = normalized_screen(&purge);
        assert!(purge_text.contains("[ ] Retain (default)"), "{purge}");
        assert!(purge_text.contains("[x] Purge"), "{purge}");
        assert!(purge_text.contains("Files deleted by purge ("), "{purge}");
        assert!(
            compact_screen(&purge).contains("aliases.db.open.lock"),
            "purge deletion list missing lock file:\n{purge}"
        );
        for path_token in ["aliases.db", "operation.journal"] {
            assert!(
                compact_screen(&purge).contains(path_token),
                "purge path token {path_token} missing (wrap-tolerant):\n{purge}"
            );
        }
        assert!(
            purge_text.contains("Referenced target files are never deleted"),
            "{purge}"
        );

        press_key(&mut app, crossterm::event::KeyCode::Enter);
        let confirm = render_string(&mut app, 120, 60);
        let confirm_text = normalized_screen(&confirm);
        assert!(confirm_text.contains("Uninstall — confirm"), "{confirm}");
        assert!(
            confirm_text.contains("Press y to review the final purge confirmation"),
            "{confirm}"
        );
        assert!(
            compact_screen(&confirm).contains("aliases.db.open.lock"),
            "purge confirmation must list the database lock file:\n{confirm}"
        );
        assert!(
            confirm_text.contains("y continue to purge (!)"),
            "{confirm}"
        );
        press_key(&mut app, crossterm::event::KeyCode::Char('y'));
        let final_confirm = render_string(&mut app, 120, 60);
        let final_confirm_text = normalized_screen(&final_confirm);
        assert!(
            final_confirm_text.contains("Uninstall — final purge confirmation"),
            "{final_confirm}"
        );
        assert!(
            final_confirm_text.contains("Final confirmation (!): purge permanently deletes"),
            "{final_confirm}"
        );
        assert!(
            compact_screen(&final_confirm).contains("aliases.db.open.lock"),
            "final purge confirmation must list the database lock file:\n{final_confirm}"
        );
        assert!(
            final_confirm_text.contains("y confirm purge (!)"),
            "{final_confirm}"
        );
        assert!(
            final_confirm_text.contains("n/Esc cancel"),
            "{final_confirm}"
        );

        // ASCII + NO_COLOR keeps all meaning through text and `+ - |` borders.
        app.theme = Theme::ascii_only();
        let ascii = render_string(&mut app, 80, 24);
        for glyph in ["+", "-", "|"] {
            assert!(ascii.contains(glyph), "missing {glyph}: {ascii}");
        }
        for unicode in ["╭", "╮", "╰", "╯", "│", "─", "┌", "┐", "└", "┘"] {
            assert!(!ascii.contains(unicode), "unicode {unicode}: {ascii}");
        }
        assert!(
            normalized_screen(&ascii).contains("confirm purge (!)"),
            "{ascii}"
        );

        // Blocked profiles render the reason and refuse to advance.
        app.theme = Theme::color();
        app.screen = Screen::Browse;
        let malformed = format!(
            "before\n{}\nuser middle\n{}\nafter\n",
            aliasmgr_core::shells::common::END_MARKER,
            aliasmgr_core::shells::common::START_MARKER
        );
        std::fs::write(&profile, &malformed).unwrap();
        press_key(&mut app, crossterm::event::KeyCode::Char('U'));
        let blocked = render_string(&mut app, 120, 60);
        let blocked_text = normalized_screen(&blocked);
        assert!(
            blocked_text.contains("Blocked — resolve these before uninstalling"),
            "{blocked}"
        );
        assert!(
            blocked_text.contains("unpaired, duplicated or out-of-order markers; fix them by hand"),
            "{blocked}"
        );
        assert!(
            blocked_text.contains("blocked: malformed markers"),
            "{blocked}"
        );
        press_key(&mut app, crossterm::event::KeyCode::Enter);
        let refused = render_string(&mut app, 120, 60);
        assert!(
            normalized_screen(&refused).contains("Uninstall is blocked"),
            "{refused}"
        );
        assert!(matches!(
            &app.screen,
            Screen::Uninstall(state) if state.phase == crate::uninstall_ui::UninstallPhase::Choose
        ));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), malformed);

        // Result screen reports removed/retained files and the purge note.
        let mut result_state =
            crate::uninstall_ui::UninstallState::new(&root, crate::i18n::Language::En);
        let mut report = aliasmgr_core::uninstall::UninstallReport {
            mode: aliasmgr_core::uninstall::UninstallMode::Purge,
            loader_removed: true,
            ..Default::default()
        };
        report.removed_loader_blocks.push(profile.clone());
        report.removed_files.push(root.join("aliases.db"));
        report
            .errors
            .push(aliasmgr_core::uninstall::UninstallIssue {
                code: "purge_remove_failed".into(),
                shell: None,
                path: Some(root.join("generated/bash.sh")),
                detail: "busy".into(),
            });
        result_state.on_result(report);
        app.screen = Screen::Uninstall(Box::new(result_state));
        let result = render_string(&mut app, 120, 60);
        let result_text = normalized_screen(&result);
        for token in [
            "Uninstall — result",
            "Uninstall completed with 1 error(s).",
            "Removed loader blocks (1):",
            "Deleted files (1):",
            "Errors (1):",
            "purge_remove_failed",
            "Target files, config.toml and backups were not deleted.",
            "returning to Browse creates a fresh empty database",
            "Enter/Esc = back to Browse, q = quit",
        ] {
            assert!(
                result_text.contains(token),
                "missing `{token}` in:\n{result}"
            );
        }
        if let Screen::Uninstall(state) = &mut app.screen {
            state.on_leave_error("reopen failed: aliases.db is a directory".into());
        }
        let retried = render_string(&mut app, 120, 60);
        let retried_text = normalized_screen(&retried);
        assert!(
            retried_text.contains("! reopen failed: aliases.db is a directory"),
            "{retried}"
        );
        assert!(retried_text.contains("Uninstall — result"), "{retried}");

        // Chinese pack localizes the screen, warnings, hints and key bar.
        let (zh_root, mut zh_app) = test_app_zh("uninstall-render-zh");
        std::fs::write(zh_root.join("generated/bash.sh"), "generated\n").unwrap();
        press_key(&mut zh_app, crossterm::event::KeyCode::Char('U'));
        let zh = render_string(&mut zh_app, 120, 60);
        let zh_text = normalized_screen(&zh);
        for token in [
            "卸载 — 选择模式",
            "模式：",
            "保留（默认）",
            "清除",
            "加载器区块：",
            "将移除受管区块",
            "保留的数据文件",
            "保留的备份：",
            "保留的配置：",
            "被引用的目标文件绝不会被删除或修改。",
            "r 保留",
            "p 清除",
            "Enter 预览",
            "Esc 取消",
        ] {
            assert!(zh_text.contains(token), "zh missing `{token}` in:\n{zh}");
        }
        let zh_narrow = render_string(&mut zh_app, 80, 24);
        let zh_narrow_text = normalized_screen(&zh_narrow);
        assert!(zh_narrow_text.contains("r 保留"), "{zh_narrow}");
        assert!(zh_narrow_text.contains("Esc 取消"), "{zh_narrow}");
        drop(app);
        drop(zh_app);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn uninstall_render_handles_long_wrapped_paths_and_prose_en_zh() {
        let _home = crate::test_support::HomeGuard::new("uninstall-long-wrap");
        let base = std::env::temp_dir().join(format!(
            "aliasmgr-tui-uninstall-long-wrap-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let long_segment = format!("long-directory-root-{}", "abcdefghij".repeat(10));
        let root = base.join(long_segment);
        std::fs::create_dir_all(root.join("generated")).unwrap();
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = aliasmgr_core::config::AppConfig::default();
        config.shells.bash_rc_path = Some(root.join("bashrc"));
        config.shells.zsh_rc_path = Some(root.join("zshrc"));
        config.shells.powershell5_profile_path = Some(root.join("ps5.ps1"));
        config.shells.powershell7_profile_path = Some(root.join("ps7.ps1"));
        config.save(&paths).unwrap();
        let profile = root.join("bashrc");
        std::fs::write(
            &profile,
            format!(
                "before\n{}\nuser middle\n{}\nafter\n",
                aliasmgr_core::shells::common::END_MARKER,
                aliasmgr_core::shells::common::START_MARKER
            ),
        )
        .unwrap();
        std::fs::write(root.join("generated/bash.sh"), "generated\n").unwrap();

        let mut app = App::new(root.clone()).unwrap();
        app.theme = Theme::color();
        press_key(&mut app, crossterm::event::KeyCode::Char('U'));
        let narrow = render_string(&mut app, 80, 24);
        // A ~120-char root directory cannot fit in an 80-column pane row, so
        // this proves the wrapped-row path is exercised on every platform.
        assert!(
            !narrow.contains(&profile.display().to_string()),
            "long profile path unexpectedly fit on one row:\n{narrow}"
        );
        let narrow_text = normalized_screen(&narrow);
        assert!(
            compact_screen(&narrow).contains(&profile.display().to_string()),
            "wrapped long profile path was not reconstructed by compact_screen:\n{narrow}"
        );
        for token in [
            "Blocked — resolve these before uninstalling",
            "unpaired, duplicated or out-of-order markers; fix them by hand",
            "blocked: malformed markers",
        ] {
            assert!(
                narrow_text.contains(token),
                "80x24 missing `{token}` after wrap normalization:\n{narrow}"
            );
        }
        let wide = render_string(&mut app, 120, 40);
        let wide_text = normalized_screen(&wide);
        for token in [
            "Blocked — resolve these before uninstalling",
            "unpaired, duplicated or out-of-order markers; fix them by hand",
            "blocked: malformed markers",
        ] {
            assert!(
                wide_text.contains(token),
                "120x40 missing `{token}` after wrap normalization:\n{wide}"
            );
        }
        drop(app);

        // Chinese CJK wrapping must reconstruct the prose without inserting
        // spaces between wrapped CJK characters.
        let mut zh_config = paths.load_config().unwrap();
        zh_config.runtime.language = "zh".into();
        zh_config.save(&paths).unwrap();
        let mut zh_app = App::new(root.clone()).unwrap();
        zh_app.theme = Theme::color();
        press_key(&mut zh_app, crossterm::event::KeyCode::Char('U'));
        let zh = render_string(&mut zh_app, 80, 24);
        let zh_text = normalized_screen(&zh);
        for token in [
            "已阻止 — 请先解决以下问题再卸载：",
            "标记不成对、重复或顺序错误；请先手动修复",
            "已阻止：标记格式错误",
        ] {
            assert!(
                zh_text.contains(token),
                "zh 80x24 missing `{token}` after wrap normalization:\n{zh}"
            );
        }
        drop(zh_app);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn narrow_tab_opens_detail_focus_and_keys_return_to_list() {
        let (root, mut app) = test_app("a1-narrow-tab");
        for name in ["a01", "a02", "a03"] {
            seed(&app, name, "tool");
        }
        app.reload();
        let list = render_string(&mut app, 80, 24);
        assert!(list.contains("Aliases (3)"), "{list}");
        assert_eq!(app.focus, Focus::List);
        assert!(!app.show_detail);

        // Tab on the narrow list opens and focuses the detail view instead of
        // moving focus to a hidden pane.
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert!(app.show_detail);
        assert_eq!(app.focus, Focus::Detail);
        let detail = render_string(&mut app, 80, 24);
        assert!(detail.contains("Executable:"), "{detail}");
        assert!(detail.contains("focus: detail"), "{detail}");
        // j/k now scroll the visible detail; the list selection stays put.
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(app.selected, 0);
        assert_eq!(app.detail_scroll, 1);

        // Tab returns to the list (detail closes), so j moves the selection.
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert!(!app.show_detail);
        assert_eq!(app.focus, Focus::List);
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(app.selected, 1);
        let list_again = render_string(&mut app, 80, 24);
        assert!(list_again.contains("2/3"), "{list_again}");

        // Enter opens detail, Esc returns and clears applied filters.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "a0");
        press(&mut app, crossterm::event::KeyCode::Enter);
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert!(app.show_detail);
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(!app.show_detail);
        assert_eq!(app.focus, Focus::List);
        assert!(app.filter.input.is_empty());

        // BackTab on the narrow list also opens detail.
        press(&mut app, crossterm::event::KeyCode::BackTab);
        assert!(app.show_detail);
        assert_eq!(app.focus, Focus::Detail);
        press(&mut app, crossterm::event::KeyCode::Esc);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn resize_between_wide_and_narrow_reconciles_detail_focus() {
        let (root, mut app) = test_app("a1-resize");
        for name in ["a01", "a02", "a03"] {
            seed(&app, name, "tool");
        }
        app.reload();
        let _ = render_string(&mut app, 120, 40);
        assert!(app.wide_layout);
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert_eq!(app.focus, Focus::Detail);
        assert!(!app.show_detail);

        // Wide -> narrow: the detail pane is no longer visible, so focus is
        // reconciled back to the list and j moves the selection again.
        let narrow = render_string(&mut app, 80, 24);
        assert!(!app.wide_layout);
        assert_eq!(app.focus, Focus::List);
        assert!(!app.show_detail);
        assert!(narrow.contains("Aliases (3)"), "{narrow}");
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(app.selected, 1);

        // Wide reconcile clears single-pane detail state; returning narrow
        // shows the list again instead of reviving the hidden detail.
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert!(app.show_detail && app.focus == Focus::Detail);
        let _ = render_string(&mut app, 120, 40);
        assert!(app.wide_layout);
        assert!(
            !app.show_detail,
            "wide layout must clear narrow detail state"
        );
        let narrow_back = render_string(&mut app, 80, 24);
        assert!(!app.wide_layout);
        assert!(!app.show_detail);
        assert_eq!(app.focus, Focus::List);
        assert!(narrow_back.contains("Aliases (3)"), "{narrow_back}");

        // Wide focus switch with Tab/Enter/Esc, then narrow shows the list.
        let wide = render_string(&mut app, 120, 40);
        assert!(app.wide_layout);
        assert_eq!(app.focus, Focus::List);
        assert!(wide.contains("focus: list"), "{wide}");
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert_eq!(app.focus, Focus::Detail);
        assert!(!app.show_detail);
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert_eq!(
            app.focus,
            Focus::List,
            "Enter in wide detail focus mirrors Tab back"
        );
        assert!(!app.show_detail);
        press(&mut app, crossterm::event::KeyCode::Tab);
        assert_eq!(app.focus, Focus::Detail);
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert_eq!(app.focus, Focus::List);
        let narrow_after = render_string(&mut app, 80, 24);
        assert!(!app.show_detail);
        assert_eq!(app.focus, Focus::List);
        assert!(narrow_after.contains("Aliases (3)"), "{narrow_after}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_wraps_and_scroll_bounds_are_reachable_at_80x24_en_and_zh() {
        let (root, mut app) = test_app("a2-help-en");
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('?'));
        let first = render_string(&mut app, 80, 24);
        assert!(first.contains("Alias Manager TUI"), "{first}");
        let metrics = app.help_metrics;
        assert!(metrics.max_scroll > 10, "{metrics:?}");
        assert_eq!(metrics.height, 18);
        // PageDown steps by the real viewport height.
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let scroll = match &app.screen {
            Screen::Help(state) => state.scroll,
            _ => panic!("help"),
        };
        assert_eq!(scroll, metrics.height as u16);
        press(&mut app, crossterm::event::KeyCode::Home);
        let mut collected = String::new();
        let mut guard = 0;
        loop {
            let frame = render_string(&mut app, 80, 24);
            collected.push_str(&frame);
            let scroll = match &app.screen {
                Screen::Help(state) => state.scroll,
                _ => panic!("help"),
            };
            if scroll >= metrics.max_scroll {
                break;
            }
            press(&mut app, crossterm::event::KeyCode::PageDown);
            guard += 1;
            assert!(guard < 40, "PageDown never reached the end");
        }
        press(&mut app, crossterm::event::KeyCode::End);
        let end = render_string(&mut app, 80, 24);
        let end_scroll = match &app.screen {
            Screen::Help(state) => state.scroll,
            _ => panic!("help"),
        };
        assert_eq!(end_scroll, metrics.max_scroll);
        // j at the end clamps instead of scrolling into blank space.
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(
            match &app.screen {
                Screen::Help(state) => state.scroll,
                _ => panic!("help"),
            },
            metrics.max_scroll
        );
        let all = normalized_screen(&format!("{collected}\n{end}"));
        for needle in [
            "source/Invoke-Expression",
            "resize to continue",
            "are never deleted",
        ] {
            assert!(all.contains(needle), "missing `{needle}` in help:\n{all}");
        }
        // End shows the final help section, never an empty body.
        assert!(
            end.contains("UNINSTALL") || end.contains("are never deleted"),
            "{end}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a2-help-zh");
        seed(&zh_app, "gs", "tool");
        zh_app.reload();
        press(&mut zh_app, crossterm::event::KeyCode::Char('?'));
        let zh_metrics = zh_app.help_metrics;
        if zh_metrics.max_scroll == 0 {
            let _ = render_string(&mut zh_app, 80, 24);
        }
        let zh_metrics = zh_app.help_metrics;
        assert!(zh_metrics.max_scroll > 5, "{zh_metrics:?}");
        let mut zh_collected = String::new();
        let mut guard = 0;
        loop {
            let frame = render_string(&mut zh_app, 80, 24);
            zh_collected.push_str(&frame);
            let scroll = match &zh_app.screen {
                Screen::Help(state) => state.scroll,
                _ => panic!("help zh"),
            };
            if scroll >= zh_metrics.max_scroll {
                break;
            }
            press(&mut zh_app, crossterm::event::KeyCode::PageDown);
            guard += 1;
            assert!(guard < 40, "zh PageDown never reached the end");
        }
        press(&mut zh_app, crossterm::event::KeyCode::End);
        let zh_end = render_string(&mut zh_app, 80, 24);
        let zh_norm = normalized_screen(&format!("{zh_collected}\n{zh_end}"));
        for needle in [
            "从不运行 source/Invoke-Expression",
            "调整大小后继续",
            "绝不会删除",
        ] {
            assert!(
                zh_norm.contains(needle),
                "zh missing `{needle}`:\n{zh_norm}"
            );
        }
        assert!(
            zh_end.contains("卸载") || zh_end.contains("说明") || zh_end.contains("状态层"),
            "{zh_end}"
        );
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn sync_report_and_bulk_result_scroll_clamp_to_real_wrapped_rows() {
        let (root, mut app) = test_app("a2-sync-bulk-scroll");
        let long = "very-long-generated-path-".repeat(8);
        let results = (0..6)
            .map(|index| aliasmgr_core::sync::ShellSyncOutcome {
                shell: ShellKind::Bash,
                status: ShellStatus::Failed,
                error: Some(format!("failure {index} {}", "details ".repeat(8))),
                error_code: None,
                generated_path: root.join(format!("generated/{long}{index}.sh")),
                loader_installed: false,
                loader_error_code: Some("loader_missing".into()),
            })
            .collect();
        app.screen = Screen::SyncReport(SyncReportState {
            run: SyncRun {
                revision: 7,
                results,
            },
            scroll: 0,
            retry: false,
            auto: None,
        });
        let _ = render_string(&mut app, 80, 24);
        let metrics = app.sync_metrics;
        assert!(metrics.max_scroll > 8, "{metrics:?}");
        assert!(
            metrics.rows > 6 * 5 + 1,
            "wrapped rows must be counted, not results*4+6: {metrics:?}"
        );
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let scroll = match &app.screen {
            Screen::SyncReport(state) => state.scroll,
            _ => panic!("sync report"),
        };
        assert_eq!(scroll, metrics.height as u16);
        press(&mut app, crossterm::event::KeyCode::Home);
        press(&mut app, crossterm::event::KeyCode::End);
        let end = render_string(&mut app, 80, 24);
        let scroll = match &app.screen {
            Screen::SyncReport(state) => state.scroll,
            _ => panic!("sync report"),
        };
        assert_eq!(scroll, metrics.max_scroll);
        assert!(
            normalized_screen(&end).contains("NOT executed automatically"),
            "{end}"
        );
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(
            match &app.screen {
                Screen::SyncReport(state) => state.scroll,
                _ => panic!("sync report"),
            },
            metrics.max_scroll
        );

        let results = (0..30)
            .map(|index| aliasmgr_core::bulk::BulkItemResult {
                id: uuid::Uuid::new_v4(),
                name: format!("alias-{index}-{}", "longname".repeat(10)),
                outcome: if index == 29 {
                    aliasmgr_core::bulk::BulkOutcome::Error("late failure".into())
                } else if index % 3 == 0 {
                    aliasmgr_core::bulk::BulkOutcome::Updated
                } else {
                    aliasmgr_core::bulk::BulkOutcome::Conflict("revision moved".into())
                },
                shells: vec![ShellKind::Bash],
            })
            .collect();
        app.screen = Screen::BulkResult(BulkResultState {
            operation: crate::app::BulkOperation::Enable,
            results,
            sync: "auto-sync is off; press s to sync".into(),
            scroll: 0,
        });
        let _ = render_string(&mut app, 80, 24);
        let bulk = app.bulk_metrics;
        assert!(bulk.max_scroll > 5, "{bulk:?}");
        assert!(
            bulk.rows > 30,
            "wrapped long names must be counted: {bulk:?}"
        );
        press(&mut app, crossterm::event::KeyCode::Home);
        press(&mut app, crossterm::event::KeyCode::PageDown);
        assert_eq!(
            match &app.screen {
                Screen::BulkResult(state) => state.scroll,
                _ => panic!("bulk"),
            },
            bulk.height as u16
        );
        press(&mut app, crossterm::event::KeyCode::End);
        let end = render_string(&mut app, 80, 24);
        assert!(normalized_screen(&end).contains("late failure"), "{end}");
        assert_eq!(
            match &app.screen {
                Screen::BulkResult(state) => state.scroll,
                _ => panic!("bulk"),
            },
            bulk.max_scroll
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn detail_scroll_is_bounded_with_row_indicator_and_home_end() {
        let (root, mut app) = test_app("a6-detail-scroll");
        let alias = AliasRecord {
            name: "longdetail".into(),
            executable: "tool".into(),
            description: "desc".into(),
            fixed_args: (0..20)
                .map(|index| format!("arg-{index}-{}", "value".repeat(6)))
                .collect(),
            shells: vec![ShellKind::Bash],
            tags: vec!["git".into()],
            ..Default::default()
        };
        AliasService::new(&app.database).create(alias).unwrap();
        app.reload();
        let _ = render_string(&mut app, 80, 24);
        press(&mut app, crossterm::event::KeyCode::Enter);
        let first = render_string(&mut app, 80, 24);
        let metrics = app.detail_metrics;
        assert!(metrics.max_scroll > 10, "{metrics:?}");
        assert_eq!(metrics.height, 17);
        assert!(first.contains("rows 1-17/"), "{first}");

        press(&mut app, crossterm::event::KeyCode::PageDown);
        assert_eq!(app.detail_scroll, metrics.height as u16);
        press(&mut app, crossterm::event::KeyCode::End);
        assert_eq!(app.detail_scroll, metrics.max_scroll);
        let end = render_string(&mut app, 80, 24);
        let expected_range = format!(
            "rows {}-{}/{}",
            metrics.max_scroll as usize + 1,
            metrics.rows,
            metrics.rows
        );
        assert!(end.contains(&expected_range), "{expected_range}: {end}");
        let end_text = normalized_screen(&end);
        assert!(end_text.contains("Updated:"), "{end}");
        assert!(
            end_text.contains("Saving writes the database only"),
            "{end}"
        );
        // j at the bottom clamps instead of scrolling to blank space.
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(app.detail_scroll, metrics.max_scroll);
        press(&mut app, crossterm::event::KeyCode::Home);
        assert_eq!(app.detail_scroll, 0);
        let top = render_string(&mut app, 80, 24);
        assert!(top.contains("Target type:"), "{top}");
        assert!(top.contains("rows 1-17/"), "{top}");

        // Wide layout detail focus clamps the same way with its own height.
        press(&mut app, crossterm::event::KeyCode::Esc);
        let _ = render_string(&mut app, 120, 40);
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert_eq!(app.focus, Focus::Detail);
        let _ = render_string(&mut app, 120, 40);
        let wide = app.detail_metrics;
        assert!(wide.max_scroll > 0, "{wide:?}");
        press(&mut app, crossterm::event::KeyCode::End);
        assert_eq!(app.detail_scroll, wide.max_scroll);
        let wide_end = render_string(&mut app, 120, 40);
        assert!(
            normalized_screen(&wide_end).contains("Updated:"),
            "{wide_end}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn doctor_selection_tracks_wrapped_finding_blocks_at_80x24() {
        let (root, mut app) = test_app("a6-doctor-select");
        let findings = (0..12)
            .map(|index| DoctorFinding {
                shell: Some(ShellKind::Bash),
                severity: "warning",
                code: "custom_test_code",
                message: format!("finding {index}"),
                action: None,
                detail: Some(format!("detail {index} {}", "wrapped ".repeat(14))),
            })
            .collect();
        app.screen = Screen::Doctor(DoctorState {
            findings,
            selected: 0,
            scroll: 0,
            busy: false,
            error: None,
        });
        let _ = render_string(&mut app, 80, 24);
        let metrics = app.doctor_metrics();
        let doctor = |app: &App| -> (usize, usize) {
            match &app.screen {
                Screen::Doctor(state) => (state.selected, state.scroll as usize),
                _ => panic!("doctor"),
            }
        };
        assert_eq!(app.doctor_finding_rows.len(), 12);
        assert!(
            app.doctor_finding_rows
                .iter()
                .any(|(_, height)| *height > 3),
            "multi-line finding heights: {:?}",
            app.doctor_finding_rows
        );
        for _ in 0..5 {
            press(&mut app, crossterm::event::KeyCode::Char('j'));
            let _ = render_string(&mut app, 80, 24);
        }
        let (selected, scroll) = doctor(&app);
        assert_eq!(selected, 5);
        let (start, height) = app.doctor_finding_rows[5];
        assert!(
            start >= scroll && start + height <= scroll + metrics.height,
            "finding 5 block {start}+{height} off-screen at scroll {scroll} height {}",
            metrics.height
        );
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("sel 6/12"), "{rendered}");
        assert!(
            normalized_screen(&rendered).contains("finding 5"),
            "{rendered}"
        );

        press(&mut app, crossterm::event::KeyCode::End);
        let end = render_string(&mut app, 80, 24);
        let (selected, scroll) = doctor(&app);
        assert_eq!(selected, 11);
        let (start, height) = app.doctor_finding_rows[11];
        assert!(
            start >= scroll && start + height <= scroll + metrics.height,
            "last finding off-screen at scroll {scroll}"
        );
        assert_eq!(scroll as u16, app.doctor_max_scroll);
        assert!(normalized_screen(&end).contains("finding 11"), "{end}");

        press(&mut app, crossterm::event::KeyCode::Home);
        let home = render_string(&mut app, 80, 24);
        let (selected, scroll) = doctor(&app);
        assert_eq!(selected, 0);
        assert_eq!(scroll, 0);
        assert!(normalized_screen(&home).contains("finding 0"), "{home}");

        // PageDown keeps the selected finding inside the viewport.
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let _ = render_string(&mut app, 80, 24);
        let (selected, scroll) = doctor(&app);
        let (start, height) = app.doctor_finding_rows[selected];
        assert!(
            start >= scroll && start + height <= scroll + metrics.height,
            "selection {selected} block {start}+{height} off-screen after PageDown at {scroll}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_and_export_scroll_bounds_use_wrapped_rows() {
        let (root, mut app) = test_app("a6-transfer-scroll");
        app.screen = Screen::Import(crate::import_export::ImportState {
            path_input: crate::input::TextInput::new("in.json"),
            path: Some(PathBuf::from("in.json")),
            strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
            phase: crate::import_export::ImportPhase::Result,
            report: Some(data::ImportReportSummary {
                imported: (0..20).map(|index| format!("imported-{index}")).collect(),
                skipped: vec!["skipped-one".into()],
                unsupported: vec![],
                warnings: (0..25)
                    .map(|index| format!("warning {index} {}", "detail ".repeat(8)))
                    .collect(),
                strategy: aliasmgr_core::transfer::ConflictStrategy::Ask,
                path: PathBuf::from("in.json"),
                format: "JSON",
                overwrite_existing: Default::default(),
                file_fingerprint: Default::default(),
            }),
            error: None,
            busy: false,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
        });
        let _ = render_string(&mut app, 80, 24);
        let metrics = app.import_metrics;
        assert!(metrics.max_scroll > 0, "{metrics:?}");
        press(&mut app, crossterm::event::KeyCode::End);
        let scroll = match &app.screen {
            Screen::Import(state) => state.scroll,
            _ => panic!("import"),
        };
        assert_eq!(scroll, metrics.max_scroll);
        let end = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&end).contains("Import committed in one transaction"),
            "{end}"
        );
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(
            match &app.screen {
                Screen::Import(state) => state.scroll,
                _ => panic!("import"),
            },
            metrics.max_scroll
        );
        press(&mut app, crossterm::event::KeyCode::Home);
        press(&mut app, crossterm::event::KeyCode::PageDown);
        assert_eq!(
            match &app.screen {
                Screen::Import(state) => state.scroll,
                _ => panic!("import"),
            },
            metrics.height as u16
        );

        let long_path = root.join(format!("{}.json", "long-export-directory-".repeat(25)));
        app.screen = Screen::Export(crate::import_export::ExportState {
            path_input: crate::input::TextInput::new(""),
            path: Some(long_path.clone()),
            phase: crate::import_export::ExportPhase::Result,
            summary: Some(data::ExportSummary {
                count: 12,
                path: long_path,
                format: "JSON",
            }),
            error: None,
            busy: false,
            scroll: 0,
            height: 0,
            max_scroll: 0,
            lang: crate::i18n::Language::En,
        });
        let _ = render_string(&mut app, 80, 24);
        let metrics = app.export_metrics;
        assert!(metrics.max_scroll > 0, "{metrics:?}");
        press(&mut app, crossterm::event::KeyCode::End);
        let scroll = match &app.screen {
            Screen::Export(state) => state.scroll,
            _ => panic!("export"),
        };
        assert_eq!(scroll, metrics.max_scroll);
        let end = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&end).contains("Esc returns to the alias list"),
            "{end}"
        );
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(
            match &app.screen {
                Screen::Export(state) => state.scroll,
                _ => panic!("export"),
            },
            metrics.max_scroll
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_scrolls_at_80x24_keeping_selected_field_and_effects_reachable() {
        let (root, mut app) = test_app("a3-settings-scroll");
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        if let Screen::Settings(state) = &mut app.screen {
            state.config_dir = root.join("very-long-config-root-".repeat(8));
        }
        let initial = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&initial).contains("> runtime.default_shell"),
            "{initial}"
        );
        assert!(
            initial.contains("PgUp/PgDn scroll"),
            "Settings footer must advertise the PgUp/PgDn scroll keys at 80x24: {initial}"
        );
        assert_eq!(
            match &app.screen {
                Screen::Settings(state) => state.scroll,
                _ => panic!("settings"),
            },
            0
        );

        // End selects the last field and scrolls to the Effects block while
        // keeping that selected field inside the viewport.
        press(&mut app, crossterm::event::KeyCode::End);
        let bottom = render_string(&mut app, 80, 24);
        let bottom_norm = normalized_screen(&bottom);
        assert!(bottom_norm.contains("Effects"), "{bottom}");
        assert!(bottom_norm.contains("Shell integration panel"), "{bottom}");
        assert!(
            bottom_norm.contains("> shells.enabled"),
            "selected last field must stay visible at End: {bottom}"
        );
        let (selected, scroll) = match &app.screen {
            Screen::Settings(state) => (state.field, state.scroll),
            _ => panic!("settings"),
        };
        assert_eq!(selected, SettingsField::ShellIntegration);
        assert!(scroll > 0);

        press(&mut app, crossterm::event::KeyCode::Home);
        let top = render_string(&mut app, 80, 24);
        let top_norm = normalized_screen(&top);
        assert!(top_norm.contains("Config dir:"), "{top}");
        assert!(top_norm.contains("> runtime.default_shell"), "{top}");
        assert_eq!(
            match &app.screen {
                Screen::Settings(state) => state.scroll,
                _ => panic!("settings"),
            },
            0
        );

        // Up/Down navigate fields and the viewport follows the selection.
        press(&mut app, crossterm::event::KeyCode::Down);
        assert!(matches!(
            &app.screen,
            Screen::Settings(state) if state.field == SettingsField::Language
        ));
        press(&mut app, crossterm::event::KeyCode::Up);
        press(&mut app, crossterm::event::KeyCode::Up);
        assert!(matches!(
            &app.screen,
            Screen::Settings(state) if state.field == SettingsField::ShellIntegration
        ));
        let last = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&last).contains("> shells.enabled"),
            "{last}"
        );

        // A save failure inserts an error above the fields; the selected last
        // field must stay inside the viewport and the error stays reachable.
        if let Screen::Settings(state) = &mut app.screen {
            state.draft.rc_keep = "abc".into();
        }
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('s'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        assert!(
            matches!(&app.screen, Screen::Settings(state) if state.error.is_some()),
            "save must fail with a field error"
        );
        let with_error = render_string(&mut app, 80, 24);
        let with_error_norm = normalized_screen(&with_error);
        assert!(
            with_error_norm.contains("> shells.enabled"),
            "selected field must stay visible with an error: {with_error}"
        );
        let (selected, scroll, height) = match &app.screen {
            Screen::Settings(state) => (state.field, state.scroll as usize, state.height),
            _ => panic!("settings"),
        };
        assert_eq!(selected, SettingsField::ShellIntegration);
        let (start, end) = match &app.screen {
            Screen::Settings(state) => state.field_rows[state.selected_index()],
            _ => panic!("settings"),
        };
        assert!(
            start < scroll + height && end > scroll,
            "selected field rows {start}..{end} outside {scroll}..{}",
            scroll + height
        );
        press(&mut app, crossterm::event::KeyCode::Home);
        let error_top = render_string(&mut app, 80, 24);
        let error_top_norm = normalized_screen(&error_top);
        assert!(error_top_norm.contains("backups.rc_keep"), "{error_top}");
        assert!(
            error_top_norm.contains("non-negative integer"),
            "{error_top}"
        );

        // PageDown moves the viewport down by a page, reveals Effects and
        // keeps the selection on a visible field.
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let paged = render_string(&mut app, 80, 24);
        assert!(normalized_screen(&paged).contains("Effects"), "{paged}");
        let (selected, scroll, height) = match &app.screen {
            Screen::Settings(state) => (state.field, state.scroll as usize, state.height),
            _ => panic!("settings"),
        };
        let (start, end) = match &app.screen {
            Screen::Settings(state) => state.field_rows[state.selected_index()],
            _ => panic!("settings"),
        };
        assert!(
            start < scroll + height && end > scroll,
            "selected {selected:?} rows {start}..{end} outside {scroll}..{}",
            scroll + height
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a3-settings-scroll-zh");
        press(&mut zh_app, crossterm::event::KeyCode::Char('S'));
        let zh_top = render_string(&mut zh_app, 80, 24);
        assert!(
            normalized_screen(&zh_top).contains("> runtime.default_shell"),
            "{zh_top}"
        );
        press(&mut zh_app, crossterm::event::KeyCode::End);
        let zh_bottom = render_string(&mut zh_app, 80, 24);
        let zh_bottom_norm = normalized_screen(&zh_bottom);
        assert!(zh_bottom_norm.contains("作用"), "{zh_bottom}");
        assert!(
            zh_bottom_norm.contains("runtime.language 是共享语言模式"),
            "{zh_bottom}"
        );
        assert!(zh_bottom_norm.contains("> shells.enabled"), "{zh_bottom}");
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn editor_narrow_shows_live_validation_semantics_conflict_and_side_scroll() {
        let (root, mut app) = test_app("a4-editor-narrow");
        let _alias = seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let ok = render_string(&mut app, 80, 24);
        assert!(ok.contains("Draft checks"), "{ok}");
        assert!(
            ok.contains("Draft checks  PgUp/PgDn"),
            "Draft checks title must advertise scroll keys: {ok}"
        );
        assert!(
            ok.contains("PgUp/PgDn scroll"),
            "Editor footer must advertise the Draft checks scroll keys: {ok}"
        );
        assert!(
            ok.contains("[ok] core validate_alias accepts this draft"),
            "{ok}"
        );
        assert!(
            normalized_screen(&ok).contains("runs `executable` directly"),
            "target semantics must stay visible at 80x24: {ok}"
        );

        if let Screen::Editor(editor) = &mut app.screen {
            editor.draft.name = "bad name".into();
            editor.input = crate::input::TextInput::new("bad name");
            editor.conflict_revision = Some(9);
        }
        let invalid = render_string(&mut app, 80, 24);
        assert!(invalid.contains("Draft checks"), "{invalid}");
        assert!(
            normalized_screen(&invalid).contains("! Name:"),
            "live validation error must be visible at 80x24: {invalid}"
        );
        assert!(
            !normalized_screen(&invalid).contains("[ok] core validate_alias accepts"),
            "{invalid}"
        );
        assert!(
            normalized_screen(&invalid).contains("conflict: stored revision is now 9"),
            "conflict notice must be visible at 80x24: {invalid}"
        );

        // PageDown scrolls the Draft checks pane to the argv preview and notes.
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let scrolled = render_string(&mut app, 80, 24);
        let side_scroll = match &app.screen {
            Screen::Editor(editor) => editor.side_scroll,
            _ => panic!("editor"),
        };
        assert!(side_scroll > 0);
        let scrolled_text = normalized_screen(&scrolled);
        assert!(
            scrolled_text.contains("argv preview") || scrolled_text.contains("Ctrl+S writes"),
            "side pane scroll must reveal lower content: {scrolled}"
        );
        // Esc still returns to the editor's dirty-discard confirmation.
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(matches!(app.modal, Some(Modal::ConfirmDiscard)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a4-editor-narrow-zh");
        let _ = seed_tagged(&zh_app, "gs", &[]);
        zh_app.reload();
        press(&mut zh_app, crossterm::event::KeyCode::Char('e'));
        let zh = render_string(&mut zh_app, 80, 24);
        assert!(zh.contains("草稿检查"), "{zh}");
        assert!(zh.contains("[ok] 核心 validate_alias 已接受此草稿"), "{zh}");
        assert!(
            normalized_screen(&zh).contains("目标类型语义"),
            "zh target semantics must stay visible: {zh}"
        );
        assert!(
            normalized_screen(&zh).contains("直接运行 `executable`"),
            "{zh}"
        );
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn header_prioritizes_search_cursor_sync_selection_busy_and_external_at_80() {
        let (root, mut app) = test_app("a5-header");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        aliasmgr_core::sync::sync_config_dir(&root).unwrap();
        app.reload();
        let plain = render_string(&mut app, 80, 24);
        assert!(plain.contains("focus: list"), "{plain}");
        assert!(plain.contains("sync: up to date"), "{plain}");

        // Active search: query + cursor and sync stay visible; low-priority
        // trailing segments are dropped with an ellipsis instead of clipped.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "needle-query");
        let search = render_string(&mut app, 80, 24);
        assert!(search.contains("search: needle-query_"), "{search}");
        assert!(search.contains("sync: up to date"), "{search}");
        let header_line = search.lines().nth(1).unwrap_or("");
        assert!(text::display_width(header_line) <= 80, "{header_line}");
        assert!(
            header_line.contains('…'),
            "dropped fields need a cue: {header_line}"
        );

        // A long query keeps its tail and cursor visible next to sync.
        for character in "abcdefghijklmnopqrstuvwxyz0123456789".repeat(3).chars() {
            press(&mut app, crossterm::event::KeyCode::Char(character));
        }
        type_text(&mut app, "TAIL");
        let long = render_string(&mut app, 80, 24);
        assert!(normalized_screen(&long).contains("TAIL_"), "{long}");
        assert!(
            long.contains("sync: up to date") || long.contains("sync: needed"),
            "{long}"
        );
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Selection mode keeps `selected: N` and sync on the line.
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        let selection = render_string(&mut app, 80, 24);
        assert!(selection.contains("selected: 2"), "{selection}");
        assert!(selection.contains("sync: up to date"), "{selection}");

        // Busy and external-pending indicators remain visible alongside them.
        app.jobs.mark_running_for_test(crate::data::JobKind::Doctor);
        app.external_pending = true;
        let status = render_string(&mut app, 80, 24);
        let line = status.lines().nth(1).unwrap_or("");
        assert!(text::display_width(line) <= 80, "{line}");
        assert!(
            status.contains("busy: running doctor") || status.contains("external change seen"),
            "{status}"
        );
        assert!(status.contains("selected: 2"), "{status}");
        assert!(
            status
                .lines()
                .nth(1)
                .unwrap_or("")
                .contains("sync: up to date"),
            "{status}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a5-header-zh");
        seed(&zh_app, "alpha", "tool");
        zh_app.reload();
        press(&mut zh_app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut zh_app, "查询");
        let zh = render_string(&mut zh_app, 80, 24);
        assert!(zh.contains("搜索：查询_"), "{zh}");
        assert!(zh.contains("同步："), "{zh}");
        let zh_line = zh.lines().nth(1).unwrap_or("");
        assert!(text::display_width(zh_line) <= 80, "{zh_line}");
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn detail_focus_footer_shows_detail_keys_and_help_cue_at_80() {
        let (root, mut app) = test_app("a8-detail-footer");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();
        let list = render_string(&mut app, 80, 24);
        assert!(list.contains("Up/Down move"), "{list}");
        assert!(list.contains("? help/more"), "{list}");
        assert!(list.contains("! msg"), "{list}");
        assert!(list.contains("d delete (!)"), "{list}");

        press(&mut app, crossterm::event::KeyCode::Tab);
        let detail = render_string(&mut app, 80, 24);
        assert!(detail.contains("j/k scroll"), "{detail}");
        assert!(detail.contains("PgUp/PgDn page"), "{detail}");
        assert!(detail.contains("Home/End ends"), "{detail}");
        assert!(detail.contains("Esc/Tab back"), "{detail}");
        assert!(detail.contains("? help/more"), "{detail}");
        assert!(detail.contains("! msg"), "{detail}");
        assert!(detail.contains("q quit"), "{detail}");
        assert!(!detail.contains("Up/Down move"), "{detail}");
        assert!(!detail.contains("n new"), "{detail}");

        press(&mut app, crossterm::event::KeyCode::Tab);
        let back = render_string(&mut app, 80, 24);
        assert!(back.contains("Up/Down move"), "{back}");
        assert!(!back.contains("j/k scroll"), "{back}");

        // Wide two-pane layout: list focus shows list keys, Enter switches to
        // detail keys, Esc returns.
        let _ = render_string(&mut app, 120, 40);
        press(&mut app, crossterm::event::KeyCode::Enter);
        let wide_detail = render_string(&mut app, 120, 40);
        assert_eq!(app.focus, Focus::Detail);
        assert!(wide_detail.contains("j/k scroll"), "{wide_detail}");
        assert!(wide_detail.contains("Esc/Tab back"), "{wide_detail}");
        press(&mut app, crossterm::event::KeyCode::Esc);
        let wide_list = render_string(&mut app, 120, 40);
        assert_eq!(app.focus, Focus::List);
        assert!(wide_list.contains("Up/Down move"), "{wide_list}");
        assert!(!wide_list.contains("Esc/Tab back"), "{wide_list}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn long_warning_and_error_use_two_footer_lines_and_message_history_modal() {
        let (root, mut app) = test_app("a7-status-long");
        app.theme = Theme::mono();
        seed(&app, "gs", "tool");
        app.reload();
        let first_error = "auto-sync after save finished with failures; the database save is committed and safe; press s to retry";
        app.set_status(StatusKind::Error, first_error);
        let rendered = render_string(&mut app, 80, 24);
        let footer = rendered.lines().rev().take(2).collect::<Vec<_>>().join(" ");
        let footer_norm = normalized_screen(&footer);
        assert!(footer_norm.contains("[error]"), "{rendered}");
        assert!(footer_norm.contains("press s to retry"), "{rendered}");
        assert_eq!(rendered.lines().count(), 24);
        // The taller error footer shrinks the body by one row but must not
        // trip the too-small body guard at the supported 80x24 size.
        assert!(!rendered.contains("Terminal too small"), "{rendered}");
        assert!(rendered.contains("Aliases (1)"), "{rendered}");

        // A very long error still keeps its whole text retrievable via `!`.
        let huge = format!(
            "sync failed while writing generated files: {}; press s to retry",
            "details ".repeat(30)
        );
        app.set_status(StatusKind::Error, &huge);
        let long_frame = render_string(&mut app, 80, 24);
        assert!(
            long_frame.contains("sync failed while writing"),
            "{long_frame}"
        );
        press(&mut app, crossterm::event::KeyCode::Char('!'));
        assert!(matches!(app.modal, Some(Modal::Message { .. })));
        let modal = render_string(&mut app, 80, 24);
        let modal_text = normalized_screen(&modal);
        assert!(modal_text.contains("Messages"), "{modal}");
        assert!(modal_text.contains("press s to retry"), "{modal}");
        assert!(modal_text.contains("sync failed while writing"), "{modal}");
        // Earlier errors remain in the history list.
        assert!(
            modal_text.contains("auto-sync after save finished"),
            "{modal}"
        );
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(app.modal.is_none());

        // `m` opens the same view; plain chars in a text field are not stolen.
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        press(&mut app, crossterm::event::KeyCode::Tab); // Target type
        press(&mut app, crossterm::event::KeyCode::Tab); // Executable text field
        press(&mut app, crossterm::event::KeyCode::Char('!'));
        press(&mut app, crossterm::event::KeyCode::Char('m'));
        assert!(app.modal.is_none(), "text fields keep ! and m as input");
        if let Screen::Editor(editor) = &app.screen {
            assert!(
                editor.input.value().contains("!m"),
                "{}",
                editor.input.value()
            );
        }
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('y'));
        assert!(matches!(app.screen, Screen::Browse));
        press(&mut app, crossterm::event::KeyCode::Char('m'));
        assert!(matches!(app.modal, Some(Modal::Message { .. })));
        press(&mut app, crossterm::event::KeyCode::Esc);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ascii_rendering_folds_typographic_dashes_across_screens() {
        let _home = crate::test_support::HomeGuard::new("ascii-fold");
        let (root, mut app) = test_app("a9-ascii-fold");
        app.theme = Theme::ascii_only();
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('U'));
        let uninstall = normalized_screen(&render_string(&mut app, 120, 40));
        assert!(uninstall.contains("Uninstall - choose mode"), "{uninstall}");
        press(&mut app, crossterm::event::KeyCode::Esc);
        let browse = render_string(&mut app, 80, 24);
        // Help and the main screen in ASCII mode never emit em/en dashes.
        press(&mut app, crossterm::event::KeyCode::Char('?'));
        let help = render_string(&mut app, 80, 24);
        for text in [&browse, &help] {
            assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a9-ascii-fold-zh");
        zh_app.theme = Theme::ascii_only();
        press(&mut zh_app, crossterm::event::KeyCode::Char('U'));
        let zh = render_string(&mut zh_app, 120, 40);
        let zh_norm = normalized_screen(&zh);
        assert!(zh_norm.contains("卸载 - 选择模式"), "{zh_norm}");
        assert!(!zh.contains('\u{2014}') && !zh.contains('\u{2013}'), "{zh}");
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn ctrl_word_and_line_editing_works_in_filter_editor_settings_and_rename() {
        let ctrl = |code: crossterm::event::KeyCode| {
            crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::CONTROL)
        };
        let (root, mut app) = test_app("a10-integration");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();

        // Browser filter: Ctrl+W deletes the previous word (CJK included),
        // Ctrl+U clears to start, Ctrl+E/A/K move/delete in a mixed string.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "hello 世界");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        assert_eq!(app.filter.input.value(), "hello ");
        type_text(&mut app, "abc def");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        assert_eq!(app.filter.input.value(), "hello abc ");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('a')));
        assert_eq!(app.filter.input.cursor(), 0);
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('k')));
        assert_eq!(app.filter.input.value(), "");
        type_text(&mut app, "x y");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('e')));
        assert_eq!(app.filter.input.cursor(), 3);
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('u')));
        assert_eq!(app.filter.input.value(), "");
        type_text(&mut app, "ab 中文 cd");
        app.handle_key(ctrl(crossterm::event::KeyCode::Home));
        assert_eq!(app.filter.input.cursor(), 0);
        app.handle_key(ctrl(crossterm::event::KeyCode::End));
        assert_eq!(app.filter.input.cursor(), 8);
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Ctrl+S/C in the filter are not swallowed as edits or globals.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "ab");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('s')));
        assert_eq!(app.filter.input.value(), "ab");
        assert!(!app.should_quit);
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Rename modal: Ctrl+U clears, typing works, Esc cancels.
        press(&mut app, crossterm::event::KeyCode::Char('r'));
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('u')));
        if let Some(Modal::Rename { input, .. }) = &app.modal {
            assert_eq!(input.value(), "");
        } else {
            panic!("rename modal");
        }
        type_text(&mut app, "new name");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        if let Some(Modal::Rename { input, .. }) = &app.modal {
            assert_eq!(input.value(), "new ");
        } else {
            panic!("rename modal");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Editor text field: Ctrl+A/E/W/U/K work; Ctrl+S still saves.
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.field = crate::model::Field::Name;
            editor.input = crate::input::TextInput::new("alpha");
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('a')));
        type_text(&mut app, "pre-");
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "pre-alpha");
            assert_eq!(editor.input.cursor(), 4);
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('k')));
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "pre-");
        }
        type_text(&mut app, "alpha");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "");
        }
        type_text(&mut app, "alpha beta");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "alpha ");
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('u')));
        if let Screen::Editor(editor) = &app.screen {
            assert_eq!(editor.input.value(), "");
        }
        type_text(&mut app, "alpha");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('s')));
        wait_for_jobs(&mut app);
        // Ctrl+S saved the unchanged draft and returned to Browse.
        assert!(matches!(app.screen, Screen::Browse));

        // Import path input: the same word/line editing keys work there.
        press(&mut app, crossterm::event::KeyCode::Char('I'));
        type_text(&mut app, "my file.json");
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        if let Screen::Import(state) = &app.screen {
            assert_eq!(state.path_input.value(), "my ");
        } else {
            panic!("import input");
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('a')));
        type_text(&mut app, "pre-");
        if let Screen::Import(state) = &app.screen {
            assert_eq!(state.path_input.value(), "pre-my ");
            assert_eq!(state.path_input.cursor(), 4);
        } else {
            panic!("import input");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(matches!(app.screen, Screen::Browse));

        // Settings text field: Ctrl+W/U/A/E edit the numeric text input.
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        if let Screen::Settings(state) = &mut app.screen {
            state.set_field(SettingsField::RcKeep);
            state.input = crate::input::TextInput::new("12 34");
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('w')));
        if let Screen::Settings(state) = &app.screen {
            assert_eq!(state.input.value(), "12 ");
            assert_eq!(state.draft.rc_keep, "12 ");
        }
        app.handle_key(ctrl(crossterm::event::KeyCode::Char('u')));
        if let Screen::Settings(state) = &app.screen {
            assert_eq!(state.input.value(), "");
        }
        press(&mut app, crossterm::event::KeyCode::Esc);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wrapped_rows_matches_ratatui_paragraph_line_count_for_graphemes_and_whitespace() {
        let family = "👨‍👩‍👧‍👦";
        let samples = [
            format!("Description: {}", family.repeat(100)),
            family.repeat(20),
            "     x".to_string(),
            "x     ".to_string(),
            "a\u{00A0}\u{00A0}b".to_string(),
            "x".repeat(200),
            "中文 中文 中文".to_string(),
            "one two three four".to_string(),
            String::new(),
        ];
        for sample in samples {
            for width in [4usize, 6, 10, 20, 78] {
                let line = Line::from(sample.clone());
                let expected = Paragraph::new(Text::from(vec![line.clone()]))
                    .wrap(Wrap { trim: false })
                    .line_count(width as u16);
                assert_eq!(
                    super::wrapped_rows(std::slice::from_ref(&line), width),
                    expected,
                    "wrapped_rows sample {sample:?} width {width}"
                );
                assert_eq!(
                    super::wrapped_text_rows(&sample, width),
                    expected.max(1),
                    "wrapped_text_rows sample {sample:?} width {width}"
                );
            }
        }
        // Grapheme clusters count once (the old char/word estimate pushed 20
        // family emoji far past one row), matching ratatui's WordWrapper.
        assert_eq!(wrapped_text_rows(&family.repeat(20), 78), 1);
        assert!(
            wrapped_text_rows(&format!("Description: {}", family.repeat(100)), 78) <= 4,
            "ZWJ emoji must not be counted per scalar"
        );
        assert_eq!(wrapped_rows(&[], 10), 0);
    }

    #[test]
    fn message_modal_scrolls_recent_history_and_huge_errors() {
        let (root, mut app) = test_app("a7-modal-scroll");
        seed(&app, "gs", "tool");
        app.reload();
        for index in 0..8 {
            let text = format!(
                "error-{index} START-{index} {} END-{index}",
                "detail ".repeat(25 + index * 2)
            );
            app.set_status(StatusKind::Error, text);
        }
        press(&mut app, crossterm::event::KeyCode::Char('!'));
        let modal_scroll = |app: &App| match &app.modal {
            Some(Modal::Message { scroll, .. }) => *scroll,
            _ => panic!("message modal"),
        };
        let first = render_string(&mut app, 80, 24);
        let first_norm = normalized_screen(&first);
        assert!(first.contains("Messages"), "{first}");
        assert!(first_norm.contains("END-7"), "{first}");
        assert!(first.contains("j/k scroll"), "{first}");
        assert!(first.contains("PgUp/PgDn page"), "{first}");
        assert!(first.contains("Home/End ends"), "{first}");
        assert!(first.contains("Esc/Enter close"), "{first}");
        let (max, page) = (app.message_max_scroll, app.message_page);
        assert!(
            max > 0,
            "history must overflow 80x24: max {max} page {page}"
        );

        press(&mut app, crossterm::event::KeyCode::PageDown);
        assert_eq!(modal_scroll(&app), page.min(max));
        press(&mut app, crossterm::event::KeyCode::End);
        let end = render_string(&mut app, 80, 24);
        assert_eq!(modal_scroll(&app), max);
        let end_norm = normalized_screen(&end);
        assert!(
            end_norm.contains("error-0") || end_norm.contains("END-0"),
            "oldest history reachable at End: {end}"
        );
        assert!(end.contains("Esc/Enter close"), "{end}");
        press(&mut app, crossterm::event::KeyCode::Char('j'));
        assert_eq!(modal_scroll(&app), max);
        press(&mut app, crossterm::event::KeyCode::Home);
        assert_eq!(modal_scroll(&app), 0);
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert!(app.modal.is_none());

        // A single error longer than the popup scrolls to its tail.
        app.status_history.clear();
        let huge = format!("HUGE-START {} HUGE-END", "body ".repeat(400));
        app.set_status(StatusKind::Error, huge);
        press(&mut app, crossterm::event::KeyCode::Char('!'));
        let _ = render_string(&mut app, 80, 24);
        let max = app.message_max_scroll;
        assert!(max > 0, "huge message must scroll: {max}");
        let top = render_string(&mut app, 80, 24);
        let top_norm = normalized_screen(&top);
        assert!(top_norm.contains("HUGE-START"), "{top}");
        assert!(!top_norm.contains("HUGE-END"), "{top}");
        press(&mut app, crossterm::event::KeyCode::End);
        let bottom = render_string(&mut app, 80, 24);
        assert!(modal_scroll(&app) == max);
        let bottom_norm = normalized_screen(&bottom);
        assert!(bottom_norm.contains("HUGE-END"), "{bottom}");
        assert!(bottom.contains("Esc/Enter close"), "{bottom}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_side_scroll_reveals_new_validation_error_and_conflict() {
        let (root, mut app) = test_app("a4-side-status");
        let _alias = seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let _ = render_string(&mut app, 80, 24);
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let _ = render_string(&mut app, 80, 24);
        let side_scroll = |app: &App| match &app.screen {
            Screen::Editor(editor) => editor.side_scroll,
            _ => panic!("editor"),
        };
        assert!(side_scroll(&app) > 0);

        // Changing the draft into an invalid name must reveal the validation
        // error at the top of Draft checks even while scrolled to argv preview.
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('a'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        type_text(&mut app, "bad name");
        let rendered = render_string(&mut app, 80, 24);
        let norm = normalized_screen(&rendered);
        assert_eq!(
            side_scroll(&app),
            0,
            "new validation error must re-reveal Draft checks: {rendered}"
        );
        assert!(norm.contains("! Name:"), "{rendered}");
        assert!(
            !norm.contains("[ok] core validate_alias accepts"),
            "{rendered}"
        );

        // Plain scrolling after the error keeps the user's position.
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let _ = render_string(&mut app, 80, 24);
        let scrolled = side_scroll(&app);
        assert!(scrolled > 0);
        let again = render_string(&mut app, 80, 24);
        assert_eq!(side_scroll(&app), scrolled, "{again}");

        // A newly-appearing conflict notice also re-reveals the top.
        if let Screen::Editor(editor) = &mut app.screen {
            editor.conflict_revision = Some(4);
        }
        let with_conflict = render_string(&mut app, 80, 24);
        assert_eq!(side_scroll(&app), 0, "{with_conflict}");
        let norm = normalized_screen(&with_conflict);
        assert!(
            norm.contains("conflict: stored revision is now 4"),
            "{with_conflict}"
        );
        assert!(norm.contains("! Name:"), "{with_conflict}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wide_detail_resize_to_narrow_reconciles_focus_before_footer_height() {
        let (root, mut app) = test_app("a1-resize-footer");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();
        let _ = render_string(&mut app, 120, 40);
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert_eq!(app.focus, Focus::Detail);
        let _ = render_string(&mut app, 120, 40);
        app.on_resize();
        let resized = render_string(&mut app, 100, 30);
        assert!(!app.wide_layout);
        assert_eq!(app.focus, Focus::List);
        assert_eq!(resized.lines().count(), 30);
        assert!(resized.contains("Aliases (2)"), "{resized}");
        for token in [
            "Up/Down move",
            "Space on/off",
            "s sync",
            "? help/more",
            "! msg",
            "q quit",
        ] {
            assert!(
                resized.contains(token),
                "missing {token} on first frame after resize:\n{resized}"
            );
        }
        assert!(resized.contains("Ready. Press ? for help."), "{resized}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn header_search_window_follows_cursor_for_long_and_wide_queries() {
        let (root, mut app) = test_app("a5-search-window");
        seed(&app, "alpha", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, &format!("{}TAIL", "q".repeat(90)));
        let end = render_string(&mut app, 80, 24);
        let line = end.lines().nth(1).unwrap_or("");
        assert!(text::display_width(line) <= 80, "{line}");
        assert!(normalized_screen(line).contains("TAIL_"), "{line}");

        // Ctrl+A moves the real cursor to the start; typing must show HEAD_
        // at the cursor and keep the tail off-screen.
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('a'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        type_text(&mut app, "HEAD");
        let start = render_string(&mut app, 80, 24);
        let line = start.lines().nth(1).unwrap_or("");
        assert!(normalized_screen(line).contains("HEAD_"), "{line}");
        assert!(!line.contains("TAIL_"), "{line}");
        assert!(line.contains('…'), "{line}");
        assert!(text::display_width(line) <= 80, "{line}");

        // Cursor in the middle: ellipses on both sides, cursor char at the
        // real cursor position.
        app.filter.input = crate::input::TextInput::new(format!(
            "START{}CURSOR{}END",
            "x".repeat(80),
            "y".repeat(80)
        ));
        for _ in 0..83 {
            app.filter.input.left();
        }
        let mid = render_string(&mut app, 80, 24);
        let line = mid.lines().nth(1).unwrap_or("");
        assert!(line.contains("CURSOR_"), "{line}");
        assert!(!line.contains("START"), "{line}");
        assert!(
            !line.contains("END\n") && !line.contains("END  |"),
            "{line}"
        );
        assert!(line.matches('…').count() >= 2, "{line}");
        assert!(text::display_width(line) <= 80, "{line}");

        // Wide characters stay on grapheme boundaries and keep the width.
        app.filter.input =
            crate::input::TextInput::new(format!("{}光标{}", "宽".repeat(50), "文".repeat(50)));
        for _ in 0..50 {
            app.filter.input.left();
        }
        let wide = render_string(&mut app, 80, 24);
        let line = wide.lines().nth(1).unwrap_or("");
        assert!(line.contains("光标_"), "{line}");
        assert!(text::display_width(line) <= 80, "{line}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn help_and_footer_document_message_history_and_scroll_keys_in_both_languages() {
        let en = crate::app::help_lines_in(crate::i18n::Language::En).join("\n");
        for token in [
            "detail focus: Esc/Tab/Enter back",
            "j/k PgUp/PgDn Home/End (g/G) scroll",
            "Draft checks: validation/conflicts first",
            "! or m opens full recent warning/error messages",
            "S: Tab/Up/Down field",
            "PgUp/PgDn/Home/End scroll",
            "Import preview/results scroll: j/k PgUp/PgDn Home/End/g/G",
            "Sync results: j/k PgUp/PgDn Home/End/g/G scroll",
            "Ctrl+Home/End",
            "Ctrl+C follows the quit ladder on every screen",
            "q does the same only on screens whose footer/help binds q to quit",
            "non-text editor fields",
            "text inputs keep ? as a character",
        ] {
            assert!(en.contains(token), "missing en help `{token}`:\n{en}");
        }
        let zh = crate::app::help_lines_in(crate::i18n::Language::Zh).join("\n");
        for token in [
            "详情焦点：Esc/Tab/Enter 返回",
            "草稿检查：校验/冲突置顶",
            "! 或 m 打开最近警告/错误的完整消息",
            "PgUp/PgDn/Home/End 滚动",
            "Ctrl+Home/End",
            "Ctrl+C 在所有界面按退出阶梯处理",
            "q 仅在键栏/帮助声明 q=退出的界面执行同样流程",
            "编辑器非文本字段",
            "文本输入中 ? 仍作为字符输入",
        ] {
            assert!(zh.contains(token), "missing zh help `{token}`:\n{zh}");
        }

        let (root, mut app) = test_app("a7-help-footer");
        seed(&app, "gs", "tool");
        app.reload();
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("! msg"), "{rendered}");
        assert!(rendered.contains("? help/more"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("a7-help-footer-zh");
        seed(&zh_app, "gs", "tool");
        zh_app.reload();
        let zh_rendered = render_string(&mut zh_app, 80, 24);
        assert!(zh_rendered.contains("! 消息"), "{zh_rendered}");
        assert!(zh_rendered.contains("? 帮助/更多"), "{zh_rendered}");
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn status_message_shortcuts_are_not_stolen_by_inputs_modals_or_selection() {
        let (root, mut app) = test_app("a7-shortcut-guard");
        seed(&app, "alpha", "tool");
        seed(&app, "beta", "tool");
        app.reload();

        // Filter input.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "!m");
        assert!(app.modal.is_none());
        assert_eq!(app.filter.input.value(), "!m");
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Selection mode does not hijack !/m into a modal.
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char('!'));
        press(&mut app, crossterm::event::KeyCode::Char('m'));
        assert!(app.selection_mode);
        assert!(app.modal.is_none());
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Rename modal keeps !/m as text.
        press(&mut app, crossterm::event::KeyCode::Char('r'));
        type_text(&mut app, "!m");
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert!(input.value().ends_with("!m")),
            other => panic!("expected rename modal, got {other:?}"),
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Bulk tag modal keeps !/m as text.
        press(&mut app, crossterm::event::KeyCode::Char('v'));
        press(&mut app, crossterm::event::KeyCode::Char(' '));
        press(&mut app, crossterm::event::KeyCode::Char('t'));
        type_text(&mut app, "!m");
        match &app.modal {
            Some(Modal::BulkTag { input, .. }) => assert_eq!(input.value(), "!m"),
            other => panic!("expected bulk tag modal, got {other:?}"),
        }
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Import and export path inputs.
        press(&mut app, crossterm::event::KeyCode::Char('I'));
        type_text(&mut app, "!m");
        match &app.screen {
            Screen::Import(state) => assert_eq!(state.path_input.value(), "!m"),
            _ => panic!("import screen"),
        }
        assert!(app.modal.is_none());
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('X'));
        type_text(&mut app, "!m");
        match &app.screen {
            Screen::Export(state) => assert_eq!(state.path_input.value(), "!m"),
            _ => panic!("export screen"),
        }
        assert!(app.modal.is_none());
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Settings text field.
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        if let Screen::Settings(state) = &mut app.screen {
            state.set_field(SettingsField::RcKeep);
        }
        type_text(&mut app, "!m");
        match &app.screen {
            Screen::Settings(state) => {
                assert!(state.input.value().ends_with("!m"));
                assert!(state.draft.rc_keep.ends_with("!m"));
            }
            _ => panic!("settings screen"),
        }
        assert!(app.modal.is_none());
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('y'));
        assert!(matches!(app.screen, Screen::Browse));

        // Shell setup path input.
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::Settings,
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
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        type_text(&mut app, "!m");
        assert!(app.modal.is_none());
        let rendered = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&rendered).contains("!m"),
            "path input must receive ! and m: {rendered}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    fn setup_rows_for_test() -> Vec<aliasmgr_core::detection::ShellInstallation> {
        vec![
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::Bash,
                executable: None,
                detected: false,
                source: aliasmgr_core::detection::ShellDetectionSource::NotFound,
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
        ]
    }

    #[test]
    fn embedded_shell_setup_footer_tracks_sub_modes_at_80x24() {
        let (root, mut app) = test_app("setup-modes");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        app.screen = Screen::ShellSetup(Box::new(setup));

        let list = render_string(&mut app, 80, 24);
        for label in ["Bash", "Zsh", "PowerShell 5.1", "PowerShell 7"] {
            assert!(list.contains(label), "missing {label}: {list}");
        }
        assert!(list.contains("[1/4]"), "{list}");
        assert!(list.contains("Enter preview/apply"), "{list}");
        assert!(list.contains("e paths"), "{list}");
        assert!(list.contains("c defaults"), "{list}");
        assert_eq!(list.matches("Enter preview/apply").count(), 1, "{list}");
        assert!(!list.contains("╭Keys"), "{list}");
        assert!(!list.contains("╭Status"), "{list}");
        assert!(list.contains("Detecting shells"), "{list}");

        // PathInput: footer switches to the text-entry keys and the prompt is
        // shown in the single global status line.
        press_key(&mut app, crossterm::event::KeyCode::Char('e'));
        let path = render_string(&mut app, 80, 24);
        assert!(path.contains("switch field"), "{path}");
        assert!(path.contains("next/confirm"), "{path}");
        assert!(path.contains("Esc cancel"), "{path}");
        assert!(!path.contains("e paths"), "{path}");
        assert!(!path.contains("c defaults"), "{path}");
        assert!(path.contains("Enter an absolute executable path"), "{path}");
        assert!(
            !path.contains("Tab switches fields"),
            "embedded PathInput body must not duplicate the footer key sentence: {path}"
        );

        // Needs-path choice mode.
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.set_needs_path_choice_for_test(ShellKind::Bash);
        }
        let choice = render_string(&mut app, 80, 24);
        assert!(choice.contains("1 install instructions"), "{choice}");
        assert!(choice.contains("2 enter paths"), "{choice}");
        assert!(choice.contains("3/Esc cancel"), "{choice}");

        // Confirm mode.
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.set_confirm_mode_for_test();
        }
        let confirm = render_string(&mut app, 80, 24);
        assert!(confirm.contains("y apply"), "{confirm}");
        assert!(confirm.contains("n/Esc cancel"), "{confirm}");
        assert!(!confirm.contains("e paths"), "{confirm}");
        assert_eq!(
            confirm.matches("Up/Down scroll").count(),
            1,
            "embedded Confirm must show scroll keys only in the footer: {confirm}"
        );
        assert!(
            !confirm.contains("apply this exact set"),
            "embedded Confirm body must not duplicate keys: {confirm}"
        );

        // Result mode returns to the caller.
        if let Screen::ShellSetup(state) = &mut app.screen {
            state.set_result_mode_for_test();
        }
        let result = render_string(&mut app, 80, 24);
        assert!(result.contains("Enter/Esc continue"), "{result}");
        assert_eq!(
            result.matches("Enter an absolute executable path").count(),
            1,
            "embedded Result summary must appear once (footer only): {result}"
        );
        assert!(
            !result.contains("╭Status") && !result.contains("╭Keys"),
            "{result}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_shell_setup_wsl_status_and_zh_mode_footer_are_localized() {
        let (root, mut app) = test_app("setup-wsl-status");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(vec![aliasmgr_core::detection::ShellInstallation {
            kind: ShellKind::Bash,
            executable: Some(PathBuf::from(r"C:\Windows\System32\bash.exe")),
            detected: true,
            source: aliasmgr_core::detection::ShellDetectionSource::Wsl,
            version: None,
            wsl: true,
        }]);
        app.screen = Screen::ShellSetup(Box::new(setup));
        press_key(&mut app, crossterm::event::KeyCode::Enter);
        assert!(matches!(
            &app.screen,
            Screen::ShellSetup(state) if state.accepts_text_input()
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("WSL launcher detected"), "{rendered}");
        assert!(
            rendered.contains("run doctor inside the") && rendered.contains("distribution."),
            "long setup status is clipped at 80x24: {rendered}"
        );
        assert!(rendered.contains("switch field"), "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("setup-zh-modes");
        let paths = aliasmgr_core::config::AppPaths {
            root: zh_root.clone(),
        };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        zh_app.screen = Screen::ShellSetup(Box::new(setup));
        let list = render_string(&mut zh_app, 80, 24);
        for label in ["Bash", "Zsh", "PowerShell 5.1", "PowerShell 7"] {
            assert!(list.contains(label), "missing {label}: {list}");
        }
        assert_eq!(list.matches("Enter 预览/应用").count(), 1, "{list}");
        assert!(list.contains("[1/4]"), "{list}");
        assert!(
            !list.contains("╭Keys") && !list.contains("╭Status"),
            "{list}"
        );
        if let Screen::ShellSetup(state) = &mut zh_app.screen {
            state.set_needs_path_choice_for_test(ShellKind::Bash);
        }
        let choice = render_string(&mut zh_app, 80, 24);
        assert!(choice.contains("1 安装说明"), "{choice}");
        assert!(choice.contains("2 输入路径"), "{choice}");
        assert!(choice.contains("3/Esc 取消"), "{choice}");
        if let Screen::ShellSetup(state) = &mut zh_app.screen {
            state.set_confirm_mode_for_test();
        }
        let confirm = render_string(&mut zh_app, 80, 24);
        assert!(confirm.contains("y 应用"), "{confirm}");
        assert!(confirm.contains("n/Esc 取消"), "{confirm}");
        assert!(!confirm.contains("e 路径"), "{confirm}");
        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn conflict_modal_at_80x24_pins_options_and_scrolls_wrapped_diff() {
        let (root, mut app) = test_app("conflict-80x24");
        let base = AliasRecord {
            name: "gs".into(),
            description: "base description".into(),
            executable: "git".into(),
            fixed_args: vec!["status".into()],
            shells: vec![ShellKind::Bash],
            tags: vec!["git".into()],
            ..Default::default()
        };
        let mut current = base.clone();
        current.name = "gs-renamed-externally-with-a-very-long-name".into();
        current.description =
            "an external description long enough to wrap across several rows in the conflict diff"
                .into();
        current.target_type = aliasmgr_core::model::TargetType::PythonScript;
        current.executable = "python".into();
        current.fixed_args = vec!["-m".into(), "module".into(), "with".into(), "args".into()];
        current.pass_args = true;
        current.working_directory = Some("/tmp/external-working-directory".into());
        current
            .environment
            .insert("TOKEN".into(), "secret-value".into());
        current.shells = vec![ShellKind::Bash, ShellKind::Zsh];
        current.tags = vec!["external".into(), "a-very-long-external-tag".into()];
        current.path_mode = aliasmgr_core::model::PathMode::RelativeToWorkingDirectory;
        current.restriction = Some(aliasmgr_core::model::PathRestriction {
            mode: aliasmgr_core::model::RestrictionMode::Whitelist,
            paths: vec!["/tmp".into()],
        });
        current.enabled = false;
        current.revision = base.revision + 1;
        app.modal = Some(Modal::Conflict {
            base: Box::new(base),
            current: Box::new(current),
        });
        app.dirty = true;
        let rendered = render_string(&mut app, 80, 24);
        for expected in [
            "Record changed elsewhere",
            "reload latest (discards draft)",
            "discard draft and go back",
            "overwrite with this draft (explicit)",
            "keep editing without saving",
            "r reload latest",
            "d discard draft",
            "o overwrite (explicit)",
            "Esc keep editing",
        ] {
            assert!(
                rendered.contains(expected),
                "missing {expected}: {rendered}"
            );
        }
        assert!(!rendered.contains("secret-value"), "{rendered}");
        assert!(
            rendered.lines().last().unwrap().contains("[info]"),
            "modal must not cover the footer: {rendered}"
        );
        assert!(
            app.modal_max_scroll > 0,
            "13 differing fields must wrap beyond the viewport: {rendered}"
        );
        press_key(&mut app, crossterm::event::KeyCode::End);
        assert_eq!(app.modal_scroll, app.modal_max_scroll);
        let scrolled = render_string(&mut app, 80, 24);
        for expected in [
            "discard draft and go back",
            "overwrite with this draft (explicit)",
            "keep editing without saving",
            "Esc keep editing",
        ] {
            assert!(
                scrolled.contains(expected),
                "pinned option {expected} scrolled away: {scrolled}"
            );
        }
        assert!(
            scrolled.lines().last().unwrap().contains("[info]"),
            "scrolled modal must not cover the footer: {scrolled}"
        );
        // Unknown keys keep the modal open and explain the available keys.
        press_key(&mut app, crossterm::event::KeyCode::Char('z'));
        assert!(matches!(app.modal, Some(Modal::Conflict { .. })));
        assert!(
            app.status.text.contains("Choose r reload"),
            "{}",
            app.status.text
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn long_confirm_bulk_and_rename_modals_wrap_and_scroll_above_the_footer() {
        let (root, mut app) = test_app("long-modals");
        let long_name = "very-long-alias-name-".repeat(30);
        let alias = AliasRecord {
            name: long_name.clone(),
            executable: "tool".into(),
            description: "description ".repeat(20),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        app.modal = Some(Modal::ConfirmDelete {
            alias: Box::new(alias.clone()),
        });
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("y confirm delete (!)"), "{rendered}");
        assert!(
            rendered.lines().last().unwrap().contains("Ready"),
            "{rendered}"
        );
        assert!(app.modal_max_scroll > 0, "{rendered}");
        press_key(&mut app, crossterm::event::KeyCode::PageDown);
        assert!(app.modal_scroll > 0, "{rendered}");

        app.modal = Some(Modal::ConfirmBulkDelete {
            aliases: (0..6)
                .map(|index| {
                    let mut record = alias.clone();
                    record.name = format!("{index}-{long_name}");
                    record
                })
                .collect(),
        });
        app.modal_scroll = 0;
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("y confirm delete (!)"), "{rendered}");
        assert!(
            rendered.lines().last().unwrap().contains("Ready"),
            "{rendered}"
        );
        assert!(app.modal_max_scroll > 0, "{rendered}");

        app.modal = Some(Modal::Rename {
            input: crate::input::TextInput::new("renamed-with-a-very-long-name"),
            alias: Box::new(alias),
            error: Some("a long validation error ".repeat(60)),
        });
        app.modal_scroll = 0;
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("Enter rename"), "{rendered}");
        assert!(rendered.contains("New name:"), "{rendered}");
        assert!(
            rendered.lines().last().unwrap().contains("Ready"),
            "{rendered}"
        );
        assert!(app.modal_max_scroll > 0, "{rendered}");
        press_key(&mut app, crossterm::event::KeyCode::PageDown);
        assert!(app.modal_scroll > 0, "{rendered}");
        // Text entry still goes to the input, not to modal scroll keys.
        press_key(&mut app, crossterm::event::KeyCode::Char('j'));
        if let Some(Modal::Rename { input, .. }) = &app.modal {
            assert_eq!(input.value(), "renamed-with-a-very-long-namej");
        } else {
            panic!("rename modal must stay open");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn busy_quit_modal_and_stashed_sync_report_render_labels_and_f6_hint() {
        let (root, mut app) = test_app("busy-f6");
        app.jobs.mark_running_for_test(crate::data::JobKind::Sync);
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('c'),
            crossterm::event::KeyModifiers::CONTROL,
        ));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("Job still running"), "{rendered}");
        assert!(rendered.contains("writing data"), "{rendered}");
        assert!(rendered.contains("wait and quit"), "{rendered}");
        assert!(rendered.contains("keep working"), "{rendered}");
        assert!(rendered.contains("[info]"), "{rendered}");
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.modal.is_none());

        // Stash a manual sync report that completes while Settings is open.
        app.jobs.mark_running_for_test(crate::data::JobKind::Sync);
        app.set_sync_origin_current_for_test();
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('S'),
            crossterm::event::KeyModifiers::NONE,
        ));
        app.jobs.inject(crate::data::JobOutcome {
            kind: crate::data::JobKind::Sync,
            result: crate::data::JobResult::Sync(Ok(SyncRun {
                revision: 1,
                results: Vec::new(),
            })),
        });
        app.poll_jobs();
        assert!(matches!(app.screen, Screen::Settings(_)));
        let rendered = render_string(&mut app, 120, 40);
        assert!(rendered.contains("F6 sync report"), "{rendered}");
        assert!(rendered.contains("press F6"), "{rendered}");
        let rendered_80 = render_string(&mut app, 80, 24);
        assert!(rendered_80.contains("press F6"), "{rendered_80}");
        assert!(
            rendered_80.contains("F6 sync report"),
            "F6 hint must stay visible at 80x24: {rendered_80}"
        );
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::F(6),
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.screen, Screen::SyncReport(_)));
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(matches!(app.screen, Screen::Settings(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    fn render_with_cursor(
        app: &mut App,
        width: u16,
        height: u16,
    ) -> (String, ratatui::layout::Position, bool) {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let position = terminal.backend().cursor_position();
        let visible = terminal.backend().cursor_visible();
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
                if symbol.chars().count() == 1 && text::display_width(symbol) == 2 {
                    continuation = 1;
                }
            }
            output.push('\n');
        }
        (output, position, visible)
    }

    fn line_cursor_cell(rendered: &str, needle: &str) -> (u16, u16) {
        let line = rendered
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle:?} in:\n{rendered}"));
        let y = rendered
            .lines()
            .position(|candidate| candidate == line)
            .unwrap() as u16;
        let byte_index = line.find(needle).unwrap() + needle.len();
        let x = text::display_width(&line[..byte_index]) as u16;
        (x, y)
    }

    #[test]
    fn wrapped_cursor_geometry_handles_wide_characters_wrapping_and_scroll() {
        let theme = Theme::color();
        let input = crate::input::TextInput::new("中文abc");
        let mut spans = vec![span("prefix: ", Style::default())];
        spans.extend(input_spans(&input, theme));
        let line = Line::from(spans);
        let (row, col) = super::wrapped_line_cursor(&line, 10).unwrap();
        // "prefix: " fills the first row; the unbroken wide token wraps whole.
        assert_eq!((row, col), (1, 7));

        // Scroll/origin/bounds geometry.
        assert_eq!(
            super::viewport_cursor_cell(2, 5, 2, (10, 3), 5, 20),
            Some((15, 3))
        );
        assert_eq!(super::viewport_cursor_cell(1, 5, 2, (10, 3), 5, 20), None);
        assert_eq!(super::viewport_cursor_cell(6, 5, 0, (10, 3), 5, 20), None);
        assert_eq!(super::viewport_cursor_cell(0, 20, 0, (0, 0), 5, 20), None);
        assert_eq!(super::viewport_cursor_cell(0, 0, 0, (0, 0), 0, 20), None);
    }

    #[test]
    fn terminal_cursor_tracks_active_inputs_at_80x24() {
        let (root, mut app) = test_app("cursor-all");
        seed(&app, "gs", "tool");
        seed(&app, "beta", "tool");
        app.reload();

        // No input target: cursor stays hidden.
        let (_, _, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(!visible, "cursor must be hidden outside text input");

        // Browse filter: cursor sits on the search `_`, including wide text.
        press(&mut app, crossterm::event::KeyCode::Char('/'));
        type_text(&mut app, "中文a");
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let line = rendered.lines().nth(1).unwrap();
        let query_at = line.find("search: 中文a_").unwrap_or_else(|| {
            panic!("search cursor not rendered: {line}");
        });
        let expected_x = text::display_width(&line[..query_at + "search: 中文a".len()]);
        assert_eq!((position.x as usize, position.y as usize), (expected_x, 1));
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Rename modal: cursor at the end then moved into the middle.
        press(&mut app, crossterm::event::KeyCode::Char('r'));
        if let Some(Modal::Rename { input, .. }) = &mut app.modal {
            input.set_value("中ab");
        }
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "New name: 中ab");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        press(&mut app, crossterm::event::KeyCode::Left);
        press(&mut app, crossterm::event::KeyCode::Left);
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        // Value is 中ab; after two Lefts the cursor is between 中 and a.
        let line_index = rendered
            .lines()
            .position(|line| line.contains("New name:"))
            .unwrap() as u16;
        let line = rendered.lines().nth(line_index as usize).unwrap();
        let after = line.find("New name: 中").unwrap() + "New name: 中".len();
        assert_eq!(
            (position.x as usize, position.y),
            (text::display_width(&line[..after]), line_index)
        );
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Editor text field (empty name) and list sub-input with CJK.
        press(&mut app, crossterm::event::KeyCode::Char('n'));
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "> Name: ");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.field = crate::model::Field::FixedArgs;
            editor.list_input = Some(crate::input::TextInput::new("中文"));
        }
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "edit: 中文");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.list_input = None;
        }
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Long editor field: Home keeps the cursor visible at the field start.
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(crate::model::Field::Description);
            let long = format!("START {}", "word ".repeat(120));
            editor.input = crate::input::TextInput::new(long);
            editor.draft.description = editor.input.value().to_string();
        }
        press(&mut app, crossterm::event::KeyCode::Home);
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        assert!(rendered.contains("START"), "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "> Description: ");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('y'));

        // Settings numeric field (after reveal scroll).
        press(&mut app, crossterm::event::KeyCode::Char('S'));
        for _ in 0..3 {
            press(&mut app, crossterm::event::KeyCode::Tab);
        }
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "> backups.rc_keep: 10");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Import and export path inputs.
        press(&mut app, crossterm::event::KeyCode::Char('I'));
        type_text(&mut app, "in.json");
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "File: in.json");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        press(&mut app, crossterm::event::KeyCode::Esc);
        press(&mut app, crossterm::event::KeyCode::Char('X'));
        type_text(&mut app, "out.json");
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "File: out.json");
        assert_eq!((position.x, position.y), (expected_x, expected_y));
        press(&mut app, crossterm::event::KeyCode::Esc);

        // Shell setup path input (executable field).
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        app.screen = Screen::ShellSetup(Box::new(setup));
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let (expected_x, expected_y) = line_cursor_cell(&rendered, "Executable: ");
        assert_eq!((position.x, position.y), (expected_x, expected_y));

        // A non-text modal hides the cursor even over an otherwise active input.
        app.modal = Some(Modal::ConfirmDelete {
            alias: Box::new(AliasRecord {
                name: "gs".into(),
                executable: "tool".into(),
                shells: vec![ShellKind::Bash],
                ..Default::default()
            }),
        });
        let (_, _, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(!visible, "non-text modal must hide the terminal cursor");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn text_modal_input_reveals_the_input_row_after_scrolling_and_paste() {
        let (root, mut app) = test_app("modal-scroll-input");
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('r'));
        if let Some(Modal::Rename { input, error, .. }) = &mut app.modal {
            input.set_value("gs");
            *error = Some("a long validation error ".repeat(60));
        }
        let _ = render_string(&mut app, 80, 24);
        assert!(app.modal_max_scroll > 0, "long rename error must scroll");
        press(&mut app, crossterm::event::KeyCode::PageDown);
        assert!(app.modal_scroll > 0);

        // Typing brings the input row back to the top of the modal and keeps
        // the terminal cursor visible on it.
        type_text(&mut app, "x");
        assert_eq!(app.modal_scroll, 0);
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let input_line = rendered
            .lines()
            .position(|line| line.contains("New name:"))
            .expect("input row visible") as u16;
        assert_eq!(position.y, input_line, "{rendered}");

        // Paste resets the scroll too (re-inject the long error so the modal
        // is scrollable again after the live validation recalculated).
        if let Some(Modal::Rename { error, .. }) = &mut app.modal {
            *error = Some("a long validation error ".repeat(60));
        }
        let _ = render_string(&mut app, 80, 24);
        assert!(app.modal_max_scroll > 0, "{rendered}");
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let _ = render_string(&mut app, 80, 24);
        assert!(app.modal_scroll > 0);
        app.handle_paste("p".into());
        assert_eq!(app.modal_scroll, 0);
        match &app.modal {
            Some(Modal::Rename { input, .. }) => assert_eq!(input.value(), "gsxp"),
            other => panic!("rename modal: {other:?}"),
        }
        let (rendered, position, visible) = render_with_cursor(&mut app, 80, 24);
        assert!(visible, "{rendered}");
        let input_line = rendered
            .lines()
            .position(|line| line.contains("New name:"))
            .expect("input row visible") as u16;
        assert_eq!(position.y, input_line, "{rendered}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn modal_body_keeps_consequences_and_footer_is_the_single_key_hint_source() {
        let (root, mut app) = test_app("modal-single-source");
        let alias = AliasRecord {
            name: "gs".into(),
            executable: "tool".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        let body_text = |modal: &Modal, app: &App| -> String {
            let (_, lines) = modal_lines(modal, app, Rect::new(0, 0, 80, 24));
            lines
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let assert_once = |rendered: &str, token: &str| {
            assert_eq!(
                rendered.matches(token).count(),
                1,
                "expected {token:?} exactly once in:\n{rendered}"
            );
        };

        // Confirm delete (single and bulk): no inline key line, footer keys.
        for modal in [
            Modal::ConfirmDelete {
                alias: Box::new(alias.clone()),
            },
            Modal::ConfirmBulkDelete {
                aliases: vec![alias.clone()],
            },
        ] {
            let body = body_text(&modal, &app);
            assert!(!body.contains("y confirm"), "{body}");
            assert!(!body.contains("n/Esc cancel"), "{body}");
            app.modal = Some(modal);
            let rendered = render_string(&mut app, 80, 24);
            assert_once(&rendered, "y confirm delete (!)");
            assert_once(&rendered, "n/Esc cancel");
            assert!(
                rendered.lines().last().unwrap().contains("Ready"),
                "{rendered}"
            );
        }

        // Quit / discard confirmations.
        for (modal, key, hint) in [
            (
                Modal::ConfirmQuit,
                "y discard and quit",
                "n/Esc keep editing",
            ),
            (Modal::ConfirmDiscard, "y discard", "n/Esc keep editing"),
        ] {
            let body = body_text(&modal, &app);
            assert!(!body.contains("y discard"), "{body}");
            assert!(!body.contains("n/Esc keep editing"), "{body}");
            app.modal = Some(modal);
            let rendered = render_string(&mut app, 80, 24);
            assert_once(&rendered, key);
            assert_once(&rendered, hint);
        }

        // Busy quit modal: consequence in body, choices only in the footer.
        let busy_quit = Modal::ConfirmQuitBusy {
            job: "sync".into(),
            read_only: false,
        };
        let body = body_text(&busy_quit, &app);
        assert!(!body.contains("wait and quit"), "{body}");
        assert!(!body.contains("keep working"), "{body}");
        app.modal = Some(busy_quit);
        let rendered = render_string(&mut app, 80, 24);
        assert_once(&rendered, "y wait and quit");
        assert_once(&rendered, "n/Esc keep working");

        // Rename: validation + consequence in body, keys in footer.
        let rename = Modal::Rename {
            alias: Box::new(alias.clone()),
            input: crate::input::TextInput::new("gs"),
            error: None,
        };
        let body = body_text(&rename, &app);
        assert!(!body.contains("Enter rename"), "{body}");
        assert!(!body.contains("Esc cancel"), "{body}");
        assert!(body.contains("old name is retired"), "{body}");
        app.modal = Some(rename);
        let rendered = render_string(&mut app, 80, 24);
        assert_once(&rendered, "Enter rename");
        assert_once(&rendered, "Esc cancel");

        // Bulk tag.
        let bulk_tag = Modal::BulkTag {
            operation: crate::app::BulkOperation::AddTag,
            targets: vec![alias.clone()],
            input: crate::input::TextInput::new("work"),
        };
        let body = body_text(&bulk_tag, &app);
        assert!(!body.contains("Enter apply"), "{body}");
        assert!(!body.contains("Esc cancel"), "{body}");
        assert!(body.contains("revision check"), "{body}");
        app.modal = Some(bulk_tag);
        let rendered = render_string(&mut app, 80, 24);
        assert_once(&rendered, "Enter apply");
        assert_once(&rendered, "Esc cancel");

        // Tag filter.
        let tag_filter = Modal::TagFilter {
            entries: vec![crate::app::TagFacetEntry {
                tag: "git".into(),
                count: 2,
                selected: false,
            }],
            cursor: 0,
        };
        let body = body_text(&tag_filter, &app);
        for token in ["Space toggle", "c clear", "Enter apply", "Esc cancel"] {
            assert!(!body.contains(token), "inline {token}: {body}");
        }
        app.modal = Some(tag_filter);
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "j/k move",
            "Space toggle",
            "c clear",
            "Enter apply",
            "Esc cancel",
        ] {
            assert_once(&rendered, token);
        }

        // Shell notice.
        let notice = Modal::ShellNotice {
            notices: vec![crate::app::ShellNotice {
                kind: crate::app::ShellNoticeKind::InvalidEnabled,
                shell: ShellKind::Bash,
            }],
            cursor: 0,
        };
        let body = body_text(&notice, &app);
        for token in ["Enter/r", "i ignore", "Esc close"] {
            assert!(!body.contains(token), "inline {token}: {body}");
        }
        assert!(body.contains("persist in config.toml"), "{body}");
        app.modal = Some(notice);
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "j/k move",
            "Enter re-enable/setup",
            "i ignore session",
            "d disable/dismiss",
            "Esc close",
        ] {
            assert_once(&rendered, token);
        }

        // Shell preflight.
        let preflight = Modal::ShellPreflight {
            problems: vec![aliasmgr_core::shell_setup::ShellReadinessProblem {
                kind: ShellKind::Bash,
                code: "shell_disabled",
                message: "disabled".into(),
                loader_target: None,
            }],
            shells: vec![ShellKind::Bash],
        };
        let body = body_text(&preflight, &app);
        assert!(!body.contains("e/Enter"), "{body}");
        assert!(!body.contains("Esc keeps"), "{body}");
        assert!(body.contains("draft is kept"), "{body}");
        app.modal = Some(preflight);
        let rendered = render_string(&mut app, 80, 24);
        assert_once(&rendered, "e enable/setup");
        assert_once(&rendered, "Esc keep draft (not saved)");

        // Deleted record.
        let deleted = Modal::Deleted { name: "gs".into() };
        let body = body_text(&deleted, &app);
        for token in ["d discard", "r recreate", "Esc/D"] {
            assert!(!body.contains(token), "inline {token}: {body}");
        }
        assert!(body.contains("discard the draft and go back"), "{body}");
        assert!(
            body.contains("recreate the alias from this draft"),
            "{body}"
        );
        app.modal = Some(deleted);
        let rendered = render_string(&mut app, 80, 24);
        assert_once(&rendered, "d/Esc discard draft");
        assert_once(&rendered, "r recreate alias");

        // Conflict: body keeps consequences, footer carries identical wording.
        let mut current = alias.clone();
        current.description = "changed externally".into();
        current.revision += 1;
        let conflict = Modal::Conflict {
            base: Box::new(alias.clone()),
            current: Box::new(current.clone()),
        };
        let body = body_text(&conflict, &app);
        for token in [
            "r reload latest",
            "d discard draft",
            "o overwrite",
            "Esc keep editing",
        ] {
            assert!(!body.contains(token), "inline {token}: {body}");
        }
        for token in [
            "reload latest (discards draft)",
            "discard draft and go back",
            "overwrite with this draft (explicit)",
            "keep editing without saving",
        ] {
            assert!(body.contains(token), "missing consequence {token}: {body}");
        }
        app.modal = Some(conflict);
        let rendered = render_string(&mut app, 80, 24);
        for token in [
            "r reload latest",
            "d discard draft",
            "o overwrite (explicit)",
            "Esc keep editing",
        ] {
            assert_once(&rendered, token);
        }
        assert_eq!(rendered.matches("keep editing").count(), 2, "{rendered}");
        assert!(
            rendered.lines().last().unwrap().contains("Ready"),
            "{rendered}"
        );
        assert!(!rendered.contains("secret"), "{rendered}");
        assert_eq!(current.revision, alias.revision + 1);

        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wide_list_columns_use_localized_prefixes_at_90_110_and_120_columns() {
        let (root, mut app) = test_app("list-prefix");
        let mut alias = seed(&app, "gs", "tool");
        alias.shells = vec![ShellKind::Bash, ShellKind::Zsh];
        alias.tags = vec!["git".into(), "docs".into()];
        AliasService::new(&app.database).update(alias).unwrap();
        app.reload();

        let eighty = render_string(&mut app, 80, 24);
        assert!(!eighty.contains("sh:"), "{eighty}");
        assert!(!eighty.contains("tg:"), "{eighty}");

        let ninety = render_string(&mut app, 90, 24);
        assert!(ninety.contains("sh:bash,zsh"), "{ninety}");
        assert!(!ninety.contains("tg:"), "{ninety}");
        assert!(ninety.contains("tool"), "{ninety}");

        let hundred_ten = render_string(&mut app, 110, 24);
        assert!(hundred_ten.contains("sh:bash,zsh"), "{hundred_ten}");
        assert!(hundred_ten.contains("tg:git,docs"), "{hundred_ten}");
        assert!(hundred_ten.contains("tool"), "{hundred_ten}");

        // 120 columns switches to the two-pane layout; the narrower list pane
        // keeps the target visible and omits the optional columns.
        let hundred_twenty = render_string(&mut app, 120, 40);
        assert!(hundred_twenty.contains("tool"), "{hundred_twenty}");
        assert!(!hundred_twenty.contains("sh:"), "{hundred_twenty}");
        assert!(!hundred_twenty.contains("tg:"), "{hundred_twenty}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);

        let (zh_root, mut zh_app) = test_app_zh("list-prefix-zh");
        let mut zh_alias = seed(&zh_app, "gs", "tool");
        zh_alias.shells = vec![ShellKind::Bash, ShellKind::Zsh];
        zh_alias.tags = vec!["git".into(), "docs".into()];
        AliasService::new(&zh_app.database)
            .update(zh_alias)
            .unwrap();
        zh_app.reload();

        let eighty = render_string(&mut zh_app, 80, 24);
        assert!(!eighty.contains("壳:"), "{eighty}");
        assert!(!eighty.contains("标:"), "{eighty}");

        let ninety = render_string(&mut zh_app, 90, 24);
        assert!(ninety.contains("壳:bash,zsh"), "{ninety}");
        assert!(!ninety.contains("标:"), "{ninety}");

        let hundred_ten = render_string(&mut zh_app, 110, 24);
        assert!(hundred_ten.contains("壳:bash,zsh"), "{hundred_ten}");
        assert!(hundred_ten.contains("标:git,docs"), "{hundred_ten}");

        let hundred_twenty = render_string(&mut zh_app, 120, 40);
        assert!(hundred_twenty.contains("tool"), "{hundred_twenty}");
        assert!(!hundred_twenty.contains("壳:"), "{hundred_twenty}");
        assert!(!hundred_twenty.contains("标:"), "{hundred_twenty}");

        drop(zh_app);
        let _ = std::fs::remove_dir_all(zh_root);
    }

    #[test]
    fn wide_layout_uses_wide_detail_title_after_narrow_detail() {
        let (root, mut app) = test_app("rv08-wide-detail-title");
        for name in ["a01", "a02", "a03"] {
            seed(&app, name, "tool");
        }
        app.reload();
        let _ = render_string(&mut app, 80, 24);
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert!(app.show_detail);
        let narrow = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&narrow).contains("Detail (Esc back)"),
            "{narrow}"
        );

        // Directly rendering at the wide size (no on_resize call) clears
        // narrow show_detail and uses the wide two-pane title/header.
        let wide = render_string(&mut app, 120, 40);
        let wide_norm = normalized_screen(&wide);
        assert!(app.wide_layout);
        assert!(
            !app.show_detail,
            "wide render must clear narrow detail state"
        );
        assert!(
            wide_norm.contains("Detail (Enter/Tab)"),
            "wide detail title must use the wide wording: {wide}"
        );
        assert!(
            !wide_norm.contains("Detail (Esc back)"),
            "stale narrow title leaked into wide layout: {wide}"
        );
        assert!(
            !wide_norm.contains("Alias detail"),
            "header must not claim single-pane detail in wide layout: {wide}"
        );
        assert!(wide_norm.contains("Aliases"), "{wide}");

        // Reviewer reproduction: wide Esc then a direct narrow render must not
        // revive the old single-pane detail.
        press(&mut app, crossterm::event::KeyCode::Esc);
        assert_eq!(app.focus, Focus::List);
        assert!(!app.show_detail);
        let narrow_after = render_string(&mut app, 80, 24);
        assert!(!app.show_detail);
        assert_eq!(app.focus, Focus::List);
        assert!(
            !normalized_screen(&narrow_after).contains("Detail (Esc back)"),
            "{narrow_after}"
        );
        assert!(narrow_after.contains("Aliases (3)"), "{narrow_after}");

        // Opening narrow detail again still uses the narrow title/header.
        press(&mut app, crossterm::event::KeyCode::Enter);
        assert!(app.show_detail);
        let narrow_again = render_string(&mut app, 80, 24);
        assert!(
            normalized_screen(&narrow_again).contains("Detail (Esc back)"),
            "{narrow_again}"
        );
        assert!(
            normalized_screen(&narrow_again).contains("Alias detail"),
            "{narrow_again}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn editor_title_marks_uncommitted_list_input_dirty() {
        let (root, mut app) = test_app("n02-editor-title");
        seed(&app, "gs", "tool");
        app.reload();
        press(&mut app, crossterm::event::KeyCode::Char('e'));
        if let Screen::Editor(editor) = &mut app.screen {
            editor.set_field(crate::model::Field::FixedArgs);
            editor.cursor = 0;
            editor.list_input = Some(crate::input::TextInput::new("status-edited"));
        }
        let rendered = render_string(&mut app, 120, 40);
        assert!(
            normalized_screen(&rendered).contains("Edit gs *"),
            "dirty list sub-editor must mark the editor title: {rendered}"
        );
        assert!(
            rendered.contains("status-edited"),
            "uncommitted list input must be visible: {rendered}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_shell_setup_status_uses_info_style_and_not_stale_app_kind() {
        let (root, mut app) = test_app("setup-status-style");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        app.screen = Screen::ShellSetup(Box::new(setup));
        app.theme = Theme::color();
        app.set_status(StatusKind::Error, "old app failure");
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut found = false;
        for y in 0..24 {
            let mut text = String::new();
            for x in 0..80 {
                text.push_str(buffer[(x, y)].symbol());
            }
            assert!(
                !text.contains("old app failure"),
                "old App status leaked into setup footer: {text}"
            );
            if let Some(pos) = text.find("[info]") {
                let cell = &buffer[(pos as u16, y)];
                assert_eq!(
                    cell.fg,
                    ratatui::style::Color::Reset,
                    "setup status must not use error colour: {text}"
                );
                assert!(
                    cell.modifier.contains(Modifier::DIM),
                    "setup status must use the muted/info style: {text}"
                );
                assert!(text.contains("Detecting shells"), "{text}");
                found = true;
            }
        }
        assert!(found, "embedded setup status line not found");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_failed_shell_setup_result_advertises_retry_and_close() {
        let (root, mut app) = test_app("setup-failed-footer");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        setup.set_failure_result_for_test();
        app.screen = Screen::ShellSetup(Box::new(setup));
        let rendered = render_string(&mut app, 80, 24);
        assert!(rendered.contains("Enter retry"), "{rendered}");
        assert!(rendered.contains("q/Esc close"), "{rendered}");
        assert!(
            !rendered.contains("Enter/Esc continue"),
            "failed result must not advertise continue: {rendered}"
        );
        assert!(
            rendered.contains("Some shells failed"),
            "failure summary should remain visible in the footer: {rendered}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ascii_mode_screens_are_ascii_only_for_status_and_shell_setup() {
        let (root, mut app) = test_app("ascii-full");
        let _ = seed(&app, "gs", "tool");
        app.reload();
        app.theme = Theme::ascii_only();
        app.set_status(
            StatusKind::Info,
            tr!(Language::En, Key::StatusSavingAlias, "long-alias-name"),
        );
        app.jobs.mark_running_for_test(crate::data::JobKind::Sync);
        let browse = render_string(&mut app, 80, 24);
        assert!(
            browse.is_ascii(),
            "ASCII browse frame contains non-ASCII text:\n{browse}"
        );
        assert!(
            browse.contains("saving long-alias-name..."),
            "busy status should use an ASCII ellipsis: {browse}"
        );

        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(vec![
            aliasmgr_core::detection::ShellInstallation {
                kind: ShellKind::Bash,
                executable: Some(root.join("bash")),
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
        ]);
        app.screen = Screen::ShellSetup(Box::new(setup));
        let setup_frame = render_string(&mut app, 80, 24);
        assert!(
            setup_frame.is_ascii(),
            "ASCII shell setup frame contains non-ASCII text:\n{setup_frame}"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_shell_setup_path_input_draws_only_the_focused_cursor() {
        let (root, mut app) = test_app("setup-path-cursor");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        setup.set_path_input_for_test(ShellKind::Bash);
        app.screen = Screen::ShellSetup(Box::new(setup));
        let reversed = |app: &mut App| -> Vec<(u16, u16)> {
            let backend = TestBackend::new(80, 24);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|frame| render(frame, app)).unwrap();
            let buffer = terminal.backend().buffer();
            let mut cells = Vec::new();
            for y in 0..24 {
                for x in 0..80 {
                    if buffer[(x, y)]
                        .modifier
                        .contains(ratatui::style::Modifier::REVERSED)
                    {
                        cells.push((x, y));
                    }
                }
            }
            cells
        };
        let before = reversed(&mut app);
        assert_eq!(before.len(), 1, "focused field only: {before:?}");
        let executable_row = before[0].1;
        app.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Tab,
            crossterm::event::KeyModifiers::NONE,
        ));
        let after = reversed(&mut app);
        assert_eq!(after.len(), 1, "focused profile only: {after:?}");
        assert_ne!(after[0].1, executable_row);
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn embedded_result_keeps_full_multi_shell_summary_reachable_and_not_duplicated() {
        let (root, mut app) = test_app("setup-result-summary");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut setup = crate::shell_setup_ui::SetupApp::new_with_origin(
            paths,
            crate::shell_setup_ui::SetupOrigin::FirstRun,
            &[],
        )
        .unwrap();
        setup.inject_rows_for_test(setup_rows_for_test());
        let long_path = root
            .join("generated")
            .join("very-long-directory-name-".repeat(5))
            .join("bash.sh");
        let mut status_lines = Vec::new();
        for index in 1..=4 {
            status_lines.push(format!(
                "PROBE-{index} Bash: enabled, loader installed, loader written, synced to {}",
                long_path.display()
            ));
            status_lines.push(format!("Reload (Bash): source '{}'", long_path.display()));
        }
        setup.set_result_for_test(status_lines.join("\n"), 4, 4);
        app.screen = Screen::ShellSetup(Box::new(setup));

        let top = render_string(&mut app, 80, 24);
        assert!(
            top.contains("Shell integration result"),
            "embedded footer must show the short result pointer: {top}"
        );
        assert!(top.contains("m msg"), "footer must advertise m: {top}");
        assert_eq!(
            top.matches("PROBE-1").count(),
            1,
            "first shell line should appear once in the body: {top}"
        );
        assert!(
            !top.contains("PROBE-4"),
            "fixture must overflow the 80x24 body so scrolling is exercised: {top}"
        );
        assert!(
            top.contains("rows 1-"),
            "title should show the row range: {top}"
        );

        press(&mut app, crossterm::event::KeyCode::End);
        let bottom = render_string(&mut app, 80, 24);
        assert!(bottom.contains("PROBE-4"), "{bottom}");
        assert!(
            bottom.contains("Reload (Bash)"),
            "Reload lines must be reachable at the end: {bottom}"
        );
        assert_eq!(
            bottom.matches("PROBE-4").count(),
            1,
            "bottom shell line appears once: {bottom}"
        );
        assert!(
            !bottom.contains("PROBE-1"),
            "End must scroll away from the first shell row: {bottom}"
        );
        assert!(
            bottom.contains("rows "),
            "scrolled title keeps the row range: {bottom}"
        );

        // Home returns to the top; PageDown advances by the viewport height.
        press(&mut app, crossterm::event::KeyCode::Home);
        let home = render_string(&mut app, 80, 24);
        assert!(home.contains("PROBE-1"), "{home}");
        press(&mut app, crossterm::event::KeyCode::PageDown);
        let paged = render_string(&mut app, 80, 24);
        assert!(!paged.contains("PROBE-1"), "{paged}");
        assert!(paged.contains("rows "), "{paged}");

        // m opens the message view with every summary line preserved.
        press(&mut app, crossterm::event::KeyCode::Char('m'));
        match &app.modal {
            Some(Modal::Message { lines, .. }) => {
                assert!(
                    lines.iter().any(|line| line.contains("PROBE-1")),
                    "{lines:?}"
                );
                assert!(
                    lines.iter().any(|line| line.contains("PROBE-4")),
                    "{lines:?}"
                );
                assert!(
                    lines
                        .iter()
                        .filter(|line| line.contains("Reload (Bash)"))
                        .count()
                        >= 4,
                    "{lines:?}"
                );
                assert!(lines.len() >= 8, "{lines:?}");
            }
            other => panic!("message modal expected, got {other:?}"),
        }
        assert!(matches!(app.screen, Screen::ShellSetup(_)));
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_sync_copy_and_sensitive_masking_follow_shared_state() {
        let (root, mut app) = test_app("autosync-copy");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.runtime.auto_sync = true;
        config.save(&paths).unwrap();
        let mut alias = AliasRecord {
            name: "env".into(),
            executable: "git".into(),
            shells: vec![ShellKind::Bash],
            ..Default::default()
        };
        alias.environment.insert("TOKEN".into(), "hunter2".into());
        alias
            .environment
            .insert("FOO".into(), "visible-value".into());
        alias.environment.insert("PASSWORD".into(), String::new());
        alias
            .environment
            .insert("EMPTY_PLAIN".into(), String::new());
        alias
            .environment
            .insert("DB_TOKEN_FILE".into(), "suffix-secret".into());
        AliasService::new(&app.database).create(alias).unwrap();
        app.reload();

        // auto_sync = true: detail/editor copy describes the automatic sync.
        // Tall frame so the whole detail pane (including the saving note) fits.
        let browse = render_string(&mut app, 120, 90);
        let browse_text = normalized_screen(&browse);
        assert!(
            browse_text.contains("Saving writes the database and auto-syncs affected shells when enabled. Reload is never automatic."),
            "{browse}"
        );
        assert!(
            browse_text.contains("FOO=visible-value"),
            "non-sensitive env stays visible: {browse}"
        );
        assert!(browse_text.contains("TOKEN=***"), "{browse}");
        assert!(
            browse_text.contains("PASSWORD=***"),
            "empty sensitive values still render as ***: {browse}"
        );
        assert!(
            browse_text.contains("DB_TOKEN_FILE=***"),
            "suffixed sensitive keys render as ***: {browse}"
        );
        assert!(browse_text.contains("EMPTY_PLAIN=(empty)"), "{browse}");
        assert!(!browse.contains("hunter2"));
        assert!(!browse.contains("suffix-secret"));

        press(&mut app, crossterm::event::KeyCode::Char('e'));
        let editor = render_string(&mut app, 120, 80);
        assert!(
            editor.contains("Ctrl+S saves; auto-sync when auto_sync is on."),
            "{editor}"
        );
        assert!(editor.contains("Reload is never automatic."), "{editor}");
        assert!(
            !editor.contains("Ctrl+S writes the database only."),
            "{editor}"
        );

        // auto_sync = false: both surfaces switch back to the manual wording.
        let mut config = paths.load_config().unwrap();
        config.runtime.auto_sync = false;
        config.save(&paths).unwrap();
        let editor_off_raw = render_string(&mut app, 120, 80);
        assert!(
            editor_off_raw.contains("Ctrl+S writes the database only."),
            "{editor_off_raw}"
        );
        assert!(
            editor_off_raw.contains("Sync and reload are separate, explicit steps."),
            "{editor_off_raw}"
        );
        press(&mut app, crossterm::event::KeyCode::Esc);
        let browse_off = normalized_screen(&render_string(&mut app, 120, 90));
        assert!(
            browse_off.contains(
                "Saving writes the database only. Press s to sync; reload is never automatic."
            ),
            "{browse_off}"
        );

        // Preview masks only sensitive values and says so in the title.
        press(&mut app, crossterm::event::KeyCode::Char('p'));
        let preview = normalized_screen(&render_string(&mut app, 120, 40));
        assert!(preview.contains("sensitive env masked"), "{preview}");
        assert!(preview.contains("visible-value"), "{preview}");
        assert!(preview.contains("***"), "{preview}");
        assert!(!preview.contains("hunter2"), "{preview}");
        drop(app);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_effects_wrap_with_hanging_indent_and_follow_auto_sync() {
        let root = temp_root("settings-wrap");
        let paths = aliasmgr_core::config::AppPaths { root: root.clone() };
        let mut config = paths.load_config().unwrap();
        config.runtime.auto_sync = true;
        config.save(&paths).unwrap();
        let mut state = crate::settings::SettingsState::new(&root).unwrap();
        let texts = |state: &crate::settings::SettingsState| -> Vec<String> {
            let (lines, _, _) = super::settings_lines(Language::En, state, Theme::mono(), 60);
            lines
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect::<String>()
                })
                .collect()
        };
        let on = texts(&state);
        let heading = on
            .iter()
            .position(|line| line.trim() == "Effects")
            .expect("effects heading");
        for line in &on[heading..] {
            assert!(
                text::display_width(line) <= 60,
                "effect line too wide: {line:?}"
            );
        }
        let idx = on
            .iter()
            .position(|line| line.contains("runtime.language is the shared"))
            .expect("language effect line");
        assert!(
            on[idx + 1].starts_with("    "),
            "M-17: continuation keeps a hanging indent: {:?}",
            on[idx + 1]
        );
        assert!(on
            .iter()
            .any(|line| line.contains("runtime.auto_sync runs one background sync")));
        assert!(!on
            .iter()
            .any(|line| line.contains("runtime.auto_sync is off")));
        state.draft.auto_sync = false;
        let off = texts(&state);
        assert!(
            off.iter()
                .any(|line| line.contains("runtime.auto_sync is off")),
            "{off:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
