//! Single-line text input used by search, rename, and editor fields.
//!
//! The cursor is a character index, not a byte offset, so CJK and other
//! multi-byte input edits correctly. Key handling here never consults the
//! global keymap: while a text field is active every printable character is
//! input, including letters that are shortcuts elsewhere (`q`, `s`, `d`, `/`).

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    /// Character index in `0..=char_count`.
    cursor: usize,
}

impl TextInput {
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.chars().count();
        Self { value, cursor }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.cursor = self.value.chars().count();
    }

    pub fn insert_char(&mut self, character: char) {
        // Defense in depth: a terminal or a caller must never smuggle a
        // newline/tab/escape into a single-line field. Pasted text is
        // sanitized before it reaches this point as well.
        if character.is_control() {
            return;
        }
        let byte = self.byte_index(self.cursor);
        self.value.insert(byte, character);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, text: &str) {
        for character in text.chars() {
            if character.is_control() {
                continue;
            }
            self.insert_char(character);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let byte = self.byte_index(self.cursor - 1);
        self.value.remove(byte);
        self.cursor -= 1;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.value.chars().count() {
            return;
        }
        let byte = self.byte_index(self.cursor);
        self.value.remove(byte);
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.value.chars().count());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.value.chars().count();
    }

    /// Splits the value at the cursor: `(before, after)`.
    pub fn split_at_cursor(&self) -> (String, String) {
        let byte = self.byte_index(self.cursor);
        (
            self.value[..byte].to_string(),
            self.value[byte..].to_string(),
        )
    }

    fn byte_index(&self, char_index: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_index)
            .map(|(index, _)| index)
            .unwrap_or(self.value.len())
    }

    /// Character index of the start of the word before the cursor (skipping
    /// whitespace, then the word); CJK characters count as word characters.
    fn previous_word_boundary(&self) -> usize {
        let chars = self.value.chars().collect::<Vec<_>>();
        let mut index = self.cursor.min(chars.len());
        while index > 0 && chars[index - 1].is_whitespace() {
            index -= 1;
        }
        while index > 0 && !chars[index - 1].is_whitespace() {
            index -= 1;
        }
        index
    }

    /// Character index just past the word after the cursor.
    fn next_word_boundary(&self) -> usize {
        let chars = self.value.chars().collect::<Vec<_>>();
        let len = chars.len();
        let mut index = self.cursor.min(len);
        while index < len && chars[index].is_whitespace() {
            index += 1;
        }
        while index < len && !chars[index].is_whitespace() {
            index += 1;
        }
        index
    }

    /// Ctrl+W: deletes the word before the cursor (and any spaces before it).
    pub fn delete_word_left(&mut self) -> bool {
        let start = self.previous_word_boundary();
        if start == self.cursor {
            return false;
        }
        let start_byte = self.byte_index(start);
        let end_byte = self.byte_index(self.cursor);
        self.value.replace_range(start_byte..end_byte, "");
        self.cursor = start;
        true
    }

    /// Ctrl+U: deletes from the cursor to the start of the line.
    pub fn delete_to_start(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let byte = self.byte_index(self.cursor.min(self.value.chars().count()));
        self.value.drain(..byte);
        self.cursor = 0;
        true
    }

    /// Ctrl+K: deletes from the cursor to the end of the line.
    pub fn delete_to_end(&mut self) -> bool {
        let count = self.value.chars().count();
        if self.cursor >= count {
            return false;
        }
        let byte = self.byte_index(self.cursor);
        self.value.truncate(byte);
        true
    }

    pub fn word_left(&mut self) {
        self.cursor = self.previous_word_boundary();
    }

    pub fn word_right(&mut self) {
        self.cursor = self.next_word_boundary();
    }

    /// Applies an editing key. Returns true when the value changed.
    ///
    /// Only unmodified (or Shift-modified) printable characters insert text.
    /// Emacs-style line/word editing (Ctrl+W/U/K/A/E and Ctrl+Left/Right) is
    /// handled here; every other Ctrl/Alt combination is left for the caller
    /// so globals such as Ctrl+S and Ctrl+C remain available. Navigation
    /// returns false (no value change).
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if !is_actionable(&key) {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if ctrl && !alt {
            match key.code {
                KeyCode::Char('w') | KeyCode::Char('W') => return self.delete_word_left(),
                KeyCode::Char('u') | KeyCode::Char('U') => return self.delete_to_start(),
                KeyCode::Char('k') | KeyCode::Char('K') => return self.delete_to_end(),
                KeyCode::Char('a') | KeyCode::Char('A') => {
                    self.home();
                    return false;
                }
                KeyCode::Char('e') | KeyCode::Char('E') => {
                    self.end();
                    return false;
                }
                KeyCode::Left => {
                    self.word_left();
                    return false;
                }
                KeyCode::Right => {
                    self.word_right();
                    return false;
                }
                KeyCode::Home => {
                    self.home();
                    return false;
                }
                KeyCode::End => {
                    self.end();
                    return false;
                }
                _ => return false,
            }
        }
        match key.code {
            // AltGr on Windows is reported as Ctrl+Alt. Allow printable
            // Ctrl+Alt characters so `[]{}@\~` and localized letters remain
            // typable, while explicit shortcuts (Ctrl+S/C) stay with callers.
            KeyCode::Char(character)
                if (!ctrl && !alt)
                    || (ctrl
                        && alt
                        && !character.is_control()
                        && !is_ctrl_alt_shortcut(character)) =>
            {
                if character.is_control() {
                    return false;
                }
                self.insert_char(character);
                true
            }
            KeyCode::Backspace if !ctrl && !alt => {
                self.backspace();
                true
            }
            KeyCode::Delete if !ctrl && !alt => {
                self.delete();
                true
            }
            KeyCode::Left if !ctrl && !alt => {
                self.left();
                false
            }
            KeyCode::Right if !ctrl && !alt => {
                self.right();
                false
            }
            KeyCode::Home => {
                self.home();
                false
            }
            KeyCode::End => {
                self.end();
                false
            }
            _ => false,
        }
    }
}

