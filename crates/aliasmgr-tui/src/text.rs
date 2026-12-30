//! Width-aware, control-character-safe text helpers.
//!
//! The TUI never trusts stored alias fields: values may contain tabs, escape
//! sequences, newlines, or double-width CJK characters. Everything rendered in
//! a single row goes through [`one_line`] and [`truncate_display`] so a crafted
//! value cannot break the layout or inject terminal control sequences.

use ratatui::{
    style::Style,
    text::{Line, Span},
};
use unicode_width::UnicodeWidthChar;

/// Collapses CR/LF/tab to a single space and sanitizes the rest.
pub fn one_line(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\r' | '\n' | '\t' => output.push(' '),
            character if character.is_control() => output.push('?'),
            character => output.push(character),
        }
    }
    output
}

/// The truncation marker used for the selected glyph mode.
pub fn ellipsis(ascii: bool) -> &'static str {
    if ascii {
        "..."
    } else {
        "\u{2026}"
    }
}

/// Display width in terminal cells, ignoring control characters.
pub fn display_width(value: &str) -> usize {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                0
            } else {
                UnicodeWidthChar::width(character).unwrap_or(0)
            }
        })
        .sum()
}

/// Truncates to at most `width` cells, appending an ellipsis when content was
/// removed. Wide characters are never split. The returned string is sanitized.
pub fn truncate_display(value: &str, width: usize, ascii: bool) -> String {
    let value = one_line(value);
    if width == 0 {
        return String::new();
    }
    if display_width(&value) <= width {
        return value;
    }
    let marker = ellipsis(ascii);
    let marker_width = display_width(marker);
    if width <= marker_width {
        // Not enough room for content plus a marker: show what fits.
        return take_width(&value, width);
    }
    let mut result = take_width(&value, width - marker_width);
    result.push_str(marker);
    result
}

/// Takes a prefix that occupies at most `width` cells.
pub fn take_width(value: &str, width: usize) -> String {
    let mut used = 0;
    let mut output = String::new();
    for character in value.chars() {
        let character_width = if character.is_control() {
            0
        } else {
            UnicodeWidthChar::width(character).unwrap_or(0)
        };
        if used + character_width > width {
            break;
        }
        used += character_width;
        output.push(character);
    }
    output
}

/// Replaces typographic punctuation with ASCII in a rendered frame buffer.
/// Used when the theme is in ASCII mode so localized labels such as
/// `Uninstall — choose mode` or status text never emit U+2014/U+2013/U+2026
/// (or smart quotes) to an ASCII terminal. Each replacement is one cell wide
/// so the existing layout/truncation widths stay exact.
pub fn fold_ascii_buffer(buffer: &mut ratatui::buffer::Buffer) {
    for cell in &mut buffer.content {
        let replacement = match cell.symbol() {
            "\u{2014}" | "\u{2013}" | "\u{2022}" => Some("-"),
            "\u{2026}" => Some("."),
            "\u{2018}" | "\u{2019}" => Some("'"),
            "\u{201c}" | "\u{201d}" => Some("\""),
            _ => None,
        };
        if let Some(symbol) = replacement {
            cell.set_symbol(symbol);
        }
    }
}

/// Pads with spaces to exactly `width` display cells, truncating if needed.
pub fn fit(value: &str, width: usize, ascii: bool) -> String {
    let mut value = truncate_display(value, width, ascii);
    let current = display_width(&value);
    if current < width {
        value.push_str(&" ".repeat(width - current));
    }
    value
}

/// Environment values are never rendered by default.
#[allow(dead_code)]
pub fn mask_value(value: &str) -> String {
    if value.is_empty() {
        "(empty)".to_string()
    } else {
        "***".to_string()
    }
}

/// Mask sensitive environment values for previews/detail panes. Uses the
/// shared core rule (`PASSWORD`/`TOKEN`/`SECRET`/`API_KEY`/`APIKEY`
/// substrings, case-insensitive), matching CLI `get`/`list`/export: only
/// sensitive keys become `***`; non-sensitive values stay visible so the
/// preview shows what would actually be generated.
pub fn redact_environment<'a>(
    environment: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> Vec<(String, String)> {
    environment
        .into_iter()
        .map(|(key, value)| {
            let displayed = if aliasmgr_core::transfer::is_sensitive_environment_key(key) {
                "***".to_string()
            } else {
                value.clone()
            };
            (key.clone(), displayed)
        })
        .collect()
}

/// True when a key is sensitive per the shared core rule.
pub fn is_sensitive_key(key: &str) -> bool {
    aliasmgr_core::transfer::is_sensitive_environment_key(key)
}

