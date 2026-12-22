//! Huge headlines: text set in a real typeface (Red Hat Display Black, with
//! Alexandria ExtraBold for Arabic), drawn with block characters.
//!
//! Each cell is split into two by three blocks (two by two where the terminal
//! may not have the finer characters). The shape comes from which blocks the
//! letters cover, and the two colours of the cell carry how much of them is
//! covered, so edges look smooth instead of stepped.

use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use fontdue::{Font, FontSettings};
use ratatui::{Frame, layout::Rect};

use super::{
    bidi,
    cipher::{self, Settle},
    color::Rgb,
};

/// The smallest size that still reads well, in rows.
pub const MIN_ROWS: u16 = 4;
/// The largest size used.
pub const MAX_ROWS: u16 = 9;

/// Samples per cell, up and across: twice as many up, as cells are twice as
/// tall as they are wide. Divides by both two and three blocks.
const UP: usize = 12;
const ACROSS: usize = 6;

/// Whether cells split into thirds (sextants) rather than halves.
static FINE: AtomicBool = AtomicBool::new(false);

/// Use the finer blocks: for terminals that draw them themselves.
pub fn configure(fine: bool) {
    FINE.store(fine, Ordering::Relaxed);
}

/// Blocks down a cell.
fn split() -> usize {
    if FINE.load(Ordering::Relaxed) { 3 } else { 2 }
}
/// The space between letters, in ems. The site sets its headlines tight.
const TRACKING: f32 = -0.028;
/// Recently drawn headlines kept, so a frame doesn't set type again.
const CACHE: usize = 96;

static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    [
        &include_bytes!("../../assets/fonts/red-hat-display-latin.ttf")[..],
        &include_bytes!("../../assets/fonts/red-hat-display-latin-ext.ttf")[..],
        &include_bytes!("../../assets/fonts/alexandria-arabic.ttf")[..],
    ]
    .into_iter()
    .filter_map(|bytes| {
        Font::from_bytes(bytes, FontSettings::default())
            .inspect_err(|e| log::warn!("a headline font didn't load: {e}"))
            .ok()
    })
    .collect()
});

/// The font that has `c`, if any does.
fn font_for(c: char) -> Option<&'static Font> {
    FONTS.iter().find(|f| f.lookup_glyph_index(c) != 0)
}

fn is_arabic(text: &str) -> bool {
    text.chars().any(
        |c| matches!(c, '\u{600}'..='\u{6ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'),
    )
}

/// A headline ready to draw: how much of each block is covered.
struct Mask {
    cols: u16,
    rows: u16,
    /// Blocks down a cell (two across).
    split: usize,
    /// Left and right, top to bottom; 0 to 1.
    cells: Vec<[f32; 6]>,
}

type Key = (String, u16);
thread_local! {
    static MASKS: RefCell<VecDeque<(Key, Option<Rc<Mask>>)>> = const { RefCell::new(VecDeque::new()) };
}

/// The letters of `text` (already in visual order) at `rows` rows tall.
/// `None` when a letter has no glyph here: it's then drawn as plain text.
fn mask(text: &str, rows: u16) -> Option<Rc<Mask>> {
    MASKS.with_borrow_mut(|cache| {
        if let Some((_, m)) = cache.iter().find(|((t, r), _)| *r == rows && t == text) {
            return m.clone();
        }
        let made = set_type(text, rows, |_, c| c).map(Rc::new);
        if cache.len() >= CACHE {
            cache.pop_front();
        }
        cache.push_back(((text.to_owned(), rows), made.clone()));
        made
    })
}

