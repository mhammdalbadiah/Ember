//! Pictures made from the album art for the themes: the spinning record
//! (Vinyl), the covers either side (Flow) and the blurred backdrop (Glass).
//! All of it runs on a blocking thread, never on the UI.

use std::f32::consts::{PI, TAU};

use image::{DynamicImage, Rgba, RgbaImage, imageops::FilterType};

use super::color::Rgb;

/// Frames in one turn of the record.
pub const VINYL_FRAMES: usize = 36;
/// How long each frame shows: a slow, calm turn every 5.8 s (about 10 RPM),
/// 10° a step.
pub const VINYL_FRAME_MS: u32 = 160;
/// The record is drawn at this size, then scaled to its cells.
const VINYL_PIXELS: u32 = 280;
/// Flow's neighbouring covers are drawn this small.
const SIDE_PIXELS: u32 = 240;
/// Glass's backdrop: a tiny blurred copy of the cover, stretched.
const BACKDROP: (u32, u32) = (24, 12);

/// The frame of the record to show `position_ms` into a song, so it turns
/// with the music and stops when it's paused.
pub fn vinyl_frame(position_ms: u32) -> usize {
    (position_ms / VINYL_FRAME_MS) as usize % VINYL_FRAMES
}

/// One turn of a record with `cover` as its label, on `background`
/// (transparent when `None`).
pub fn vinyl_frames(cover: &DynamicImage, background: Option<Rgb>, accent: Rgb) -> Vec<RgbaImage> {
    let size = VINYL_PIXELS;
    let centre = (size as f32 - 1.0) / 2.0;
    let radius = size as f32 / 2.0 - 1.0;
    let label = radius * 0.42;
    let art = cover
        .resize_to_fill(
            (label * 2.0) as u32,
            (label * 2.0) as u32,
            FilterType::Triangle,
        )
        .to_rgba8();
    let ring = accent.mix(Rgb(0, 0, 0), 0.35);

    // Everything that doesn't turn: grooves, the sheen (light stays put
    // while the record spins), the label's rim and the tonearm.
    let mut still = RgbaImage::from_fn(size, size, |x, y| {
        let (dx, dy) = (x as f32 - centre, y as f32 - centre);
        let r = (dx * dx + dy * dy).sqrt();
        let edge = (radius - r + 0.5).clamp(0.0, 1.0);
        if edge <= 0.0 {
            return paint(background, Rgb(0, 0, 0), 0.0);
        }
        let colour = if r < label {
            Rgb(0, 0, 0) // Filled per frame.
        } else if r < label + 3.0 {
            ring
        } else {
            let groove = (r * 1.3).sin() * 4.0
                + if (r as u32).is_multiple_of(9) {
                    -5.0
                } else {
                    0.0
                };
            let theta = dy.atan2(dx);
            let sheen = (2.0 * (theta - 0.8)).cos().max(0.0).powi(18) * 34.0 * (r / radius);
            let v = (19.0 + groove + sheen).clamp(0.0, 255.0) as u8;
            Rgb(v, v, v.saturating_add(2))
        };
        paint(background, colour, edge)
    });
    draw_tonearm(&mut still, background);

    (0..VINYL_FRAMES)
        .map(|frame| {
            let angle = TAU * frame as f32 / VINYL_FRAMES as f32;
            let (sin, cos) = angle.sin_cos();
            let mut image = still.clone();
            let lo = (centre - label).floor().max(0.0) as u32;
            let hi = ((centre + label).ceil() as u32).min(size - 1);
            for y in lo..=hi {
                for x in lo..=hi {
                    let (dx, dy) = (x as f32 - centre, y as f32 - centre);
                    let r = (dx * dx + dy * dy).sqrt();
                    if r >= label {
                        continue;
                    }
                    let colour = if r < radius * 0.03 {
                        Rgb(10, 10, 12) // The spindle hole.
                    } else {
                        // Turn the art the other way to turn the record clockwise.
                        let u = dx * cos + dy * sin + label;
                        let v = -dx * sin + dy * cos + label;
                        sample(&art, u, v)
                    };
                    image.put_pixel(x, y, paint(background, colour, 1.0));
                }
            }
            image
        })
        .collect()
}

