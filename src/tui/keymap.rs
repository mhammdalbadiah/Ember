//! Keys typed on a non-Latin keyboard layout.
//!
//! Ember's shortcuts are Latin letters. With the Arabic layout active the
//! same physical keys send Arabic letters, so `l` arrives as `م`. Rather than
//! making people switch layouts to control the player, a shortcut is read
//! by the key's position on the keyboard: `م` acts as `l`, `ن` as `k`, and
//! so on. Text fields still get the letters as typed.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The Latin key at the same place on a US keyboard, for a character sent
/// by the Arabic layout (Windows "Arabic 101", Linux `ara`, macOS "Arabic"
/// and "Arabic - PC"). `None` for anything that needs no change.
fn latin(c: char) -> Option<char> {
    Some(match c {
        // Top row.
        'ض' => 'q',
        'ص' => 'w',
        'ث' => 'e',
        'ق' => 'r',
        'ف' => 't',
        'غ' => 'y',
        'ع' => 'u',
        'ه' => 'i',
        'خ' => 'o',
        'ح' => 'p',
        'ج' => '[',
        'د' => ']',
        // Home row.
        'ش' => 'a',
        'س' => 's',
        'ي' => 'd',
        'ب' => 'f',
        'ل' => 'g',
        'ا' => 'h',
        'ت' => 'j',
        'ن' => 'k',
        'م' => 'l',
        'ك' => ';',
        'ط' => '\'',
        // Bottom row.
        'ئ' => 'z',
        'ء' => 'x',
        'ؤ' => 'c',
        'ر' => 'v',
        'ﻻ' => 'b',
        'ى' => 'n',
        'ة' => 'm',
        'و' => ',',
        'ز' => '.',
        'ظ' => '/',
        'ذ' => '`',
        // Shifted keys that Ember uses.
        '؟' => '?',
        'ُ' => 'E', // shift+e
        'ِ' => 'A', // shift+a
        'ْ' => 'X', // shift+x
        // Arabic-Indic and Persian digits (the macOS layout sends these).
        '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
        '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
        _ => return None,
    })
}

/// The key as a shortcut. When `typing`, plain letters stay as they are so
/// they reach the text field; ctrl and alt combinations are still mapped.
pub fn shortcut(key: KeyEvent, typing: bool) -> KeyEvent {
    let KeyCode::Char(c) = key.code else {
        return key;
    };
    let combo = key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    if typing && !combo {
        return key;
    }
    match latin(c) {
        Some(l) => {
            let mut modifiers = key.modifiers;
            if l.is_ascii_uppercase() {
                modifiers |= KeyModifiers::SHIFT;
            }
            KeyEvent {
                code: KeyCode::Char(l),
                modifiers,
                ..key
            }
        }
        None => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn arabic_letters_act_as_their_keys() {
        for (ar, en) in [('م', 'l'), ('ن', 'k'), ('ى', 'n'), ('ح', 'p'), ('ض', 'q')] {
            assert_eq!(shortcut(press(ar), false).code, KeyCode::Char(en));
        }
        assert_eq!(shortcut(press('ظ'), false).code, KeyCode::Char('/'));
        assert_eq!(shortcut(press('٧'), false).code, KeyCode::Char('7'));
        assert_eq!(shortcut(press('ْ'), false).code, KeyCode::Char('X'));
    }

    #[test]
    fn latin_and_typing_are_untouched() {
        assert_eq!(shortcut(press('l'), false), press('l'));
        assert_eq!(shortcut(press('م'), true), press('م'));
        let ctrl = KeyEvent::new(KeyCode::Char('ن'), KeyModifiers::CONTROL);
        assert_eq!(shortcut(ctrl, true).code, KeyCode::Char('k'));
    }
}