/// Set `text`, with each letter's shape swapped for the one `swap` gives (by
/// its place in the text) but the letters' places kept, so a headline whose
/// letters shuffle doesn't jump about.
fn set_type(text: &str, rows: u16, swap: impl Fn(usize, char) -> char) -> Option<Mask> {
    if text.trim().is_empty() || rows == 0 {
        return None;
    }
    // Arabic reaches further below the line than Latin does.
    let (above, below) = if is_arabic(text) {
        (1.0, 0.5)
    } else {
        (0.76, 0.2)
    };
    let height = usize::from(rows) * UP;
    let em = height as f32 / (above + below);
    let baseline = above * em;

    let split = split();
    let (across, down) = (ACROSS / 2, UP / split);
    let mut pen = 0.0f32;
    let mut placed = Vec::new();
    let mut last_arabic = false;
    for (i, c) in text.chars().enumerate() {
        if c == ' ' {
            pen += em * 0.24;
            last_arabic = false;
            continue;
        }
        let font = font_for(c)?;
        let advance = font.metrics(c, em).advance_width;
        let shown = swap(i, c);
        let (m, bits) = font_for(shown).unwrap_or(font).rasterize(shown, em);
        // A stand-in sits in the middle of the real letter's place.
        let shift = (advance - m.advance_width) / 2.0;
        let arabic = is_arabic(c.encode_utf8(&mut [0; 4]));
        // Joined letters must touch; the rest are set tight.
        if !(arabic && last_arabic) && pen > 0.0 {
            pen += em * TRACKING;
        }
        last_arabic = arabic;
        let x = pen + shift + m.xmin as f32;
        let y = baseline - (m.height as f32 + m.ymin as f32);
        placed.push((x, y, m.width, m.height, bits));
        pen += advance;
    }
    let left = placed
        .iter()
        .map(|p| p.0)
        .fold(f32::MAX, f32::min)
        .max(-em)
        .min(0.0);
    let right = placed.iter().map(|p| p.0 + p.2 as f32).fold(pen, f32::max);
    let cols = ((right - left) / (across * 2) as f32).ceil() as usize;
    let (qw, qh) = (cols * 2, usize::from(rows) * split);
    let mut sums = vec![0.0f32; qw * qh];
    for (x, y, w, h, bits) in &placed {
        let (x0, y0) = ((x - left).round() as i64, y.round() as i64);
        for (i, &b) in bits.iter().enumerate() {
            if b == 0 {
                continue;
            }
            let px = x0 + (i % w) as i64;
            let py = (y0 + (i / w) as i64).clamp(0, height as i64 - 1);
            debug_assert!(i / w < *h);
            let (qx, qy) = (px / across as i64, py / down as i64);
            if px >= 0 && (qx as usize) < qw && (qy as usize) < qh {
                sums[qy as usize * qw + qx as usize] += f32::from(b) / 255.0;
            }
        }
    }
    let full = (across * down) as f32;
    let at = |x: usize, y: usize| (sums[y * qw + x] / full).min(1.0);
    let cells = (0..usize::from(rows))
        .flat_map(|r| (0..cols).map(move |c| (c * 2, r * split)))
        .map(|(x, y)| {
            std::array::from_fn(|i| {
                if i / 2 < split {
                    at(x + i % 2, y + i / 2)
                } else {
                    0.0
                }
            })
        })
        .collect();
    Some(Mask {
        cols: u16::try_from(cols).ok()?,
        rows,
        split,
        cells,
    })
}

/// The columns `text` takes at `rows` rows, if it can be set at all.
pub fn width(text: &str, rows: u16) -> Option<u16> {
    mask(&bidi::visual(text), rows).map(|m| m.cols)
}

/// The largest size (in rows, up to `max`) at which `text` fits in `room`
/// columns.
pub fn fit(text: &str, room: u16, max: u16) -> Option<u16> {
    (MIN_ROWS..=max.min(MAX_ROWS))
        .rev()
        .find(|&rows| width(text, rows).is_some_and(|w| w <= room))
}

/// Quadrant blocks by which quarters are filled: bit 0 is the top left, 1
/// the top right, 2 the bottom left and 3 the bottom right.
const QUADRANTS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// The character with these blocks filled: bit 0 is the top left, bit 1 the
/// top right, and so on down.
fn block(bits: usize, split: usize) -> char {
    if split == 2 {
        return QUADRANTS[bits];
    }
    match bits {
        0 => ' ',
        0b01_0101 => '▌',
        0b10_1010 => '▐',
        0b11_1111 => '█',
        // Unicode lists the rest in order, without the ones above.
        _ => {
            let gaps = usize::from(bits > 0b01_0101) + usize::from(bits > 0b10_1010);
            char::from_u32(0x1FB00 + (bits - 1 - gaps) as u32).unwrap_or('█')
        }
    }
}