/// A pale tonearm resting on the outer grooves, pivoting at the top right.
fn draw_tonearm(image: &mut RgbaImage, background: Option<Rgb>) {
    let s = image.width() as f32;
    let pivot = (s * 0.90, s * 0.10);
    let needle = (s * 0.79, s * 0.71);
    let elbow = (s * 0.93, s * 0.46);
    let arm = Rgb(196, 198, 204);
    let dark = Rgb(70, 72, 78);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let p = (x as f32, y as f32);
            let d_arm = segment_distance(p, pivot, elbow).min(segment_distance(p, elbow, needle));
            let d_head = segment_distance(p, needle, lerp(needle, elbow, 0.16));
            let d_pivot = distance(p, pivot);
            let mut colour = None;
            let mut cover = 0.0f32;
            for (d, width, c) in [
                (d_arm, 2.6, arm),
                (d_head, 5.5, arm),
                (d_pivot, 15.0, dark),
                (d_pivot, 8.0, arm),
            ] {
                let a = (width - d + 0.5).clamp(0.0, 1.0);
                if a > 0.0 {
                    colour = Some(c);
                    cover = cover.max(a);
                }
            }
            if let Some(c) = colour {
                let under = image.get_pixel(x, y).0;
                let under_rgb = Rgb(under[0], under[1], under[2]);
                let alpha = f32::from(under[3]) / 255.0;
                let mixed = under_rgb.mix(c, cover);
                let a = alpha.max(cover);
                *image.get_pixel_mut(x, y) = match background {
                    Some(_) => Rgba([mixed.0, mixed.1, mixed.2, 255]),
                    None => Rgba([mixed.0, mixed.1, mixed.2, (a * 255.0) as u8]),
                };
            }
        }
    }
}

/// Flow's neighbour: the outer `visible` share of `cover`, darkened, as if
/// the rest were tucked behind the cover in the middle. `left` keeps the
/// left part (the song before), otherwise the right (the song after).
pub fn side_cover(
    cover: &DynamicImage,
    visible: f32,
    left: bool,
    background: Option<Rgb>,
) -> RgbaImage {
    let full = cover
        .resize_to_fill(SIDE_PIXELS, SIDE_PIXELS, FilterType::Triangle)
        .to_rgba8();
    let width = ((SIDE_PIXELS as f32 * visible.clamp(0.05, 1.0)) as u32).max(1);
    let x0 = if left { 0 } else { SIDE_PIXELS - width };
    RgbaImage::from_fn(width, SIDE_PIXELS, |x, y| {
        let p = full.get_pixel(x0 + x, y).0;
        // Darker towards the middle cover, like it casts a shadow.
        let towards_middle = if left { x } else { width - 1 - x } as f32 / width as f32;
        let dim = 0.42 + 0.22 * towards_middle;
        let base = background.unwrap_or(Rgb(0, 0, 0));
        let c = Rgb(p[0], p[1], p[2]).mix(base, dim);
        match background {
            Some(_) => Rgba([c.0, c.1, c.2, 255]),
            None => Rgba([p[0], p[1], p[2], ((1.0 - dim) * 255.0) as u8]),
        }
    })
}

/// A tiny, heavily blurred copy of the cover for Glass to stretch across
/// the screen.
#[derive(Debug, Clone)]
pub struct Backdrop {
    width: u32,
    height: u32,
    pixels: Vec<Rgb>,
}

impl Backdrop {
    pub fn new(cover: &DynamicImage) -> Self {
        let (width, height) = BACKDROP;
        let small = cover
            .resize_exact(width * 2, height * 2, FilterType::Triangle)
            .blur(4.0)
            .resize_exact(width, height, FilterType::Triangle)
            .to_rgb8();
        let pixels = small.pixels().map(|p| Rgb(p[0], p[1], p[2])).collect();
        Self {
            width,
            height,
            pixels,
        }
    }