/// Ctrl+Alt+<key> combinations that remain global shortcuts even on layouts
/// where Ctrl+Alt is AltGr: save (Ctrl+S) and quit/interrupt (Ctrl+C).
fn is_ctrl_alt_shortcut(character: char) -> bool {
    matches!(character, 's' | 'S' | 'c' | 'C')
}

impl From<String> for TextInput {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for TextInput {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// Windows terminals may report key releases; only press/repeat act.
pub fn is_actionable(key: &KeyEvent) -> bool {
    matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
}

pub fn is_ctrl(key: &KeyEvent, character: char) -> bool {
    is_actionable(key)
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char(value) if value.eq_ignore_ascii_case(&character))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn inserts_and_deletes_at_unicode_boundaries() {
        let mut input = TextInput::new("");
        input.insert_char('中');
        input.insert_char('a');
        input.insert_char('文');
        assert_eq!(input.value(), "中a文");
        assert_eq!(input.cursor(), 3);
        input.left();
        input.left();
        assert_eq!(input.cursor(), 1);
        input.backspace();
        assert_eq!(input.value(), "a文");
        input.end();
        input.delete();
        assert_eq!(input.value(), "a文");
        input.home();
        input.delete();
        assert_eq!(input.value(), "文");
    }

    #[test]
    fn cursor_navigation_clamps() {
        let mut input = TextInput::new("ab");
        input.left();
        input.left();
        input.left();
        assert_eq!(input.cursor(), 0);
        input.right();
        input.right();
        input.right();
        assert_eq!(input.cursor(), 2);
        input.home();
        assert_eq!(input.cursor(), 0);
        input.end();
        assert_eq!(input.cursor(), 2);
    }

