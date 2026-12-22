//! What makes the screens one picture: every theme's backdrop is drawn in
//! characters like the valley's, and words on top get clear space around
//! them.

use ratatui::{
    Frame,
    buffer::{Buffer, Cell},
    layout::Rect,
};

use super::{cell_rgb, is_image};
use crate::tui::{app::App, color::Rgb, world};

/// Columns kept clear of the scene either side of words.
const CLEAR: u16 = 2;

/// Turn the colours painted in `area` into characters: brighter cells get
/// denser ones, drawn in the cell's own light over a darker paper. `gain`
/// is how much of the range from empty to dense the scene uses.
pub fn inscribe(frame: &mut Frame, area: Rect, base: Rgb, gain: f32) {
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            let Some(light) = cell_rgb(cell.bg) else {
                continue;
            };
            let paper = base.mix(light, 0.72);
            // Saturated colours are bright to the eye even when they're
            // dark on paper.
            let peak = f32::from(light.0.max(light.1).max(light.2)) / 255.0;
            let level = (peak * gain).min(0.9);
            cell.set_symbol(world::character(level))
                .set_fg(lift(light, 0.10 + 0.22 * level).into())
                .set_bg(paper.into());
        }
    }
}

/// Take the scene's characters out of `area`, for a row whose words stand
/// apart. Its light stays.
pub fn clear(frame: &mut Frame, area: Rect) {
    let buf = frame.buffer_mut();
    for at in area.intersection(buf.area).positions() {
        buf[at].set_symbol(" ");
    }
}

/// The colour a little nearer to its own brightest form.
fn lift(c: Rgb, amount: f32) -> Rgb {
    let (h, s, l) = c.to_hsl();
    Rgb::from_hsl(h, s, (l + amount).min(0.92))
}

/// Fade the scene in `area` out around `slot`, over `reach` rows, for a
/// picture that carries the plain background with it.
pub fn clearing(frame: &mut Frame, app: &mut App, area: Rect, slot: Rect, base: Rgb, reach: f32) {
    soften(frame, app, area, |x, y| {
        let dy = f32::from(slot.top().saturating_sub(y))
            + f32::from((y + 1).saturating_sub(slot.bottom()));
        let dx = f32::from(slot.left().saturating_sub(x))
            + f32::from((x + 1).saturating_sub(slot.right()));
        let away = ((dx * dx / 4.0 + dy * dy).sqrt() / reach).min(1.0);
        (base, 1.0 - away, 1.0 - away * away)
    });
}

/// Step the scene back under a column of words in `area`, softly at its
/// sides and ends, by `strength` from 0 to 1.
pub fn quiet(frame: &mut Frame, app: &mut App, area: Rect, base: Rgb, strength: f32) {
    const SIDES: u16 = 10;
    const ENDS: u16 = 2;
    let whole = frame.area();
    let around = Rect {
        x: area.x.saturating_sub(SIDES),
        y: area.y.saturating_sub(ENDS),
        width: area.width + SIDES * 2,
        height: area.height + ENDS * 2,
    }
    .intersection(whole);
    soften(frame, app, around, |x, y| {
        let past = |at: u16, from: u16, to: u16, reach: u16| {
            let out = from.saturating_sub(at) + (at + 1).saturating_sub(to);
            1.0 - f32::from(out) / f32::from(reach + 1)
        };
        let under =
            past(x, area.left(), area.right(), SIDES) * past(y, area.top(), area.bottom(), ENDS);
        (base, under * strength * 0.4, under * strength * 0.62)
    });
}

/// Mix the scene's paper in `area` towards a colour, and its characters
/// into the paper, by the amounts `by` gives for each cell. Words already
/// drawn there keep their look.
fn soften(frame: &mut Frame, app: &mut App, area: Rect, by: impl Fn(u16, u16) -> (Rgb, f32, f32)) {
    let Some(scene) = &mut app.scene else { return };
    let buf = frame.buffer_mut();
    for at in area.intersection(buf.area).positions() {
        let (cell, then) = (&mut buf[at], &mut scene[at]);
        if !untouched(cell, then) {
            continue;
        }
        let (Some(fg), Some(bg)) = (cell_rgb(cell.fg), cell_rgb(cell.bg)) else {
            continue;
        };
        let (base, paper, ink) = by(at.x, at.y);
        let bg = bg.mix(base, paper);
        cell.set_fg(fg.mix(bg, ink).into()).set_bg(bg.into());
        *then = cell.clone();
    }
}

/// Whether a cell still shows the scene.
fn untouched(now: &Cell, then: &Cell) -> bool {
    now.symbol() == then.symbol() && now.fg == then.fg
}

/// Clear the scene's characters beside the words drawn since `scene` was
/// copied, so letters never run into the landscape. Its light stays.
pub fn clear_around_words(frame: &mut Frame, scene: &Buffer) {
    let buf = frame.buffer_mut();
    let area = buf.area;
    let mut near = vec![false; usize::from(area.width)];
    for y in area.top()..area.bottom() {
        near.fill(false);
        for x in area.left()..area.right() {
            let cell = &buf[(x, y)];
            if is_image(cell) || cell.symbol() == " " || untouched(cell, &scene[(x, y)]) {
                continue;
            }
            let i = usize::from(x - area.x);
            let end = (i + usize::from(CLEAR) + 1).min(near.len());
            near[i.saturating_sub(usize::from(CLEAR))..end].fill(true);
        }
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if near[usize::from(x - area.x)] && untouched(cell, &scene[(x, y)]) {
                cell.set_symbol(" ");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, style::Color, text::Line};

    #[test]
    fn words_get_room_in_the_landscape() {
        let mut terminal = Terminal::new(TestBackend::new(14, 1)).unwrap();
        let done = terminal
            .draw(|frame| {
                for x in 0..14 {
                    frame.buffer_mut()[(x, 0)]
                        .set_symbol("o")
                        .set_fg(Color::Rgb(9, 9, 9));
                }
                let scene = frame.buffer_mut().clone();
                let word = Line::styled("oh", Color::Rgb(255, 255, 255));
                frame.render_widget(word, Rect::new(5, 0, 2, 1));
                clear_around_words(frame, &scene);
            })
            .unwrap();
        let row: String = done.buffer.content.iter().map(Cell::symbol).collect();
        assert_eq!(row, "ooo  oh  ooooo");
    }

    #[test]
    fn brighter_light_is_denser() {
        let mut terminal = Terminal::new(TestBackend::new(2, 1)).unwrap();
        let done = terminal
            .draw(|frame| {
                frame.buffer_mut()[(0, 0)].set_bg(Color::Rgb(20, 10, 10));
                frame.buffer_mut()[(1, 0)].set_bg(Color::Rgb(200, 90, 90));
                inscribe(frame, Rect::new(0, 0, 2, 1), Rgb(10, 10, 12), 1.0);
            })
            .unwrap();
        assert_eq!(done.buffer[(0, 0)].symbol(), ".");
        assert_ne!(done.buffer[(1, 0)].symbol(), ".");
    }
}