    /// The colour at `(x, y)`, each from 0 to 1.
    pub fn at(&self, x: f32, y: f32) -> Rgb {
        let fx = (x.clamp(0.0, 1.0) * (self.width - 1) as f32).max(0.0);
        let fy = (y.clamp(0.0, 1.0) * (self.height - 1) as f32).max(0.0);
        let (x0, y0) = (fx as u32, fy as u32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let get = |x: u32, y: u32| self.pixels[(y * self.width + x) as usize];
        let (tx, ty) = (fx.fract(), fy.fract());
        let top = get(x0, y0).mix(get(x1, y0), tx);
        let bottom = get(x0, y1).mix(get(x1, y1), tx);
        top.mix(bottom, ty)
    }
}

/// Bars for Wave: `count` heights from 0 to 1 at `t` seconds into the song.
/// Ember can't hear the audio (Spotify plays it), so the bars are a lively
/// pattern that keeps to a steady beat and falls quiet when paused.
pub fn wave_bars(count: usize, t: f32, seed: u64, playing: bool) -> Vec<f32> {
    (0..count)
        .map(|i| {
            if !playing {
                return 0.06 + 0.04 * hash01(seed, i as u64);
            }
            let x = i as f32 / count.max(1) as f32;
            let phase = hash01(seed, i as u64) * TAU;
            let speed = 0.6 + hash01(seed ^ 0x9E37, i as u64) * 1.6;
            // A beat around 120 BPM that every bar shares.
            let beat = (1.0 - ((t * 2.0).fract())).powi(3);
            // Lower bars (left) carry more weight, like a real spectrum.
            let tilt = 1.0 - x * 0.45;
            let wobble = 0.5 + 0.5 * (t * speed * PI + phase).sin();
            let ripple = 0.5 + 0.5 * (t * 1.3 - x * 6.0).sin();
            (0.12 + tilt * (0.42 * wobble + 0.26 * ripple + 0.22 * beat * wobble)).clamp(0.04, 1.0)
        })
        .collect()
}

fn hash01(seed: u64, i: u64) -> f32 {
    let mut z = seed.wrapping_add(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

fn paint(background: Option<Rgb>, colour: Rgb, alpha: f32) -> Rgba<u8> {
    match background {
        Some(bg) => {
            let c = bg.mix(colour, alpha);
            Rgba([c.0, c.1, c.2, 255])
        }
        None => Rgba([colour.0, colour.1, colour.2, (alpha * 255.0) as u8]),
    }
}

/// Bilinear sample of `image` at `(u, v)` pixels.
fn sample(image: &RgbaImage, u: f32, v: f32) -> Rgb {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let u = u.clamp(0.0, w - 1.001);
    let v = v.clamp(0.0, h - 1.001);
    let (x0, y0) = (u as u32, v as u32);
    let (tx, ty) = (u.fract(), v.fract());
    let get = |x: u32, y: u32| {
        let p = image.get_pixel(x, y).0;
        Rgb(p[0], p[1], p[2])
    };
    let top = get(x0, y0).mix(get(x0 + 1, y0), tx);
    let bottom = get(x0, y0 + 1).mix(get(x0 + 1, y0 + 1), tx);
    top.mix(bottom, ty)
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn lerp(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let len = abx * abx + aby * aby;
    let t = if len == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / len).clamp(0.0, 1.0)
    };
    distance(p, lerp(a, b, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_fn(64, 64, |x, y| {
            if (x / 8 + y / 8) % 2 == 0 {
                Rgba([255, 40, 40, 255])
            } else {
                Rgba([40, 40, 255, 255])
            }
        }))
    }

    #[test]
    fn record_turns_and_keeps_its_corners_clear() {
        let bg = Rgb(14, 15, 18);
        let frames = vinyl_frames(&checker(), Some(bg), Rgb(255, 0, 128));
        assert_eq!(frames.len(), VINYL_FRAMES);
        let c = VINYL_PIXELS / 2;
        // The label moves between frames; the grooves don't.
        assert_ne!(
            frames[0].get_pixel(c + 30, c + 10),
            frames[3].get_pixel(c + 30, c + 10)
        );
        assert_eq!(frames[0].get_pixel(c, 12), frames[5].get_pixel(c, 12));
        // Outside the record is the background.
        assert_eq!(
            frames[0].get_pixel(2, VINYL_PIXELS - 3).0,
            [14, 15, 18, 255]
        );
    }

    #[test]
    fn record_frame_follows_the_song() {
        assert_eq!(vinyl_frame(0), 0);
        let turn = VINYL_FRAME_MS * VINYL_FRAMES as u32;
        assert_eq!(vinyl_frame(turn), 0);
        assert_eq!(vinyl_frame(turn / 2), VINYL_FRAMES / 2);
        // Slow: a turn takes more than five seconds.
        assert!(turn > 5_000);
    }

    #[test]
    fn side_cover_shows_the_outer_part() {
        let left = side_cover(&checker(), 0.25, true, Some(Rgb(0, 0, 0)));
        assert_eq!(left.dimensions(), (60, SIDE_PIXELS));
        let right = side_cover(&checker(), 0.25, false, None);
        assert_eq!(right.dimensions(), (60, SIDE_PIXELS));
        assert!(right.get_pixel(5, 5).0[3] < 255);
    }

    #[test]
    fn backdrop_blends_smoothly() {
        let b = Backdrop::new(&checker());
        let a = b.at(0.0, 0.0);
        let z = b.at(1.0, 1.0);
        let mid = b.at(0.5, 0.5);
        // Blurred: nowhere near the pure checker colours.
        assert!(mid.0 < 230 && mid.2 < 230, "{mid:?}");
        let _ = (a, z);
    }

    #[test]
    fn bars_stay_in_range_and_rest_when_paused() {
        let bars = wave_bars(40, 12.3, 7, true);
        assert!(bars.iter().all(|b| (0.0..=1.0).contains(b)));
        let quiet = wave_bars(40, 12.3, 7, false);
        assert!(quiet.iter().all(|b| *b < 0.11));
        assert_ne!(wave_bars(40, 1.0, 7, true), wave_bars(40, 1.4, 7, true));
    }
}
