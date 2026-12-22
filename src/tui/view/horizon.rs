//! Horizon: a striped sun in the album's colours sitting on the horizon,
//! and a neon grid floor that rolls towards you while the song plays.
//!
//! Everything is painted as cell backgrounds, so any text drawn on top
//! stays crisp and readable. The motion runs on the song's own clock: it
//! stops when the music pauses and jumps with a seek.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
};

use super::{player, widgets};
use crate::tui::{app::App, color::Rgb, theme::Theme};

/// Where the scene's parts go on a screen of a given size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    /// The first row of the floor.
    pub horizon: u16,
    /// The sun's centre, in cells (it sits on the horizon).
    pub sun_x: f32,
    /// The sun's radius, in rows.
    pub radius: f32,
    /// The point the grid's lines run to.
    pub vanish_x: f32,
    /// The wide layout: the cover above the horizon on the left, the song
    /// on the floor under it, the lyrics on the right.
    pub wide: bool,
    /// Where the cover goes (wide layout only).
    pub cover: Rect,
    /// Where the song details go (wide layout only).
    pub details: Rect,
    /// Where the lyrics or queue go (wide layout only).
    pub panel: Rect,
}

/// Lines of the grid that pass a point each second of the song.
const ROLL_SPEED: f32 = 0.85;
/// How fast the sun's stripes drift down, in stripes a second.
const STRIPE_SPEED: f32 = 0.22;

/// The scene for a `screen` (the whole terminal), matching the player's own
/// layout so the sun sits right behind the cover.
pub fn scene(app: &App, screen: Rect) -> Scene {
    // The player's area: below the header, above the footer, with margins.
    let [_, body, _] = super::chrome(screen);
    let area = widgets::inset(body, 2, 1);
    let wide = area.width >= player::WIDE && area.height >= 18;
    if wide {
        let [left, _, right] = Layout::horizontal([
            Constraint::Percentage(46),
            Constraint::Length(3),
            Constraint::Min(20),
        ])
        .areas(area);
        let room = if left.height >= 30 {
            player::DETAILS_TALL
        } else {
            player::DETAILS
        };
        let tall = player::details_height(app, left.width, room);
        // The song sits on the floor, the cover in the sky above it.
        let horizon = area.bottom().saturating_sub(tall + 1);
        let sky = horizon.saturating_sub(area.y);
        let cover_rows = (f32::from(sky) * 0.74) as u16;
        let cover_rows = cover_rows.min(left.width / 2).max(1);
        let sky_rect = Rect {
            height: sky.saturating_sub(1),
            ..left
        };
        let cover = widgets::centered(sky_rect, cover_rows * 2, cover_rows);
        let width = cover
            .width
            .max(48)
            .max(player::title_width(app))
            .min(left.width);
        let details = Rect {
            x: left.x + (left.width - width) / 2,
            y: horizon + 1,
            width,
            height: tall.min(area.bottom().saturating_sub(horizon + 1)),
        };
        let sun_x = f32::from(left.x) + f32::from(left.width) / 2.0;
        Scene {
            horizon,
            sun_x,
            radius: f32::from(sky) * 0.86,
            vanish_x: sun_x,
            wide,
            cover,
            details,
            panel: right,
        }
    } else {
        let horizon = screen.y + screen.height * 62 / 100;
        let sky = f32::from(horizon - screen.y);
        let mid = f32::from(screen.x) + f32::from(screen.width) / 2.0;
        Scene {
            horizon,
            sun_x: mid,
            radius: sky * 0.62,
            vanish_x: mid,
            wide,
            cover: Rect::default(),
            details: Rect::default(),
            panel: Rect::default(),
        }
    }
}

/// The wide layout: the cover in front of the sun, the song on the floor,
/// the lyrics down the right.
pub fn draw_wide(frame: &mut Frame, app: &mut App, theme: &Theme, now: Instant) {
    let s = scene(app, frame.area());
    let slot = player::draw_cover(frame, app, theme, s.cover, now);
    widgets::outline(frame, slot, theme.text);
    // The song's details sit on the floor: the grid dims under them.
    super::scene::quiet(frame, app, s.details, theme.base(), 1.0);
    player::draw_details_aligned(frame, app, theme, s.details, now, Alignment::Center);
    player::draw_panel(frame, app, theme, s.panel, now);
}

