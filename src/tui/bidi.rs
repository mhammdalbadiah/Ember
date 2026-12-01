//! Right-to-left text (Arabic, Persian, Urdu, Hebrew) for the terminal.
//!
//! Most terminals, Ghostty and kitty included, put characters into cells
//! strictly left to right in the order they arrive, and don't join Arabic
//! letters. Arabic lyrics then read backwards with every letter cut apart.
//! So before drawing, Ember shapes Arabic into its joined presentation forms
//! and reorders each line into visual order with the Unicode Bidirectional
//! Algorithm. Terminals that already do this themselves (Konsole, mlterm) get
//! the text unchanged, so it isn't flipped twice.

use std::{
    borrow::Cow,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use ar_reshaper::{ArabicReshaper, ReshaperConfig, prelude::LigatureNames};
use clap::ValueEnum;
use unicode_bidi::{BidiClass, BidiInfo, bidi_class};

/// Whether Ember lays out right-to-left text itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum BidiMode {
    /// On, except in terminals known to do it themselves.
    #[default]
    Auto,
    On,
    Off,
}

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Turn the reordering on or off for the whole UI.
pub fn configure(mode: BidiMode) {
    let on = match mode {
        BidiMode::On => true,
        BidiMode::Off => false,
        BidiMode::Auto => !terminal_does_bidi(|name| std::env::var_os(name).is_some()),
    };
    log::info!(
        "right-to-left layout: {}",
        if on { "ember" } else { "terminal" }
    );
    ENABLED.store(on, Ordering::Relaxed);
}

/// Terminals that run the bidi algorithm on their own output.
fn terminal_does_bidi(is_set: impl Fn(&str) -> bool) -> bool {
    is_set("KONSOLE_VERSION") || is_set("MLTERM")
}

static RESHAPER: LazyLock<ArabicReshaper> = LazyLock::new(|| {
    let mut config = ReshaperConfig::default();
    // The word ligature for "Allah" is wider than one cell in most fonts and
    // spills over the next letter. The lam-alef ligatures fit and stay on.
    config.update_ligature(LigatureNames::ARABIC_LIGATURE_ALLAH, false);
    ArabicReshaper::new(config)
});

/// `text` in the order its characters should be drawn, left to right.
/// Text with no right-to-left letters comes back untouched.
pub fn visual(text: &str) -> Cow<'_, str> {
    if !ENABLED.load(Ordering::Relaxed) || !text.chars().any(is_rtl) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(reorder(&shape(text)))
}

fn is_rtl(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::R | BidiClass::AL)
}

/// Joins Arabic letters. Diacritics are dropped: terminals draw a combining
/// mark on the cell before it, which after reordering is the wrong letter.
fn shape(text: &str) -> String {
    if text.chars().any(|c| bidi_class(c) == BidiClass::AL) {
        RESHAPER.reshape(text)
    } else {
        text.to_owned()
    }
}

/// Visual order of one or more lines, with brackets mirrored inside
/// right-to-left runs so "(حب)" still opens on the right.
fn reorder(text: &str) -> String {
    let info = BidiInfo::new(text, None);
    let mut out = String::with_capacity(text.len());
    for paragraph in &info.paragraphs {
        let range = paragraph.range.clone();
        let (levels, runs) = info.visual_runs(paragraph, range);
        for run in runs {
            let piece = &text[run.clone()];
            if levels[run.start].is_rtl() {
                out.extend(piece.chars().rev().map(mirror));
            } else {
                out.push_str(piece);
            }
        }
    }
    out
}

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_text_is_untouched() {
        assert!(matches!(
            visual("Neon Harbor"),
            Cow::Borrowed("Neon Harbor")
        ));
        assert!(matches!(visual("日本語の歌"), Cow::Borrowed(_)));
    }

    #[test]
    fn hebrew_is_reversed() {
        // No shaping for Hebrew, only order.
        assert_eq!(reorder("שלום"), "םולש");
    }

    #[test]
    fn arabic_is_joined_and_reversed() {
        // "سلام": seen initial, lam and alef joined into one final
        // ligature, meem isolated (alef never joins the letter after it).
        let out = reorder(&shape("سلام"));
        // Drawn left to right, the last letter comes first.
        assert_eq!(out, "\u{FEE1}\u{FEFC}\u{FEB3}");
    }

    #[test]
    fn mixed_line_keeps_latin_words_readable() {
        // An English word inside an Arabic line stays spelled left to right,
        // and the Arabic around it is drawn from the right.
        let out = reorder("שלום Ember עולם");
        assert_eq!(out, "םלוע Ember םולש");
    }

    #[test]
    fn english_line_with_hebrew_word() {
        assert_eq!(reorder("I said שלום today"), "I said םולש today");
    }

    #[test]
    fn brackets_are_mirrored_in_rtl_runs() {
        assert_eq!(reorder("(שלום)"), "(םולש)");
    }

    #[test]
    fn lam_alef_becomes_one_cell() {
        let out = shape("لا");
        assert_eq!(out.chars().count(), 1);
    }

    #[test]
    fn diacritics_are_dropped() {
        // "حَبِيبِي" with fatha and kasra marks.
        let out = shape("حَبِيبِي");
        assert_eq!(out.chars().count(), 5);
    }

    #[test]
    fn konsole_does_its_own_bidi() {
        assert!(terminal_does_bidi(|n| n == "KONSOLE_VERSION"));
        assert!(!terminal_does_bidi(|n| n == "TERM_PROGRAM"));
    }
}
