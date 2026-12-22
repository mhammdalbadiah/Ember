//! Letters that shuffle before they settle: words arrive as characters of
//! the landscape, turn into changing letters, and lock into place one by
//! one in reading order. Lyrics do this just before they're sung, titles
//! when the song changes.
//!
//! Everything works on text in visual order (see [`super::bidi`]) and
//! swaps one character for another of the same width and script, so nothing
//! moves and Arabic stays joined up while it changes.

use unicode_width::UnicodeWidthChar;

/// The landscape's own characters, from light to dense.
const LAND: &str = "-~=+*coxX%#";
const LOWER: &str = "abcdefghikmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHKLMNOPRSTUVXYZ";
const DIGITS: &str = "0123456789";
/// Letters joined on both sides, at the start of a word, at its end, and
/// standing alone, as Ember draws them.
const ARABIC_MIDDLE: &str = "ﺒﺘﺜﺠﺤﺨﺴﺸﺼﻀﻄﻌﻐﻔﻘﻜﻠﻤﻨﻬﻴ";
const ARABIC_START: &str = "ﺑﺗﺛﺟﺣﺧﺳﺷﺻﺿﻃﻋﻏﻓﻗﻛﻟﻣﻧﻫﻳ";
const ARABIC_END: &str = "ﺎﺐﺖﺚﺪﺬﺮﺰﺲﻊﻒﻖﻚﻞﻢﻦﻪﻮﻲ";
const ARABIC_ALONE: &str = "ﺍﺏﺕﺩﺫﺭﺯﺱﻉﻑﻕﻙﻝﻡﻥﻩﻭﻱ";
/// Plain Arabic letters, for terminals that join them themselves.
const ARABIC_PLAIN: &str = "ابتثجحدذرزسشصضطعفقكلمنهوي";
const HEBREW: &str = "אבגדהוזחטיכלמנסעפצקרשת";
/// Two columns wide.
const WIDE: &str = "あいうかきくけこさしすせたちつてなにのはひまみもやゆよらりるれわ";

/// How far a piece of text has settled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    /// 1 once every letter is in place, 0 while they all shuffle, and less
    /// while they're still characters of the landscape.
    pub level: f32,
    /// Counts up while letters change; the same number draws the same
    /// letters, so a paused song holds still.
    pub tick: u32,
}

impl Settle {
    /// Settled text.
    pub const DONE: Settle = Settle {
        level: 1.0,
        tick: 0,
    };

    pub fn new(level: f32, tick: u32) -> Self {
        Self {
            level: level.clamp(-1.0, 1.0),
            tick,
        }
    }

    /// With letters of its own, so lines above each other don't match.
    pub fn seeded(self, seed: usize) -> Self {
        Self {
            tick: self.tick.wrapping_add((seed as u32).wrapping_mul(7_919)),
            ..self
        }
    }

    pub fn done(self) -> bool {
        self.level >= 1.0
    }

    /// How long until the letter at `i` locks in, as a share of the whole;
    /// zero or less once it has.
    fn wait(self, order: Order, i: usize) -> f32 {
        if self.done() {
            return 0.0;
        }
        let place = if order.backwards {
            order.len.saturating_sub(i + 1)
        } else {
            i
        };
        let along = place as f32 / order.len.max(1) as f32;
        let jitter = (hash(i as u32, 77) % 100) as f32 / 100.0;
        (along * 0.72 + jitter * 0.24 + 0.02) - self.level
    }

    /// What to draw for the letter `c` at `i` in big type, which only
    /// ever shows letters.
    pub fn letter(self, order: Order, i: usize, c: char) -> char {
        if self.wait(order, i) <= 0.0 {
            c
        } else {
            swap(c, i, self.tick)
        }
    }

    /// `text` (in visual order) as it looks right now.
    pub fn apply(self, text: &str) -> String {
        if self.done() {
            return text.to_owned();
        }
        let order = Order::of(text);
        text.chars()
            .enumerate()
            .map(|(i, c)| {
                let wait = self.wait(order, i);
                if wait <= 0.0 || c.is_whitespace() || c.width() == Some(0) {
                    c
                } else if wait > 0.3 && c.width() == Some(1) && !is_rtl(c) {
                    // Far from settling: still part of the landscape.
                    pick(LAND, i, self.tick)
                } else {
                    swap(c, i, self.tick)
                }
            })
            .collect()
    }
}

/// How many letters a text has and which end it's read from.
#[derive(Debug, Clone, Copy)]
pub struct Order {
    len: usize,
    backwards: bool,
}

impl Order {
    pub fn of(text: &str) -> Self {
        Self {
            len: text.chars().count(),
            backwards: text.chars().any(is_rtl),
        }
    }
}