/// Like [`draw`], with the letters `settle` hasn't reached yet still
/// shuffling.
pub fn draw_settling(
    frame: &mut Frame,
    area: Rect,
    text: &str,
    rows: u16,
    base: Rgb,
    settle: Settle,
    ink: impl Fn(f32, f32) -> Rgb,
) {
    if settle.done() {
        draw(frame, area, text, rows, base, ink);
        return;
    }
    let text = bidi::visual(text);
    let order = cipher::Order::of(&text);
    let mask = set_type(&text, rows, |i, c| settle.letter(order, i, c));
    if let Some(mask) = mask {
        paint(frame, area, &mask, base, ink);
    }
}

/// Draw `text` with its top left corner at `area`'s, `rows` tall, over
/// whatever is there. `ink(x, y)` gives the colour across the headline
/// (0 to 1 each way). `base` is the background where a cell has none.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    text: &str,
    rows: u16,
    base: Rgb,
    ink: impl Fn(f32, f32) -> Rgb,
) {
    if let Some(mask) = mask(&bidi::visual(text), rows) {
        paint(frame, area, &mask, base, ink);
    }
}

fn paint(frame: &mut Frame, area: Rect, mask: &Mask, base: Rgb, ink: impl Fn(f32, f32) -> Rgb) {
    let buf = frame.buffer_mut();
    let area = area.intersection(buf.area);
    for r in 0..mask.rows.min(area.height) {
        for c in 0..mask.cols.min(area.width) {
            let q = mask.cells[usize::from(r) * usize::from(mask.cols) + usize::from(c)];
            let q = &q[..mask.split * 2];
            let hi = q.iter().copied().fold(0.0, f32::max);
            if hi < 0.12 {
                continue;
            }
            let lo = q.iter().copied().fold(1.0, f32::min);
            let cell = &mut buf[(area.x + c, area.y + r)];
            let painted = super::view::cell_rgb(cell.bg);
            let behind = painted.unwrap_or(base);
            let ink = ink(
                f32::from(c) / f32::from(mask.cols.max(1)),
                f32::from(r) / f32::from(mask.rows.max(1)),
            );
            // Two colours a cell: the quarters covered more than halfway
            // between the least and the most share one, the rest the other.
            let half = if hi - lo < 0.2 {
                0.0
            } else {
                f32::midpoint(hi, lo)
            };
            let (mut bits, mut on, mut off, mut n) = (0, 0.0, 0.0, 0u8);
            for (i, &v) in q.iter().enumerate() {
                if v >= half {
                    bits |= 1 << i;
                    on += v;
                    n += 1;
                } else {
                    off += v;
                }
            }
            let on = on / f32::from(n.max(1));
            let off = off / f32::from((q.len() as u8 - n).max(1));
            // Contrast, so the edges are clean rather than hazy.
            let crisp = |v: f32| {
                let t = ((v - 0.2) / 0.55).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let (on, off) = (crisp(on), crisp(off));
            if on < 0.02 {
                continue;
            }
            cell.set_char(block(bits, mask.split))
                .set_fg(behind.mix(ink, on).into());
            // On an unpainted background the clear part stays clear.
            if painted.is_some() || off > 0.02 {
                cell.set_bg(behind.mix(ink, off).into());
            }
            cell.modifier = ratatui::style::Modifier::empty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_latin_and_arabic() {
        let small = width("Starboy", 4).unwrap();
        let large = width("Starboy", 8).unwrap();
        assert!(small > 10 && large > small, "{small} {large}");
        assert!(width("فايق يا هوى", 6).unwrap() > 10);
        assert!(width("Ünïcode – “ok”", 5).is_some());
        // No glyphs here: plain text instead.
        assert_eq!(width("夜に駆ける", 6), None);
        assert_eq!(width("  ", 6), None);
    }

    #[test]
    fn blocks_match_their_bits() {
        assert_eq!(block(0b0011, 2), '▀');
        assert_eq!(block(1, 3), '\u{1FB00}');
        assert_eq!(block(0b01_0100, 3), '\u{1FB13}');
        assert_eq!(block(0b01_0110, 3), '\u{1FB14}');
        assert_eq!(block(0b11_1110, 3), '\u{1FB3B}');
    }

    #[test]
    fn picks_the_largest_size_that_fits() {
        let rows = fit("Night Harbour", 200, 8).unwrap();
        assert_eq!(rows, 8);
        let rows = fit("Night Harbour", 80, 8).unwrap();
        assert!((4..8).contains(&rows));
        assert!(width("Night Harbour", rows).unwrap() <= 80);
        assert_eq!(fit("Night Harbour", 12, 8), None);
    }
}
