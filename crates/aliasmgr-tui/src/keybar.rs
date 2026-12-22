//! Styled, group-aware key bars for the TUI footer and modal/screen key hints.
//!
//! A key bar is a list of logical groups. Each hint renders its shortcut in the
//! accent colour + bold and its label in a neutral/dim style, so the shortcut
//! and description are distinguishable even without colour. Groups are joined
//! with a dim `│` (`|` in ASCII mode) and hints inside a group with `·` (`-` in
//! ASCII mode). Wrapping only happens between whole hints; when space is tight
//! the lowest-priority groups are dropped whole, never truncated.

use crate::{text, theme::Theme};
use ratatui::{
    style::Style,
    text::{Line, Span},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub key: String,
    pub label: String,
    pub destructive: bool,
}

impl Hint {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            destructive: false,
        }
    }

    /// A hint with no shortcut key, used for in-progress notices.
    pub fn note(label: impl Into<String>) -> Self {
        Self {
            key: String::new(),
            label: label.into(),
            destructive: false,
        }
    }

    /// Destructive actions always carry text/`!` meaning, never colour alone.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    fn width(&self) -> usize {
        let key_width = text::display_width(&self.key);
        let label_width = text::display_width(&self.label);
        if key_width == 0 {
            label_width
        } else {
            key_width + 1 + label_width
        }
    }

    fn spans(&self, theme: Theme) -> Vec<Span<'static>> {
        let label_style = if self.destructive {
            theme.warning()
        } else {
            theme.footer_label()
        };
        if self.key.is_empty() {
            vec![Span::styled(self.label.clone(), label_style)]
        } else {
            vec![
                Span::styled(self.key.clone(), theme.footer_key()),
                Span::styled(" ".to_string(), label_style),
                Span::styled(self.label.clone(), label_style),
            ]
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Higher priorities survive longer when the bar has to drop groups.
    pub priority: u8,
    pub hints: Vec<Hint>,
}

impl Group {
    pub fn new(priority: u8, hints: Vec<Hint>) -> Self {
        Self { priority, hints }
    }
}

fn group_separator(theme: Theme) -> (&'static str, Style) {
    if theme.ascii {
        (" | ", theme.footer_separator())
    } else {
        (" │ ", theme.footer_separator())
    }
}

fn item_separator(theme: Theme) -> (&'static str, Style) {
    if theme.ascii {
        (" - ", theme.footer_separator())
    } else {
        (" · ", theme.footer_separator())
    }
}

/// Wraps whole hints into at most `max_lines` lines, dropping the
/// lowest-priority groups whole until the remaining groups fit. Returns the
/// lines that should be rendered (never truncated mid-hint).
pub fn render_groups(
    theme: Theme,
    groups: &[Group],
    width: usize,
    max_lines: usize,
) -> Vec<Line<'static>> {
    if groups.is_empty() {
        return vec![Line::default()];
    }
    let max_lines = max_lines.max(1);
    let width = width.max(1);
    let mut selected = vec![true; groups.len()];
    loop {
        let lines = layout_lines(theme, groups, &selected, width);
        if lines.len() <= max_lines {
            return lines;
        }
        let mut lowest: Option<(usize, u8)> = None;
        for (index, group) in groups.iter().enumerate() {
            if !selected[index] || group.hints.is_empty() {
                continue;
            }
            match lowest {
                // Ties drop the later group first, keeping leading primary groups.
                Some((_, priority)) if group.priority <= priority => {
                    lowest = Some((index, group.priority));
                }
                None => lowest = Some((index, group.priority)),
                _ => {}
            }
        }
        let remaining = selected
            .iter()
            .enumerate()
            .filter(|(index, selected)| **selected && !groups[*index].hints.is_empty())
            .count();
        if remaining <= 1 {
            // Never drop the only group: keep every whole token rather than
            // showing an empty key bar.
            return lines;
        }
        match lowest {
            Some((index, _)) => selected[index] = false,
            None => return lines,
        }
    }
}