fn is_rtl(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

/// Another letter like `c`, changing with `tick`. Marks and anything
/// without a set of its own stay as they are.
fn swap(c: char, i: usize, tick: u32) -> char {
    let set = match c {
        '0'..='9' => DIGITS,
        '\u{5d0}'..='\u{5ea}' => HEBREW,
        '\u{620}'..='\u{64a}' | '\u{671}'..='\u{6d3}' => ARABIC_PLAIN,
        '\u{fe70}'..='\u{fefc}' | '\u{fb50}'..='\u{fbff}' => joined_like(c),
        _ if !c.is_alphabetic() => return c,
        _ if c.width() == Some(2) => WIDE,
        _ if c.width() != Some(1) => return c,
        _ if c.is_uppercase() => UPPER,
        _ => LOWER,
    };
    pick(set, i, tick)
}

/// Letters that join their neighbours the way `c` does.
fn joined_like(c: char) -> &'static str {
    [ARABIC_MIDDLE, ARABIC_START, ARABIC_END, ARABIC_ALONE]
        .into_iter()
        .find(|set| set.contains(c))
        .unwrap_or(match forms(c) {
            Some(3) => ARABIC_MIDDLE,
            Some(2) => ARABIC_START,
            Some(1) => ARABIC_END,
            _ => ARABIC_ALONE,
        })
}

/// Which of a letter's forms `c` is: 0 alone, 1 end, 2 start, 3 middle. In
/// Unicode a letter with four forms has them in that order, but where a
/// run starts depends on the letter, so only the ones not in the sets above
/// are listed.
fn forms(c: char) -> Option<u8> {
    match c {
        'ﺂ' | 'ﺄ' | 'ﺆ' | 'ﺈ' | 'ﺊ' | 'ﺔ' | 'ﺞ' | 'ﺢ' | 'ﺦ' | 'ﺶ' | 'ﺺ' | 'ﺾ' | 'ﻂ' | 'ﻆ' | 'ﻎ'
        | 'ﻰ' | 'ﻶ' | 'ﻸ' | 'ﻺ' | 'ﻼ' => Some(1),
        'ﺋ' | 'ﻇ' => Some(2),
        'ﺌ' | 'ﻈ' => Some(3),
        _ => None,
    }
}

fn pick(set: &str, i: usize, tick: u32) -> char {
    // Every letter keeps its own beat, so they don't all flip at once.
    let i = i as u32;
    let beat = (tick + hash(i, 5) % 3) / 2;
    let count = set.chars().count() as u32;
    set.chars()
        .nth((hash(i, beat.wrapping_add(1000)) % count) as usize)
        .unwrap_or(' ')
}

fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1);
    h = (h ^ (h >> 15) ^ b).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 13)).wrapping_mul(0xC2B2_AE3D);
    h ^ (h >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::bidi;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn settles_in_reading_order() {
        let text = "leave a lantern in the window";
        assert_eq!(Settle::DONE.apply(text), text);
        let start = Settle::new(0.0, 4).apply(text);
        assert_ne!(start, text);
        // Halfway, the beginning reads and the end doesn't.
        let half = Settle::new(0.5, 4).apply(text);
        assert_eq!(half[..5], text[..5]);
        assert_ne!(half[20..], text[20..]);
    }

    #[test]
    fn arabic_settles_from_the_right_and_stays_joined() {
        let text = bidi::visual("ودع الراديو يغني بهدوء").into_owned();
        let half: Vec<char> = Settle::new(0.5, 9).apply(&text).chars().collect();
        let real: Vec<char> = text.chars().collect();
        assert_eq!(half.len(), real.len());
        assert_eq!(half[half.len() - 3..], real[real.len() - 3..]);
        assert_ne!(half[..8], real[..8]);
        assert!(half.iter().all(|c| *c == ' ' || is_rtl(*c)));
    }

    #[test]
    fn keeps_spaces_and_widths() {
        for text in [
            "Oh, let the radio play low",
            "日本語の歌 (live)",
            "Ünïcode 99",
        ] {
            for tick in 0..20 {
                let shown = Settle::new(0.1, tick).apply(text);
                assert_eq!(shown.width(), text.width(), "{shown}");
                let gaps = |s: &str| s.chars().map(char::is_whitespace).collect::<Vec<_>>();
                assert_eq!(gaps(&shown), gaps(text));
            }
        }
    }

    #[test]
    fn holds_still_with_the_clock() {
        let a = Settle::new(0.2, 12).apply("the radio");
        assert_eq!(a, Settle::new(0.2, 12).apply("the radio"));
    }
}
