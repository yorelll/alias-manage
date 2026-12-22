//! A deliberately small theme: one accent colour plus neutral, success,
//! warning and error. Status is always also expressed in text (`[on]`, `!`,
//! `[x]`), so a monochrome terminal loses no meaning.

use ratatui::{
    style::{Color, Modifier, Style},
    symbols::border::{self, Set},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub color: bool,
    pub ascii: bool,
}

impl Theme {
    /// Detects the safe defaults for this terminal. A non-empty `NO_COLOR`
    /// disables colour (values are never required), `TERM=dumb` disables both
    /// colour and box drawing, and `ALIASMGR_TUI_ASCII=1` forces ASCII.
    pub fn detect() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Self {
        // no-color.org: NO_COLOR disables colour when present AND non-empty;
        // `NO_COLOR=` (empty) leaves colour enabled.
        let no_color = lookup("NO_COLOR").is_some_and(|value| !value.is_empty());
        let term = lookup("TERM").unwrap_or_default();
        let dumb = term.eq_ignore_ascii_case("dumb");
        let ascii = dumb || lookup("ALIASMGR_TUI_ASCII").as_deref() == Some("1");
        Self {
            color: !no_color && !dumb,
            ascii,
        }
    }

    pub fn color() -> Self {
        Self {
            color: true,
            ascii: false,
        }
    }

    pub fn mono() -> Self {
        Self {
            color: false,
            ascii: false,
        }
    }

    #[cfg(test)]
    pub fn ascii_only() -> Self {
        Self {
            color: false,
            ascii: true,
        }
    }

    fn colored(&self, color: Color, modifier: Modifier) -> Style {
        let style = Style::default().add_modifier(modifier);
        if self.color {
            style.fg(color)
        } else {
            style
        }
    }

    pub fn accent(&self) -> Style {
        self.colored(Color::Cyan, Modifier::empty())
    }

    pub fn title(&self) -> Style {
        self.colored(Color::Cyan, Modifier::BOLD)
    }

    pub fn selected(&self) -> Style {
        if self.color {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED)
        }
    }

    pub fn focus(&self) -> Style {
        self.colored(Color::Cyan, Modifier::BOLD)
    }

    pub fn success(&self) -> Style {
        self.colored(Color::Green, Modifier::empty())
    }

    pub fn warning(&self) -> Style {
        self.colored(Color::Yellow, Modifier::empty())
    }

    pub fn error(&self) -> Style {
        self.colored(Color::Red, Modifier::BOLD)
    }

    pub fn muted(&self) -> Style {
        if self.color {
            // DIM on the terminal's default foreground follows light/dark
            // themes; DarkGray was unreadably low-contrast on light themes.
            Style::default().add_modifier(Modifier::DIM)
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    }

    pub fn label(&self) -> Style {
        self.colored(Color::Cyan, Modifier::BOLD)
    }

    pub fn cursor(&self) -> Style {
        Style::default().add_modifier(Modifier::REVERSED)
    }

    /// Footer shortcut key: primary accent + bold in colour mode, bold-only in
    /// monochrome so casing/bold still distinguish it without colour.
    pub fn footer_key(&self) -> Style {
        self.colored(Color::Cyan, Modifier::BOLD)
    }

    /// Footer label: neutral/dim, never carrying meaning alone.
    pub fn footer_label(&self) -> Style {
        self.muted()
    }

    pub fn footer_separator(&self) -> Style {
        self.muted()
    }

    /// Border glyphs. Ratatui's Plain/Rounded sets are Unicode; the ASCII mode
    /// must use only `+ - |` so a non-Unicode terminal remains readable.
    pub fn border_set(&self) -> Set<'static> {
        if self.ascii {
            Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            }
        } else {
            border::ROUNDED
        }
    }

    pub fn ellipsis(&self) -> &'static str {
        crate::text::ellipsis(self.ascii)
    }

    /// Text marker for an enabled alias. Never colour-only.
    pub fn enabled_marker(&self, enabled: bool) -> &'static str {
        if enabled {
            "[on]"
        } else {
            "[off]"
        }
    }

    pub fn checkbox(&self, checked: bool) -> &'static str {
        if checked {
            "[x]"
        } else {
            "[ ]"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monochrome_theme_never_sets_a_colour() {
        let theme = Theme::mono();
        for style in [
            theme.accent(),
            theme.title(),
            theme.selected(),
            theme.focus(),
            theme.success(),
            theme.warning(),
            theme.error(),
            theme.muted(),
            theme.label(),
        ] {
            assert_eq!(style.fg, None);
            assert_eq!(style.bg, None);
        }
        // Selection remains visible without colour.
        assert!(theme.selected().add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn colour_theme_uses_one_accent_and_status_colours() {
        let theme = Theme::color();
        assert_eq!(theme.accent().fg, Some(Color::Cyan));
        assert_eq!(theme.title().fg, Some(Color::Cyan));
        assert_eq!(theme.success().fg, Some(Color::Green));
        assert_eq!(theme.warning().fg, Some(Color::Yellow));
        assert_eq!(theme.error().fg, Some(Color::Red));
    }

    #[test]
    fn detection_honours_no_color_dumb_and_ascii_override() {
        assert!(!Theme::from_lookup(|key| (key == "NO_COLOR").then(|| "1".to_string())).color);
        // NO_COLOR set but empty keeps colour enabled (no-color.org).
        assert!(Theme::from_lookup(|key| (key == "NO_COLOR").then(String::new)).color);
        let dumb = Theme::from_lookup(|key| (key == "TERM").then(|| "dumb".to_string()));
        assert!(!dumb.color);
        assert!(dumb.ascii);
        assert!(
            Theme::from_lookup(|key| (key == "ALIASMGR_TUI_ASCII").then(|| "1".to_string())).ascii
        );
        let normal =
            Theme::from_lookup(|key| (key == "TERM").then(|| "xterm-256color".to_string()));
        assert!(normal.color);
        assert!(!normal.ascii);
    }

    #[test]
    fn muted_uses_default_foreground_with_dim_and_never_dark_gray() {
        for theme in [Theme::color(), Theme::mono(), Theme::ascii_only()] {
            let muted = theme.muted();
            assert_eq!(muted.fg, None, "muted must follow the terminal default fg");
            assert!(muted.add_modifier.contains(Modifier::DIM));
        }
        // Selection keeps an explicit high-contrast pairing in colour mode and
        // REVERSED (plus bold-independent contrast) without colour.
        let selected = Theme::color().selected();
        assert_eq!(selected.fg, Some(Color::Black));
        assert_eq!(selected.bg, Some(Color::Cyan));
        assert_ne!(selected.fg, selected.bg);
        assert!(selected.add_modifier.contains(Modifier::BOLD));
        let mono_selected = Theme::mono().selected();
        assert!(mono_selected.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn ascii_theme_uses_ascii_border_glyphs_and_markers() {
        let theme = Theme::ascii_only();
        let borders = theme.border_set();
        assert_eq!(borders.top_left, "+");
        assert_eq!(borders.vertical_left, "|");
        assert_eq!(borders.horizontal_top, "-");
        assert_eq!(theme.ellipsis(), "...");
        assert_eq!(theme.enabled_marker(true), "[on]");
        assert_eq!(theme.checkbox(false), "[ ]");
    }
}