fn layout_lines(
    theme: Theme,
    groups: &[Group],
    selected: &[bool],
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut current_width = 0usize;
    let mut current_group: Option<usize> = None;

    for (group_index, group) in groups.iter().enumerate() {
        if !selected[group_index] {
            continue;
        }
        for hint in &group.hints {
            let token_width = hint.width();
            let sep_width = if current.is_empty() {
                0
            } else if current_group == Some(group_index) {
                text::display_width(item_separator(theme).0)
            } else {
                text::display_width(group_separator(theme).0)
            };
            if !current.is_empty() && current_width + sep_width + token_width > width {
                lines.push(std::mem::take(&mut current));
                current_width = 0;
            }
            // If a new line starts inside a group there is no leading separator;
            // if it starts at a group boundary the group separator is omitted.
            if !current.is_empty() {
                let (sep_text, sep_style) = if current_group == Some(group_index) {
                    item_separator(theme)
                } else {
                    group_separator(theme)
                };
                current.push(Span::styled(sep_text.to_string(), sep_style));
                current_width += text::display_width(sep_text);
            }
            current.extend(hint.spans(theme));
            current_width += token_width;
            current_group = Some(group_index);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        vec![Line::default()]
    } else {
        lines.into_iter().map(Line::from).collect()
    }
}

/// Flattens lines to plain text; used by tests and for width assertions.
#[allow(dead_code)]
pub fn plain_text(lines: &[Line<'static>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_groups() -> Vec<Group> {
        vec![
            Group::new(
                100,
                vec![
                    Hint::new("Up/Down", "move"),
                    Hint::new("Enter", "detail"),
                    Hint::new("/", "search"),
                ],
            ),
            Group::new(
                95,
                vec![
                    Hint::new("n", "new"),
                    Hint::new("e", "edit"),
                    Hint::new("r", "rename"),
                    Hint::new("Space", "on/off"),
                    Hint::new("d", "delete (!)").destructive(),
                ],
            ),
            Group::new(
                90,
                vec![
                    Hint::new("s", "sync"),
                    Hint::new("p", "preview"),
                    Hint::new("D", "doctor"),
                ],
            ),
            Group::new(
                70,
                vec![
                    Hint::new("I", "import"),
                    Hint::new("X", "export"),
                    Hint::new("S", "settings"),
                    Hint::new("R", "refresh"),
                ],
            ),
            Group::new(
                98,
                vec![
                    Hint::new("?", "help"),
                    Hint::new("L", "lang"),
                    Hint::new("q", "quit"),
                ],
            ),
        ]
    }

    #[test]
    fn groups_use_unicode_separators_and_ascii_fallback() {
        let theme = Theme::color();
        let lines = render_groups(theme, &sample_groups(), 120, 2);
        let text = plain_text(&lines).join("\n");
        assert!(text.contains('│'), "{text}");
        assert!(text.contains('·'), "{text}");
        assert!(!text.contains(" | "), "{text}");
        assert!(!text.contains(" - "), "{text}");

        let ascii = Theme::ascii_only();
        let lines = render_groups(ascii, &sample_groups(), 120, 2);
        let text = plain_text(&lines).join("\n");
        assert!(text.contains(" | "), "{text}");
        assert!(text.contains(" - "), "{text}");
        for unicode in ["│", "·", "…"] {
            assert!(!text.contains(unicode), "ascii leaked {unicode}: {text}");
        }
    }

    #[test]
    fn keys_are_accent_bold_and_labels_neutral_even_without_colour() {
        let theme = Theme::color();
        let lines = render_groups(theme, &sample_groups(), 120, 2);
        let key = &lines[0].spans[0];
        assert_eq!(key.content.as_ref(), "Up/Down");
        assert_eq!(key.style.fg, Some(ratatui::style::Color::Cyan));
        assert!(key
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD));
        let label = &lines[0].spans[2];
        assert_eq!(label.content.as_ref(), "move");
        // Labels follow the terminal's default foreground with DIM instead of
        // a fixed DarkGray that vanishes on light themes.
        assert_eq!(label.style.fg, None);
        assert!(label
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::DIM));

        let mono = Theme::mono();
        let lines = render_groups(mono, &sample_groups(), 120, 2);
        let key = &lines[0].spans[0];
        assert_eq!(key.style.fg, None);
        assert!(key
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD));
        let label = &lines[0].spans[2];
        assert_eq!(label.style.fg, None);
        assert!(label
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::DIM));
    }

    #[test]
    fn narrow_width_drops_low_priority_groups_whole_and_keeps_primary_tokens() {
        let theme = Theme::mono();
        let lines = render_groups(theme, &sample_groups(), 80, 2);
        assert!(lines.len() <= 2, "{:?}", plain_text(&lines));
        let text = plain_text(&lines).join("\n");
        assert!(text.contains("Up/Down move"), "{text}");
        assert!(text.contains("q quit"), "{text}");
        assert!(text.contains("d delete (!)"), "{text}");
        // One line only carries whole hints; no `d …` style truncation.
        assert!(!text.contains('…'), "{text}");
        assert!(!text.contains("..."), "{text}");
        // The low-priority config group is dropped whole when needed.
        if text.contains("import") {
            assert!(
                text.contains("I import") && text.contains("R refresh"),
                "{text}"
            );
        } else {
            assert!(!text.contains("I import"), "{text}");
            assert!(!text.contains("X export"), "{text}");
        }
    }

    #[test]
    fn wide_layout_keeps_every_group_and_every_token_intact() {
        let theme = Theme::mono();
        let lines = render_groups(theme, &sample_groups(), 120, 2);
        let text = plain_text(&lines).join("\n");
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
            "R refresh",
            "? help",
            "L lang",
            "q quit",
        ] {
            assert!(text.contains(token), "missing {token}: {text}");
        }
    }

    #[test]
    fn wrapping_breaks_only_between_hints_and_never_between_key_and_label() {
        let theme = Theme::mono();
        let groups = vec![Group::new(
            100,
            vec![
                Hint::new("Up/Down", "move"),
                Hint::new("Enter", "detail"),
                Hint::new("/", "search"),
            ],
        )];
        let lines = render_groups(theme, &groups, 25, 2);
        let rendered = plain_text(&lines);
        assert_eq!(rendered.len(), 2, "{rendered:?}");
        assert_eq!(rendered[0], "Up/Down move");
        assert_eq!(rendered[1], "Enter detail · / search");
    }

    #[test]
    fn empty_groups_and_notes_render_safely() {
        let theme = Theme::mono();
        let lines = render_groups(theme, &[], 80, 2);
        assert_eq!(plain_text(&lines), vec![String::new()]);
        let groups = vec![Group::new(100, vec![Hint::note("preview in progress...")])];
        let lines = render_groups(theme, &groups, 80, 1);
        assert_eq!(
            plain_text(&lines),
            vec!["preview in progress...".to_string()]
        );
        assert_eq!(Hint::note("x").width(), 1);
        assert_eq!(Hint::new("", "label").spans(theme).len(), 1);
    }
}
