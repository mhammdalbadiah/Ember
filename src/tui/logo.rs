//! The teal coal logo (`assets/logo-teal/coal.txt`), animated: the flames
//! flicker and the glowing coal ends pulse.
//!
//! The 64x64 pixel grid uses glow levels `1`–`6` (deep teal to white-cyan)
//! and coal shades `a`–`d`/`k`. Each frame shifts glow levels with smooth
//! waves; the loop is seamless because every wave completes a whole number
//! of cycles per loop.

use std::{f32::consts::TAU, sync::LazyLock, time::Duration};

use image::{DynamicImage, RgbaImage};

use super::color::Rgb;

const GRID: &str = include_str!("../../assets/logo-teal/coal.txt");
pub const SIZE: usize = 64;
pub const FRAMES: usize = 16;
pub const FRAME_TIME: Duration = Duration::from_millis(110);
/// Rows above this are flames; below are coals.
const FLAME_BOTTOM: usize = 19;

/// One frame: `SIZE * SIZE` pixels, row by row; `None` is transparent.
pub type Frame = Vec<Option<Rgb>>;

/// Palette from `assets/logo-teal/README.md`.
fn colour(c: char) -> Option<Rgb> {
    Some(Rgb::hex(match c {
        'k' => 0x050A0C,
        'a' => 0x10191C,
        'b' => 0x1C2A2F,
        'c' => 0x2C3E44,
        'd' => 0x45606A,
        '1' => 0x063A40,
        '2' => 0x0A7A7E,
        '3' => 0x12BDB4,
        '4' => 0x4FF0E2,
        '5' => 0xB4FFF8,
        '6' => 0xF2FFFE,
        _ => return None,
    }))
}

fn grid() -> Vec<Vec<char>> {
    GRID.lines()
        .map(|l| {
            let mut row: Vec<char> = l.chars().take(SIZE).collect();
            row.resize(SIZE, '.');
            row
        })
        .chain(std::iter::repeat(vec!['.'; SIZE]))
        .take(SIZE)
        .collect()
}

/// All animation frames, built once.
pub fn frames() -> &'static [Frame] {
    static FRAMES_CACHE: LazyLock<Vec<Frame>> =
        LazyLock::new(|| (0..FRAMES).map(|i| build_frame(&grid(), i)).collect());
    &FRAMES_CACHE
}

/// Which frame to show after `elapsed`.
pub fn frame_index(elapsed: Duration) -> usize {
    (elapsed.as_millis() / FRAME_TIME.as_millis()) as usize % FRAMES
}

fn build_frame(grid: &[Vec<char>], index: usize) -> Frame {
    let t = index as f32 / FRAMES as f32 * TAU;
    let mut out = Vec::with_capacity(SIZE * SIZE);
    for y in 0..SIZE {
        for x in 0..SIZE {
            out.push(pixel(grid, x, y, t));
        }
    }
    out
}

fn pixel(grid: &[Vec<char>], x: usize, y: usize, t: f32) -> Option<Rgb> {
    if y < FLAME_BOTTOM {
        // Flames dance: each column rises and falls, and burns brighter or dimmer.
        let lift = (2.0 * t + x as f32 * 0.55).sin();
        let source_y = if lift > 0.35 { y + 1 } else { y };
        let c = grid[source_y.min(SIZE - 1)][x];
        let glow = (3.0 * t + x as f32 * 0.9 + y as f32 * 0.3).sin();
        return shift(c, glow.round() as i32, 1);
    }
    // Coal ends breathe slowly, in a wave across the pile.
    let c = grid[y][x];
    let wave = (t + (x as f32 + y as f32) * 0.12).sin();
    shift(c, (wave * 1.2).round() as i32, 2)
}

/// Move a glow level by `delta`, never below `floor`. Coal is unchanged.
fn shift(c: char, delta: i32, floor: i32) -> Option<Rgb> {
    match c.to_digit(10) {
        Some(level) if level as i32 >= floor => {
            let level = (level as i32 + delta).clamp(floor, 6) as u32;
            colour(char::from_digit(level, 10).unwrap_or('1'))
        }
        _ => colour(c),
    }
}