/// Soft-wrap one logical line to `width` display cells, keeping the line's
/// leading indentation (plus two spaces of hanging indent when the body text
/// itself is indented) on every continuation row. Used by Settings Effects
/// and the Uninstall preview so long paths/paragraphs never start at column 0.
pub fn wrap_hanging(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    if width == 0 {
        return vec![line];
    }
    let chars: Vec<(char, Style)> = line
        .spans
        .iter()
        .flat_map(|span| {
            span.content
                .chars()
                .map(move |character| (character, span.style))
        })
        .collect();
    if chars.is_empty() {
        return vec![Line::default()];
    }
    let total: usize = chars
        .iter()
        .map(|(character, _)| {
            if character.is_control() {
                0
            } else {
                UnicodeWidthChar::width(*character).unwrap_or(0)
            }
        })
        .sum();
    let leading = chars.iter().take_while(|(c, _)| *c == ' ').count();
    if total <= width {
        return vec![line];
    }
    let continuation = " ".repeat(leading.min(width.saturating_sub(1)) + 2);
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut rest: &[(char, Style)] = &chars;
    let mut first = true;
    while !rest.is_empty() {
        let prefix: Vec<(char, Style)> = if first || leading == 0 || rows.is_empty() {
            Vec::new()
        } else {
            continuation
                .chars()
                .take_while(|_| !rest.is_empty())
                .map(|c| (c, Style::default()))
                .collect()
        };
        let indent_width = if first || leading == 0 {
            0
        } else {
            continuation.len()
        };
        let available = width.saturating_sub(indent_width).max(1);
        let mut used = 0;
        let mut fit = 0;
        for (index, (character, _)) in rest.iter().enumerate() {
            let cell = if character.is_control() {
                0
            } else {
                UnicodeWidthChar::width(*character).unwrap_or(0)
            };
            if used + cell > available {
                break;
            }
            used += cell;
            fit = index + 1;
        }
        if fit == rest.len() {
            let mut row = prefix;
            row.extend_from_slice(rest);
            rows.push(build_line(row));
            break;
        }
        // Break at the last whitespace that fits; otherwise hard-split.
        let mut split = fit.max(1);
        let space = rest[..split]
            .iter()
            .rposition(|(character, _)| *character == ' ');
        if let Some(position) = space {
            // On the first row the leading indentation itself contains spaces;
            // breaking inside it would emit a blank/whitespace-only row.
            let minimum = if first && leading > 0 {
                leading.max(1)
            } else {
                1
            };
            if position >= minimum {
                split = position;
            }
        }
        let mut row = prefix;
        row.extend_from_slice(&rest[..split]);
        rows.push(build_line(row));
        let mut next = split;
        while next < rest.len() && rest[next].0 == ' ' {
            next += 1;
        }
        if next == rest.len() {
            break;
        }
        rest = &rest[next..];
        first = false;
    }
    if rows.is_empty() {
        rows.push(Line::default());
    }
    rows
}