    #[test]
    fn handle_key_inserts_printable_and_ignores_control_combinations() {
        let mut input = TextInput::new("");
        assert!(input.handle_key(key(KeyCode::Char('q'))));
        assert!(input.handle_key(key(KeyCode::Char('/'))));
        assert_eq!(input.value(), "q/");
        assert!(!input.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)));
        assert_eq!(input.value(), "q/");
        assert!(input.handle_key(key(KeyCode::Backspace)));
        assert_eq!(input.value(), "q");
    }

    #[test]
    fn key_release_is_ignored() {
        let mut press = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        press.kind = KeyEventKind::Release;
        let mut input = TextInput::new("");
        assert!(!input.handle_key(press));
        assert!(input.is_empty());
    }

    #[test]
    fn split_at_cursor_preserves_unicode() {
        let mut input = TextInput::new("中a文");
        input.left();
        assert_eq!(
            input.split_at_cursor(),
            ("中a".to_string(), "文".to_string())
        );
    }

    #[test]
    fn control_key_helpers_are_modifier_aware() {
        let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        let upper_s = KeyEvent::new(KeyCode::Char('S'), KeyModifiers::CONTROL);
        assert!(is_ctrl(&ctrl_s, 's'));
        assert!(is_ctrl(&upper_s, 's'));
        assert!(!is_ctrl(&key(KeyCode::Char('s')), 's'));
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    #[test]
    fn ctrl_w_u_k_delete_words_and_lines_in_mixed_unicode() {
        let mut input = TextInput::new("hello 世界 foo");
        assert!(input.handle_key(ctrl(KeyCode::Char('w'))));
        assert_eq!(input.value(), "hello 世界 ");
        assert_eq!(input.cursor(), 9);
        assert!(input.handle_key(ctrl(KeyCode::Char('W'))));
        assert_eq!(input.value(), "hello ");
        assert_eq!(input.cursor(), 6);
        assert!(input.handle_key(ctrl(KeyCode::Char('w'))));
        assert_eq!(input.value(), "");
        assert!(!input.handle_key(ctrl(KeyCode::Char('w'))));
        assert!(!input.handle_key(ctrl(KeyCode::Char('u'))));

        input.set_value("中文 alpha βeta");
        input.left();
        input.left();
        // Cursor is before "ta"; Ctrl+K removes "ta" only.
        assert!(input.handle_key(ctrl(KeyCode::Char('k'))));
        assert_eq!(input.value(), "中文 alpha βe");
        assert!(!input.handle_key(ctrl(KeyCode::Char('k'))));
        input.home();
        assert!(input.handle_key(ctrl(KeyCode::Char('k'))));
        assert_eq!(input.value(), "");
    }

    #[test]
    fn ctrl_a_e_and_ctrl_arrows_navigate_by_line_and_word() {
        let mut input = TextInput::new("中文 alpha beta");
        assert!(!input.handle_key(ctrl(KeyCode::Char('a'))));
        assert_eq!(input.cursor(), 0);
        assert!(!input.handle_key(ctrl(KeyCode::Char('e'))));
        assert_eq!(input.cursor(), 13);
        // Left jumps to word starts, right jumps past word ends.
        assert!(!input.handle_key(ctrl(KeyCode::Left)));
        assert_eq!(input.cursor(), 9);
        assert!(!input.handle_key(ctrl(KeyCode::Left)));
        assert_eq!(input.cursor(), 3);
        assert!(!input.handle_key(ctrl(KeyCode::Left)));
        assert_eq!(input.cursor(), 0);
        assert!(!input.handle_key(ctrl(KeyCode::Right)));
        assert_eq!(input.cursor(), 2);
        assert!(!input.handle_key(ctrl(KeyCode::Right)));
        assert_eq!(input.cursor(), 8);
        assert!(!input.handle_key(ctrl(KeyCode::Right)));
        assert_eq!(input.cursor(), 13);
    }

    #[test]
    fn ctrl_home_and_end_move_to_line_edges() {
        let mut input = TextInput::new("ab 中文 cd");
        input.home();
        input.right();
        input.right();
        assert_eq!(input.cursor(), 2);
        assert!(!input.handle_key(ctrl(KeyCode::End)));
        assert_eq!(input.cursor(), 8);
        assert!(!input.handle_key(ctrl(KeyCode::Home)));
        assert_eq!(input.cursor(), 0);
        assert!(!input.handle_key(ctrl(KeyCode::End)));
        assert_eq!(input.cursor(), 8);
    }

    #[test]
    fn ctrl_s_c_and_other_ctrl_combinations_are_left_for_callers() {
        let mut input = TextInput::new("abc");
        let before = input.clone();
        for code in [
            KeyCode::Char('s'),
            KeyCode::Char('S'),
            KeyCode::Char('c'),
            KeyCode::Char('C'),
            KeyCode::Char('x'),
            KeyCode::Enter,
        ] {
            assert!(
                !input.handle_key(ctrl(code)),
                "Ctrl+{code:?} must not be consumed"
            );
        }
        assert_eq!(input, before);
    }
    #[test]
    fn control_characters_are_rejected_defensively() {
        let mut input = TextInput::new("ab");
        for character in ['\n', '\r', '\t', '\u{1b}', '\u{7}'] {
            assert!(
                !input.handle_key(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
                "control character {character:?} must be rejected"
            );
        }
        input.insert_char('\n');
        input.insert_str("c\rd\te");
        assert_eq!(input.value(), "abcde");
    }

    #[test]
    fn altgr_ctrl_alt_printable_input_inserts_while_shortcuts_stay_global() {
        let altgr = |character: char| {
            KeyEvent::new(
                KeyCode::Char(character),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            )
        };
        let mut input = TextInput::new("");
        for character in ['[', ']', '{', '}', '@', '\\', '~', '€', '中'] {
            assert!(
                input.handle_key(altgr(character)),
                "AltGr character {character:?} must insert"
            );
        }
        assert_eq!(input.value(), "[]{}@\\~€中");

        // Explicit Ctrl+S / Ctrl+C (and Ctrl+Alt+S/C) remain global shortcuts.
        let before = input.clone();
        for character in ['s', 'S', 'c', 'C'] {
            assert!(
                !input.handle_key(altgr(character)),
                "Ctrl+Alt+{character} must stay available to callers"
            );
        }
        assert_eq!(input, before);
        // Ctrl+Alt control characters and plain Alt/Ctrl letters are rejected.
        assert!(!input.handle_key(altgr('\r')));
        assert!(!input.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)));
        assert!(!input.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)));
        assert_eq!(input, before);
    }
}