/// A frame shrunk by `factor` (1, 2 or 4) for half blocks. Each block takes
/// its most common colour (the brightest on a tie), which keeps pixel art
/// crisp where averaging would blur it. A block is transparent when most of
/// its pixels are.
pub fn scaled(frame: &Frame, factor: usize) -> (usize, Vec<Option<Rgb>>) {
    let factor = factor.clamp(1, SIZE);
    let side = SIZE / factor;
    let mut out = Vec::with_capacity(side * side);
    let mut counts: Vec<(Rgb, u32)> = Vec::with_capacity(factor * factor);
    for by in 0..side {
        for bx in 0..side {
            counts.clear();
            let mut opaque = 0;
            for y in by * factor..(by + 1) * factor {
                for x in bx * factor..(bx + 1) * factor {
                    if let Some(c) = frame[y * SIZE + x] {
                        opaque += 1;
                        match counts.iter_mut().find(|(k, _)| *k == c) {
                            Some((_, n)) => *n += 1,
                            None => counts.push((c, 1)),
                        }
                    }
                }
            }
            let visible = opaque * 2 >= factor * factor && opaque > 0;
            out.push(
                visible
                    .then(|| {
                        counts
                            .iter()
                            .max_by(|a, b| {
                                a.1.cmp(&b.1)
                                    .then(a.0.luminance().total_cmp(&b.0.luminance()))
                            })
                            .map(|(c, _)| *c)
                    })
                    .flatten(),
            );
        }
    }
    (side, out)
}

/// A frame as an image for terminal graphics, optionally on a solid background.
pub fn image(frame: &Frame, background: Option<Rgb>) -> DynamicImage {
    let img = RgbaImage::from_fn(SIZE as u32, SIZE as u32, |x, y| {
        match (frame[y as usize * SIZE + x as usize], background) {
            (Some(Rgb(r, g, b)), _) | (None, Some(Rgb(r, g, b))) => image::Rgba([r, g, b, 255]),
            (None, None) => image::Rgba([0, 0, 0, 0]),
        }
    });
    DynamicImage::ImageRgba8(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_complete_and_animate() {
        let frames = frames();
        assert_eq!(frames.len(), FRAMES);
        assert!(frames.iter().all(|f| f.len() == SIZE * SIZE));
        assert_ne!(frames[0], frames[FRAMES / 2], "frames should differ");
        // Coal pixels never change.
        let g = grid();
        for (i, row) in g.iter().enumerate().skip(FLAME_BOTTOM) {
            for (x, &c) in row.iter().enumerate() {
                if c.is_ascii_alphabetic() {
                    assert!(frames.iter().all(|f| f[i * SIZE + x] == colour(c)));
                }
            }
        }
    }

    #[test]
    fn frame_index_loops() {
        assert_eq!(frame_index(Duration::ZERO), 0);
        assert_eq!(frame_index(FRAME_TIME * FRAMES as u32), 0);
        assert_eq!(frame_index(FRAME_TIME * 3), 3);
    }

    #[test]
    fn scaling_keeps_the_shape() {
        let (side, pixels) = scaled(&frames()[0], 2);
        assert_eq!(side, 32);
        let opaque = pixels.iter().filter(|p| p.is_some()).count();
        assert!(opaque > 300 && opaque < 1024, "{opaque}");
        // Corners are background.
        assert_eq!(pixels[0], None);
    }

    #[test]
    fn image_has_alpha_unless_background_given() {
        let frame = &frames()[0];
        let clear = image(frame, None).to_rgba8();
        assert_eq!(clear.get_pixel(0, 0)[3], 0);
        let solid = image(frame, Some(Rgb(1, 2, 3))).to_rgba8();
        assert_eq!(solid.get_pixel(0, 0).0, [1, 2, 3, 255]);
    }
}