/// Lift a colour so it glows: keep the hue, make it vivid and mid-light.
fn neon(c: Rgb, light: (f32, f32)) -> Rgb {
    let (h, s, l) = c.to_hsl();
    // Grey covers stay silvery instead of turning a random hue.
    let s = if s < 0.12 { s } else { s.max(0.7) };
    Rgb::from_hsl(h, s, l.clamp(light.0, light.1))
}

/// Paint the sky, the sun and the floor behind the whole screen.
pub fn backdrop(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    screen: Rect,
    base: Rgb,
    now: Instant,
) {
    let s = scene(app, screen);
    let fade = app.change_progress(now).max(0.3);
    let t = app.playback.position(now) as f32 / 1000.0;
    let sun_top = neon(theme.accent, (0.55, 0.66));
    let sun_low = neon(theme.secondary, (0.45, 0.58));
    let glow = neon(theme.accent, (0.5, 0.6));
    let line = neon(theme.accent, (0.5, 0.62)).mix(Rgb(255, 255, 255), 0.12);
    let haze = base.mix(neon(theme.secondary, (0.25, 0.35)), 0.55);
    let floor = base.mix(Rgb(0, 0, 0), 0.45).mix(theme.secondary, 0.04);

    let horizon = f32::from(s.horizon);
    let floor_rows = f32::from(screen.bottom().saturating_sub(s.horizon)).max(1.0);
    let sky_rows = f32::from(s.horizon.saturating_sub(screen.y)).max(1.0);
    // Perspective: a line `z` away shows `k / z` rows below the horizon,
    // so the nearest one sits at the bottom of the screen.
    let k = floor_rows * 0.95;
    // World width between the grid's columns: about 22 cells apart at the
    // bottom of the screen.
    let gap = 22.0 * k / floor_rows;
    let roll = (t * ROLL_SPEED).fract();
    let stripes = t * STRIPE_SPEED;
    // The sun stays on the screen.
    let room = (s.sun_x - f32::from(screen.x) - 1.0) / 2.0;
    let radius = s.radius.min(room).max(2.0);

    let width = usize::from(screen.width);
    let mut lit = vec![0.0f32; width];
    let buf = frame.buffer_mut();
    for y in screen.top()..screen.bottom() {
        let row = f32::from(y);
        if y < s.horizon {
            // Sky: dark at the top, a warm haze towards the horizon.
            let up = (row - f32::from(screen.y) + 0.5) / sky_rows;
            let mut sky = base.mix(haze, 0.08 + 0.62 * up.powf(2.4) * fade);
            let near = horizon - row;
            if near <= 2.0 {
                sky = sky.mix(glow, 0.32 * (1.0 - (near - 1.0) / 2.0) * fade);
            }
            for x in screen.left()..screen.right() {
                let dx = (f32::from(x) + 0.5 - s.sun_x) / 2.0;
                let dy = row + 0.5 - horizon;
                let d = (dx * dx + dy * dy).sqrt();
                let c = if d < radius {
                    // 0 at the sun's top, 1 at the horizon.
                    let v = 1.0 + dy / radius;
                    let body = sun_top.mix(sun_low, v.clamp(0.0, 1.0));
                    // Bands cut across the lower half, wider towards the
                    // horizon, drifting down.
                    let open = if v > 0.42 {
                        let band = (v * 7.0 - stripes).rem_euclid(1.0);
                        let cut = 0.12 + 0.5 * (v - 0.42) / 0.58;
                        band >= cut
                    } else {
                        true
                    };
                    let edge = (radius - d).min(1.0);
                    if open {
                        sky.mix(body, edge * 0.92 * fade)
                    } else {
                        sky.mix(glow, 0.08)
                    }
                } else {
                    // A soft halo around the sun.
                    let halo = (-(d - radius) / (radius * 0.35).max(1.0)).exp();
                    sky.mix(glow, 0.22 * halo * fade)
                };
                buf[(x, y)].set_bg(c.into());
            }
        } else if y + 1 == screen.bottom() {
            // The last row: plain, so the scene ends on a clean edge.
            for x in screen.left()..screen.right() {
                buf[(x, y)].set_bg(floor.into());
            }
        } else {
            // Floor, drawn in half rows ("▀": the top half in the
            // foreground colour) so the grid's lines stay thin.
            let i = row - horizon;
            let mut halves = [Rgb(0, 0, 0); 2].map(|_| Vec::with_capacity(width));
            for (h, out) in halves.iter_mut().enumerate() {
                let top = i + h as f32 * 0.5;
                let bottom = top + 0.5;
                let near = ((top + 0.25) / floor_rows).clamp(0.0, 1.0);
                // Fog: the grid fades into the haze towards the horizon.
                let fog = near.powf(0.8);
                let mut ground = floor.mix(haze, (1.0 - near).powf(4.0) * 0.7);
                if top < 0.5 {
                    // The horizon itself: a bright seam.
                    ground = ground.mix(glow, 0.7 * fade);
                }
                // Rows: lines at depths n - roll, rolling closer.
                let mut across: f32 = 0.0;
                for n in 1..64 {
                    let at = k / (n as f32 - roll);
                    if at < top - 1.0 {
                        break;
                    }
                    let thick = (0.12 + at / floor_rows * 0.3).min(0.45);
                    let lo = (at - thick / 2.0).max(top);
                    let hi = (at + thick / 2.0).min(bottom);
                    if hi > lo {
                        across = across.max((hi - lo) / thick.min(0.5));
                    }
                }
                // Columns: each world line runs from `x_top` to
                // `x_bottom` across this half row. A cell gets its share
                // of that run, so steep and shallow lines look as bright.
                lit.iter_mut().for_each(|l| *l = 0.0);
                let left = f32::from(screen.x);
                let reach = (f32::from(screen.width) * k / (gap * top.max(0.25))).ceil() as i32 + 1;
                for m in -reach..=reach {
                    let x_top = s.vanish_x + m as f32 * gap * top / k;
                    let x_bottom = s.vanish_x + m as f32 * gap * bottom / k;
                    let (a, b) = (x_top.min(x_bottom) - 0.4, x_top.max(x_bottom) + 0.4);
                    let span = (b - a).max(1.0);
                    let from = (a - left).floor().max(0.0) as usize;
                    let to = ((b - left).ceil().max(0.0) as usize).min(width);
                    for (cx, l) in lit.iter_mut().enumerate().take(to).skip(from) {
                        let cell = (left + cx as f32, left + cx as f32 + 1.0);
                        let cover = (b.min(cell.1) - a.max(cell.0)).clamp(0.0, 1.0) / span;
                        *l = l.max(cover);
                    }
                }
                // Columns closer together than this blur: fade them out.
                let spacing = gap * (top + 0.25) / k;
                let crowd = ((spacing - 2.5) / 5.0).clamp(0.0, 1.0);
                for l in &lit {
                    let strength = across.max(l * crowd).min(1.0) * fog * fade * 0.8;
                    out.push(ground.mix(line, strength));
                }
            }
            for (cx, (upper, lower)) in halves[0].iter().zip(&halves[1]).enumerate() {
                let cell = &mut buf[(screen.x + cx as u16, y)];
                // The brighter half: the grid's lines are one row thin.
                let lit = if upper.luminance() > lower.luminance() {
                    upper
                } else {
                    lower
                };
                cell.set_bg((*lit).into());
            }
        }
    }
    super::scene::inscribe(frame, screen, base, 1.25);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neon_keeps_greys_grey() {
        let grey = Rgb(120, 120, 120);
        let (_, s, _) = neon(grey, (0.5, 0.6)).to_hsl();
        assert!(s < 0.12);
        let (_, s, l) = neon(Rgb(40, 10, 10), (0.5, 0.6)).to_hsl();
        assert!(s >= 0.69 && (0.49..=0.61).contains(&l));
    }
}
