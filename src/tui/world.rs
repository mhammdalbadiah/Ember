//! The valley: a landscape of flat-topped cliffs under a moon and stars,
//! drawn entirely in characters, in the album's colours. The same scene as
//! the one behind badiah.dev.
//!
//! The land is a height map worked out once. Each frame walks it column by
//! column from the camera outwards and keeps what isn't hidden, so a whole
//! screen takes a fraction of a millisecond rather than tracing every cell.

use std::sync::LazyLock;

use super::{color::Rgb, theme::Theme};

/// From empty to dense: how bright a cell is picks its character.
const RAMP: [&str; 17] = [
    " ", ".", "'", "`", ":", "-", "~", "=", "+", "*", "c", "o", "x", "X", "%", "#", "@",
];

/// The map: `SIZE_X` units across (centred on the valley), `SIZE_Z` deep
/// and repeating, at `RES` samples a unit.
const SIZE_X: usize = 64;
const SIZE_Z: usize = 128;
const RES: usize = 4;
/// The valley's bends: a whole number of them, so the map repeats.
const BEND: f32 = std::f32::consts::TAU * 3.0 / SIZE_Z as f32;
/// How far the camera sees, how high it flies, and its field of view.
const FAR: f32 = 62.0;
const EYE: f32 = 2.9;
const LENS: f32 = 1.45;
/// Units travelled each second of the song.
const SPEED: f32 = 0.42;

/// Seconds until the journey is back where it began (a few times round, so
/// the stars don't notice).
pub const LAP: f32 = SIZE_Z as f32 / SPEED * 4.0;

type V3 = [f32; 3];

fn hash(x: i64, y: i64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h & 0xFF_FFFF) as f32 / 16_777_216.0
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn step(a: f32, b: f32, x: f32) -> f32 {
    smooth(((x - a) / (b - a)).clamp(0.0, 1.0))
}

/// Value noise at `cells` steps over the map's depth, repeating with it.
fn noise(x: f32, z: f32, cells: i64) -> f32 {
    let scale = cells as f32 / SIZE_Z as f32;
    let (x, z) = (x * scale, z * scale);
    let (ix, iz) = (x.floor(), z.floor());
    let (fx, fz) = (smooth(x - ix), smooth(z - iz));
    let at = |dx: i64, dz: i64| {
        hash(
            ix as i64 + dx + cells * 97,
            (iz as i64 + dz).rem_euclid(cells),
        )
    };
    let near = at(0, 0) + (at(1, 0) - at(0, 0)) * fx;
    let far = at(0, 1) + (at(1, 1) - at(0, 1)) * fx;
    near + (far - near) * fz
}

/// Flat-topped cliffs either side of a winding valley.
fn height(x: f32, z: f32) -> f32 {
    let n = noise(x, z, 22) * 0.55
        + noise(x + 7.0, z, 46) * 0.27
        + noise(x + 3.0, z, 94) * 0.13
        + noise(x, z, 190) * 0.05;
    let t = n * 8.0;
    let terrace = (t.floor() + step(0.62, 0.95, t.fract())) * 0.92;
    let from_path = (x - (z * BEND).sin() * 1.8).abs();
    terrace * step(1.6, 8.5, from_path) + noise(x, z, 102) * 0.35
}

static LAND: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let (w, d) = (SIZE_X * RES, SIZE_Z * RES);
    let mut map = Vec::with_capacity(w * d);
    for z in 0..d {
        for x in 0..w {
            map.push(height(
                x as f32 / RES as f32 - SIZE_X as f32 / 2.0,
                z as f32 / RES as f32,
            ));
        }
    }
    map
});

/// The height of the land at a point, smoothly between samples.
fn land(map: &[f32], x: f32, z: f32) -> f32 {
    let (w, d) = (SIZE_X * RES, SIZE_Z * RES);
    let x = ((x + SIZE_X as f32 / 2.0) * RES as f32).clamp(0.0, (w - 2) as f32);
    let z = (z * RES as f32).rem_euclid(d as f32);
    let (ix, iz) = (x as usize, (z as usize).min(d - 1));
    let (fx, fz) = (x - ix as f32, z - iz as f32);
    let next = (iz + 1) % d;
    let (a, b) = (map[iz * w + ix], map[iz * w + ix + 1]);
    let (c, e) = (map[next * w + ix], map[next * w + ix + 1]);
    let near = a + (b - a) * fx;
    let far = c + (e - c) * fx;
    near + (far - near) * fz
}

/// The colours of a sky and the land under it.
#[derive(Debug, Clone, Copy)]
pub struct Mood {
    top: V3,
    bottom: V3,
    rock: V3,
    moon: V3,
    base: V3,
}

fn v3(c: Rgb) -> V3 {
    [c.0, c.1, c.2].map(|v| f32::from(v) / 255.0)
}

fn mix(a: V3, b: V3, t: f32) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Rounded a little, so cells that barely change don't get sent again.
fn rgb(c: V3) -> Rgb {
    let q = |v: f32| ((v.clamp(0.0, 1.0) * 63.75).round() * 4.0).min(255.0) as u8;
    Rgb(q(c[0]), q(c[1]), q(c[2]))
}

