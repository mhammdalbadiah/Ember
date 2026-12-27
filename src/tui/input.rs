//! A one-line text field.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub text: String,
}

impl Input {
    /// Apply an editing key. Returns true when the text changed.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('u') if ctrl => !std::mem::take(&mut self.text).is_empty(),
            KeyCode::Char('w') if ctrl => self.delete_word(),
            KeyCode::Backspace if ctrl || alt => self.delete_word(),
            KeyCode::Char(c) if !ctrl && !alt => {
                self.text.push(c);
                true
            }
            KeyCode::Backspace => self.text.pop().is_some(),
            _ => false,
        }
    }

    /// Insert pasted text, flattened to one line.
    pub fn paste(&mut self, text: &str) {
        let flat = text.replace(['\r', '\n'], " ");
        self.text.push_str(flat.trim_end());
    }

    /// Empty it. Returns true when there was something.
    pub fn clear(&mut self) -> bool {
        !std::mem::take(&mut self.text).is_empty()
    }

    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }

    fn delete_word(&mut self) -> bool {
        let before = self.text.len();
        let trimmed = self.text.trim_end().len();
        let cut = self.text[..trimmed]
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + 1);
        self.text.truncate(cut);
        self.text.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn edits() {
        let mut input = Input::default();
        for c in "hello world".chars() {
            input.handle(key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(input.text, "hello world");
        input.handle(key(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(input.text, "hello ");
        input.handle(key(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(input.text, "hello");
        input.paste("\nhttps://open.spotify.com/x\n");
        assert_eq!(input.text, "hello https://open.spotify.com/x");
        assert!(input.handle(key(KeyCode::Char('u'), KeyModifiers::CONTROL)));
        assert!(input.text.is_empty());
    }
}