fn build_line(chars: Vec<(char, Style)>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut current = String::new();
    let mut style = Style::default();
    for (character, character_style) in chars {
        if !current.is_empty() && character_style != style {
            spans.push(Span::styled(std::mem::take(&mut current), style));
        }
        if current.is_empty() {
            style = character_style;
        }
        current.push(character);
    }
    if !current.is_empty() {
        spans.push(Span::styled(current, style));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_replaces_control_characters_but_keeps_unicode() {
        assert_eq!(one_line("ok\u{1b}[31mred"), "ok?[31mred");
        assert_eq!(one_line("中文"), "中文");
        assert_eq!(one_line("a\nb\tc\r\nd"), "a b c  d");
        assert_eq!(one_line("x\u{7}y"), "x?y");
    }

    #[test]
    fn display_width_counts_cjk_as_two_cells() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("中文"), 4);
        assert_eq!(display_width("a中b"), 4);
        assert_eq!(display_width(""), 0);
    }

    #[test]
    fn truncation_never_splits_wide_characters() {
        // "中文abc" is 7 cells. With room for 5 and a one-cell marker the
        // result is "中文…" (2 + 2 + 1).
        assert_eq!(truncate_display("中文abc", 5, false), "中文\u{2026}");
        assert_eq!(truncate_display("中文abc", 5, true), "中...");
        // No content plus marker fits: take a clean wide-character prefix.
        assert_eq!(truncate_display("中文abc", 3, true), "中");
        assert_eq!(truncate_display("中文abc", 1, false), "");
    }

    #[test]
    fn truncation_keeps_short_values_and_sanitizes() {
        assert_eq!(truncate_display("abc", 10, false), "abc");
        assert_eq!(truncate_display("a\u{1b}b", 10, false), "a?b");
        assert_eq!(truncate_display("abcdef", 0, false), "");
    }

    #[test]
    fn fold_ascii_buffer_replaces_typographic_dashes_only() {
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 8, 1));
        buffer.set_string(
            0,
            0,
            "a\u{2014}b\u{2013}c",
            ratatui::style::Style::default(),
        );
        fold_ascii_buffer(&mut buffer);
        let line = (0..5)
            .map(|x| buffer[(x, 0)].symbol())
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(line, "a-b-c");
        assert!(!line.contains('\u{2014}') && !line.contains('\u{2013}'));
    }

    #[test]
    fn fit_pads_and_truncates_to_exact_width() {
        assert_eq!(display_width(&fit("ab", 5, false)), 5);
        assert_eq!(fit("ab", 5, false), "ab   ");
        assert_eq!(display_width(&fit("中文中文", 5, false)), 5);
    }

    #[test]
    fn environment_values_are_masked() {
        assert_eq!(mask_value("secret"), "***");
        assert_eq!(mask_value(""), "(empty)");
        let environment = std::collections::BTreeMap::from([
            ("TOKEN".to_string(), "hunter2".to_string()),
            ("EMPTY".to_string(), String::new()),
            ("FOO".to_string(), "bar".to_string()),
        ]);
        let redacted: std::collections::BTreeMap<_, _> =
            redact_environment(environment.iter()).into_iter().collect();
        assert_eq!(redacted.get("TOKEN").map(String::as_str), Some("***"));
        assert_eq!(redacted.get("EMPTY").map(String::as_str), Some(""));
        assert_eq!(redacted.get("FOO").map(String::as_str), Some("bar"));
        assert!(!format!("{redacted:?}").contains("hunter2"));
    }

    #[test]
    fn wrap_hanging_keeps_continuation_indentation() {
        let content = "  runtime.language is the shared language mode (default en, en/zh). L toggles it here; changing Settings persists it immediately for CLI, GUI and this TUI.";
        let wrapped = wrap_hanging(Line::from(content.to_string()), 80);
        assert!(wrapped.len() >= 3, "{wrapped:?}");
        for row in &wrapped {
            let text: String = row.spans.iter().map(|span| span.content.as_ref()).collect();
            assert!(text.chars().count() <= 80, "{text}");
        }
        let second: String = wrapped[1]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            second.starts_with("    "),
            "continuation keeps hanging indent: {second:?}"
        );
        // Short lines are returned unchanged.
        let short = wrap_hanging(Line::from("  short".to_string()), 80);
        assert_eq!(short.len(), 1);
        // Indented long token without inner spaces must not produce a blank
        // first row by breaking inside the leading indentation.
        let indented = wrap_hanging(Line::from(format!("  {}", "x".repeat(70))), 30);
        let first_text: String = indented[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(
            !first_text.trim().is_empty(),
            "blank first row: {indented:?}"
        );
        assert!(first_text.starts_with("  xxx"), "{first_text:?}");
        // Without leading indentation no prefix is emitted, so the full width
        // is available on continuation rows (no phantom 2-cell indent).
        let no_indent = wrap_hanging(Line::from("y".repeat(60)), 20);
        assert!(no_indent.len() >= 3, "{no_indent:?}");
        for row in &no_indent {
            let width: usize = row
                .spans
                .iter()
                .map(|span| display_width(&span.content))
                .sum();
            assert_eq!(width, 20, "row must use the full width: {row:?}");
        }
        for row in &indented {
            let width: usize = row
                .spans
                .iter()
                .map(|span| display_width(&span.content))
                .sum();
            assert!(width <= 30, "{width}");
        }
        let joined: String = indented
            .iter()
            .map(|row| {
                row.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined.matches('x').count(), 70, "{joined:?}");
        // A long unbreakable path is hard-split without losing text style.
        let long = wrap_hanging(
            Line::from(Span::styled(
                format!("    backup: /tmp/{}", "a".repeat(120)),
                Style::default(),
            )),
            60,
        );
        assert!(long.len() >= 3, "{long:?}");
        for row in &long {
            let width: usize = row
                .spans
                .iter()
                .map(|span| display_width(&span.content))
                .sum();
            assert!(width <= 60, "{width}");
        }
    }
}