impl Mood {
    /// Night in the album's colours: the accent for the sky and the rock,
    /// a pale touch of the second tone for the moon.
    pub fn new(theme: &Theme) -> Self {
        let (h, s, _) = theme.accent.to_hsl();
        let (h2, s2, _) = theme.secondary.to_hsl();
        // Richer than the accent, so the night has depth. Grey stays grey.
        let s = if s < 0.12 { s } else { (s * 1.45).min(0.92) };
        Self {
            top: v3(Rgb::from_hsl(h, s * 0.9, 0.085)),
            bottom: v3(Rgb::from_hsl(h, s * 0.85, 0.37)),
            rock: v3(Rgb::from_hsl(h, s, 0.72)),
            moon: v3(Rgb::from_hsl(h2, s2, 0.93)),
            base: v3(theme.base()),
        }
    }
}

/// Where the scene is seen from and how it looks right now.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Seconds travelled.
    pub time: f32,
    /// The moon's place across the screen (-1 left to 1 right) and how
    /// high it hangs.
    pub moon: (f32, f32),
    /// 0 while the scene assembles itself out of noise, 1 once it's there.
    pub arrived: f32,
    /// How high the horizon sits, from -1 at the bottom to 1 at the top.
    pub horizon: f32,
}

/// The valley's own horizon, just above the middle.
pub const HORIZON: f32 = 0.06;

/// One character of the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub symbol: &'static str,
    pub ink: Rgb,
    pub paper: Rgb,
}

/// The scene, `cols` by `rows`, row by row.
pub fn render(cols: u16, rows: u16, mood: &Mood, view: View) -> Vec<Glyph> {
    scene(cols, rows, mood, view, None)
}

/// The land under another sky: `sky` gives its colour at a place on the
/// screen, from 0 to 1 across and down. It has stars but no moon.
pub fn render_under(
    cols: u16,
    rows: u16,
    mood: &Mood,
    view: View,
    sky: &dyn Fn(f32, f32) -> Rgb,
) -> Vec<Glyph> {
    scene(cols, rows, mood, view, Some(sky))
}

fn scene(
    cols: u16,
    rows: u16,
    mood: &Mood,
    view: View,
    sky: Option<&dyn Fn(f32, f32) -> Rgb>,
) -> Vec<Glyph> {
    let (w, h) = (usize::from(cols), usize::from(rows));
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let map = &*LAND;
    // Cells are twice as tall as they are wide.
    let aspect = w as f32 / (h as f32 * 2.0);
    let z0 = view.time * SPEED;
    let x0 = (z0 * BEND).sin() * 1.8;
    let mut light = vec![[0.0f32; 3]; w * h];
    // Screen height (1 top, -1 bottom) of a row's middle.
    let up = |row: usize| 1.0 - (row as f32 * 2.0 + 1.0) / h as f32;

    for col in 0..w {
        let px = ((col as f32 * 2.0 + 1.0) / w as f32 - 1.0) * aspect;
        // The lowest row the land hasn't reached yet, counted from the
        // bottom of the screen.
        let mut free = h;
        let mut d = 1.2f32;
        while d < FAR && free > 0 {
            let (x, z) = (x0 + px / LENS * d, z0 + d);
            let ground = land(map, x, z);
            let py = (ground - EYE) * LENS / d + view.horizon;
            while free > 0 && up(free - 1) <= py {
                free -= 1;
                let e = 0.06 + 0.012 * d;
                let dx = land(map, x + e, z) - ground;
                let dz = land(map, x, z + e) - ground;
                let len = (dx * dx + dz * dz + e * e).sqrt();
                let n = [-dx / len, e / len, -dz / len];
                let sun = (n[0] * 0.757 + n[1] * 0.555 - n[2] * 0.353).max(0.0);
                // Layers of rock, from the height this row sees.
                let y = EYE + (up(free) - view.horizon) * d / LENS;
                let strata = if (y * 2.3).rem_euclid(1.0) > 0.45 {
                    1.0
                } else {
                    0.72
                };
                let rim = (1.0 - n[1]).max(0.0).powi(3) * 0.1;
                let lit = (0.13 + sun * 0.95) * strata;
                let c: V3 = std::array::from_fn(|i| mood.rock[i] * lit + mood.moon[i] * rim);
                let haze = mix(mood.bottom, mood.moon, 0.10);
                light[free * w + col] = mix(haze, c, (-d * 0.05).exp());
            }
            d += (d * 0.018).max(0.09);
        }
        for row in 0..free {
            let py = up(row);
            let climb = ((py - view.horizon) * 0.62).clamp(0.0, 1.0);
            if let Some(sky) = sky {
                let mut c = v3(sky(col as f32 / w as f32, row as f32 / h as f32));
                c = star(c, col, row, climb, view.time);
                light[row * w + col] = c;
                continue;
            }
            let mut c = mix(mood.bottom, mood.top, climb.powf(0.55));
            let (mx, my) = (px - view.moon.0 * aspect, py - view.moon.1);
            let away = (mx * mx + my * my).sqrt();
            let glow = (-away * 3.2).exp() * 0.34 + (-away * 1.1).exp() * 0.10;
            c = std::array::from_fn(|i| c[i] + mood.moon[i] * glow * 0.55);
            const RADIUS: f32 = 0.27;
            if away < RADIUS {
                let craters = noise(mx * 22.0 + 40.0, my * 22.0 + 40.0, 40);
                let edge = ((RADIUS - away) * 40.0).min(1.0);
                c = mix(c, mood.moon.map(|v| v * (0.70 + 0.28 * craters)), edge);
            } else {
                c = star(c, col, row, climb, view.time);
            }
            light[row * w + col] = c;
        }
    }

    if view.arrived < 1.0 {
        for (i, c) in light.iter_mut().enumerate() {
            let (row, col) = (i / w, i % w);
            let late = hash(col as i64 + 3, row as i64 + 71);
            let here = view.arrived * 1.7 - row as f32 / h as f32 * 0.7;
            if late > here {
                let spark = hash(col as i64 + (view.arrived * 24.0) as i64 * 31, row as i64);
                *c = mix(mood.top, mood.rock, if spark > 0.8 { 0.5 } else { 0.0 });
            }
        }
    }

    (0..w * h)
        .map(|i| {
            let (row, col) = (i / w, i % w);
            let s = light[i];
            let weight = s[0] * 0.34 + s[1] * 0.44 + s[2] * 0.22;
            let peak = s[0].max(s[1]).max(s[2]) * 0.62;
            let level = weight.max(peak).clamp(0.0, 0.999).powf(0.85);
            let symbol = RAMP[(level * RAMP.len() as f32) as usize];
            // The paper takes its colour from the cells around, so single
            // bright characters don't light up a whole block.
            let side = |r: usize, c: usize| light[r * w + c];
            let around = [
                side(row, col.saturating_sub(1)),
                side(row, (col + 1).min(w - 1)),
                side(row.saturating_sub(1), col),
                side((row + 1).min(h - 1), col),
            ];
            let paper: V3 = std::array::from_fn(|k| {
                let mean = around.iter().map(|a| a[k]).sum::<f32>() * 0.25;
                mood.base[k] + (s[k].min(mean * 1.15) - mood.base[k]) * 0.5
            });
            let ink = s.map(|v| (v * 1.25 + 0.03).min(1.0));
            Glyph {
                symbol,
                ink: rgb(ink),
                paper: rgb(paper),
            }
        })
        .collect()
}

/// The sky at a cell, with a star in a few of them.
fn star(c: V3, col: usize, row: usize, climb: f32, time: f32) -> V3 {
    if hash(col as i64 + 11, row as i64 + 5) <= 0.984 {
        return c;
    }
    let phase = hash(col as i64, row as i64) * 900.0;
    // Three steps of twinkle: enough to live, little to send.
    let twinkle = ((time * 1.2 + phase).sin() * 1.49).round() / 2.0;
    let star = 0.45 + 0.4 * twinkle.clamp(-0.5, 1.0);
    c.map(|v| v + star * (0.35 + climb))
}

/// The character for a brightness from 0 to 1, for other pictures drawn in
/// the same hand.
pub fn character(level: f32) -> &'static str {
    RAMP[((level.clamp(0.0, 0.999)) * RAMP.len() as f32) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::DEFAULT_ACCENT;

    fn view(time: f32) -> View {
        View {
            time,
            moon: (0.2, 0.55),
            arrived: 1.0,
            horizon: HORIZON,
        }
    }

    #[test]
    fn has_land_below_and_sky_above() {
        let mood = Mood::new(&Theme::new(DEFAULT_ACCENT, true));
        let scene = render(120, 40, &mood, view(0.0));
        assert_eq!(scene.len(), 120 * 40);
        let bright = |row: usize| {
            scene[row * 120..(row + 1) * 120]
                .iter()
                .map(|g| g.ink.luminance())
                .sum::<f32>()
        };
        assert!(bright(36) > bright(0), "the land is lit, the sky is dark");
    }

    #[test]
    fn holds_still_when_time_does_and_moves_when_it_moves() {
        let mood = Mood::new(&Theme::new(DEFAULT_ACCENT, true));
        let a = render(80, 24, &mood, view(5.0));
        assert_eq!(a, render(80, 24, &mood, view(5.0)));
        assert_ne!(a, render(80, 24, &mood, view(9.0)));
    }

    #[test]
    fn repeats_without_a_seam_and_draws_any_size() {
        let end = SIZE_Z as f32;
        assert!((height(4.0, 0.0) - height(4.0, end)).abs() < 0.05);
        let mood = Mood::new(&Theme::new(DEFAULT_ACCENT, true));
        for (w, h) in [(1, 1), (3, 40), (300, 4), (0, 5)] {
            let n = usize::from(w) * usize::from(h);
            assert_eq!(render(w, h, &mood, view(1e5)).len(), n);
        }
    }
}
