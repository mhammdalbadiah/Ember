//! Pictures made from the album art for the themes: the spinning record
//! (Vinyl), the covers either side (Flow) and the blurred backdrop (Glass).
//! All of it runs on a blocking thread, never on the UI.

use std::f32::consts::{PI, TAU};

use image::{DynamicImage, Rgba, RgbaImage, imageops::FilterType};

use super::color::Rgb;

/// One slow turn of the record, about 7.5 RPM.
pub const VINYL_TURN_MS: u32 = 8_000;
/// Frames in a turn with kitty graphics: 24 a second, under 2° apart.
pub const VINYL_FRAMES: usize = 192;
/// Frames in a turn for half blocks, which can't show finer steps.
pub const VINYL_BLOCK_FRAMES: usize = 72;
/// The turning label is sent at most this many pixels across. It's in
/// motion, so the terminal scaling it up a little doesn't show, and it
/// keeps a whole turn to a few megabytes.
const LABEL_PIXELS: f32 = 288.0;
/// The still record (grooves, tonearm) is sent at most this big: sharp
/// on a Retina screen.
const DISC_PIXELS: f32 = 1_200.0;
/// The record for half blocks and other protocols, drawn at this size.
const SMALL_PIXELS: f32 = 280.0;
/// Flow's neighbouring covers are drawn this small.
const SIDE_PIXELS: u32 = 240;
/// Glass's backdrop: a tiny blurred copy of the cover, stretched.
const BACKDROP: (u32, u32) = (24, 12);
/// The label's radius, as a share of the record's.
const LABEL: f32 = 0.42;
/// The smooth, glossy band between the label and the grooves reaches at
/// least this far out. It always covers the corners of the label's box, so
/// the box never shows.
const LEAD_OUT: f32 = 0.66;

/// The frame of `frames` to show `position_ms` into a song, so the record
/// turns with the music and stops when it's paused.
pub fn vinyl_frame(position_ms: u32, frames: usize) -> usize {
    let turn = u64::from(position_ms % VINYL_TURN_MS);
    (turn * frames as u64 / u64::from(VINYL_TURN_MS)) as usize % frames.max(1)
}

/// The record drawn as two kitty images: the still record filling `cells`
/// at the screen's own resolution, and the label turning in a box of
/// cells at its centre (see [`label_cells`]).
pub struct VinylLayers {
    pub disc: RgbaImage,
    pub label: Vec<RgbaImage>,
    pub label_cells: (u16, u16),
}

/// The box of cells, centred in a `cells`-sized record, that holds its
/// label. It has the record's parity so it sits exactly in the middle.
pub fn label_cells(cells: (u16, u16), font: (u16, u16)) -> (u16, u16) {
    let (fw, fh) = (f32::from(font.0.max(1)), f32::from(font.1.max(1)));
    let (cw, ch) = (cells.0.max(1), cells.1.max(1));
    let radius = (f32::from(cw) * fw).min(f32::from(ch) * fh) / 2.0;
    let label = radius * LABEL;
    let fit = |cell: f32, total: u16| {
        let mut n = ((2.0 * label + 2.0) / cell).ceil() as u16;
        if n % 2 != total % 2 {
            n += 1;
        }
        n.min(total)
    };
    (fit(fw, cw), fit(fh, ch))
}

/// The two layers of a record with `cover` as its label, for a record of
/// `cells` with cells of `font` pixels.
pub fn vinyl_layers(
    cover: &DynamicImage,
    background: Option<Rgb>,
    accent: Rgb,
    cells: (u16, u16),
    font: (u16, u16),
    frames: usize,
) -> VinylLayers {
    let (fw, fh) = (f32::from(font.0.max(1)), f32::from(font.1.max(1)));
    let full = (
        f32::from(cells.0.max(1)) * fw,
        f32::from(cells.1.max(1)) * fh,
    );
    let label_cells = label_cells(cells, font);
    let boxed = (f32::from(label_cells.0) * fw, f32::from(label_cells.1) * fh);
    let origin = ((full.0 - boxed.0) / 2.0, (full.1 - boxed.1) / 2.0);

    let disc_scale = (DISC_PIXELS / full.0.max(full.1)).min(1.0);
    let label_scale = (LABEL_PIXELS / boxed.0.max(boxed.1)).min(1.0);
    let radius = full.0.min(full.1) / 2.0 - 1.0;
    let corner = (boxed.0 * boxed.0 + boxed.1 * boxed.1).sqrt() / 2.0;
    let lead_out = (corner / radius + 0.03).max(LEAD_OUT);
    let record = Record::new(cover, background, accent, full, label_scale, lead_out);
    let disc = record.render((0.0, 0.0), full, disc_scale, 0.0);
    // A couple of hundred frames: shared out across the cores.
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 8);
    let per = frames.div_ceil(threads).max(1);
    let label = std::thread::scope(|scope| {
        let record = &record;
        let parts: Vec<_> = (0..frames)
            .step_by(per)
            .map(|start| {
                scope.spawn(move || {
                    (start..(start + per).min(frames))
                        .map(|frame| {
                            let angle = TAU * frame as f32 / frames as f32;
                            record.render(origin, boxed, label_scale, angle)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap_or_default())
            .collect()
    });
    VinylLayers {
        disc,
        label,
        label_cells,
    }
}

/// Whole frames of the record, small, for half blocks, sixel and iTerm2.
pub fn vinyl_frames(
    cover: &DynamicImage,
    background: Option<Rgb>,
    accent: Rgb,
    frames: usize,
) -> Vec<RgbaImage> {
    let full = (SMALL_PIXELS, SMALL_PIXELS);
    let record = Record::new(cover, background, accent, full, 1.0, LEAD_OUT);
    (0..frames.max(1))
        .map(|frame| {
            let angle = TAU * frame as f32 / frames.max(1) as f32;
            record.render((0.0, 0.0), full, 1.0, angle)
        })
        .collect()
}

/// A record laid out in a box of `size` pixels (the screen's own), drawn
/// on demand at any scale and any turn of the label.
struct Record {
    centre: (f32, f32),
    radius: f32,
    label: f32,
    lead_out: f32,
    /// The cover, square, `2 * label * art_scale` pixels across.
    art: RgbaImage,
    art_scale: f32,
    ring: Rgb,
    background: Option<Rgb>,
    arm: Tonearm,
}

struct Tonearm {
    pivot: (f32, f32),
    elbow: (f32, f32),
    needle: (f32, f32),
    head: (f32, f32),
    width: f32,
}

impl Record {
    fn new(
        cover: &DynamicImage,
        background: Option<Rgb>,
        accent: Rgb,
        size: (f32, f32),
        art_scale: f32,
        lead_out: f32,
    ) -> Self {
        let centre = (size.0 / 2.0, size.1 / 2.0);
        let radius = size.0.min(size.1) / 2.0 - 1.0;
        let label = radius * LABEL;
        let across = ((label * 2.0 * art_scale).ceil() as u32).max(2);
        let art = cover
            .resize_to_fill(across, across, FilterType::Lanczos3)
            .to_rgba8();
        // The tonearm, in the square the record sits in: it rests on the
        // outer grooves, well clear of the label's box.
        let d = radius * 2.0;
        let at = |x: f32, y: f32| (centre.0 - radius + x * d, centre.1 - radius + y * d);
        let needle = at(0.80, 0.72);
        let elbow = at(0.94, 0.46);
        Self {
            centre,
            radius,
            label,
            lead_out,
            art,
            art_scale,
            ring: accent.mix(Rgb(0, 0, 0), 0.35),
            background,
            arm: Tonearm {
                pivot: at(0.91, 0.09),
                elbow,
                needle,
                head: lerp(needle, elbow, 0.15),
                width: d / 280.0,
            },
        }
    }

    /// The part of the record from `origin`, `size` across (both in screen
    /// pixels), at `scale` image pixels per screen pixel, with the label
    /// turned by `angle`.
    fn render(&self, origin: (f32, f32), size: (f32, f32), scale: f32, angle: f32) -> RgbaImage {
        let w = ((size.0 * scale).round() as u32).max(1);
        let h = ((size.1 * scale).round() as u32).max(1);
        let (sx, sy) = (size.0 / w as f32, size.1 / h as f32);
        let (sin, cos) = angle.sin_cos();
        RgbaImage::from_fn(w, h, |x, y| {
            let p = (
                origin.0 + (x as f32 + 0.5) * sx,
                origin.1 + (y as f32 + 0.5) * sy,
            );
            self.pixel(p, sx.max(sy), sin, cos)
        })
    }

    /// One pixel `px` screen pixels across, centred on `p`.
    fn pixel(&self, p: (f32, f32), px: f32, sin: f32, cos: f32) -> Rgba<u8> {
        let (dx, dy) = (p.0 - self.centre.0, p.1 - self.centre.1);
        let r = (dx * dx + dy * dy).sqrt();
        // How much of this pixel each edge covers, for smooth circles.
        let inside = |edge: f32| ((edge - r) / px + 0.5).clamp(0.0, 1.0);
        let on_record = inside(self.radius);
        let mut colour = Rgb(0, 0, 0);
        let mut alpha = 0.0;
        if on_record > 0.0 {
            let n = r / self.radius;
            let theta = dy.atan2(dx);
            // Light from the top left, staying put while the record turns.
            let sheen = (2.0 * (theta + 2.35)).cos().max(0.0).powi(14);
            let vinyl = if n < self.lead_out {
                // The glossy lead-out: no grooves, a soft sheen.
                let v = 21.0 + sheen * 22.0 * n;
                Rgb(v as u8, v as u8, (v + 2.0) as u8)
            } else {
                // Fine grooves, finer than a pixel on small screens, so they
                // fade to an even tone there instead of shimmering.
                let rings = 150.0;
                let detail = (1.0 - px * rings / self.radius / 2.0).clamp(0.0, 1.0);
                let groove = (n * rings * TAU).sin() * 3.0 * detail;
                // A few wider gaps between the tracks.
                let gap = ((n - self.lead_out) * 9.0).fract();
                let track = if gap < 0.04 { -4.0 } else { 0.0 };
                let v = 19.0 + groove + track + sheen * 36.0 * n;
                let v = v.clamp(0.0, 255.0);
                Rgb(v as u8, v as u8, (v + 2.0).min(255.0) as u8)
            };
            // The label's rim, a thin ring in the accent colour.
            let rim = self.label + self.radius * 0.022;
            let on_rim = inside(rim);
            colour = vinyl.mix(self.ring, on_rim);
            let on_label = inside(self.label);
            if on_label > 0.0 {
                let art = if r < self.radius * 0.028 {
                    Rgb(8, 8, 10) // The spindle hole.
                } else {
                    // Turn the art the other way to turn the record clockwise.
                    let u = (dx * cos + dy * sin + self.label) * self.art_scale;
                    let v = (-dx * sin + dy * cos + self.label) * self.art_scale;
                    let lit = sheen * 0.10 * n / LABEL;
                    sample(&self.art, u, v).mix(Rgb(255, 255, 255), lit)
                };
                colour = colour.mix(art, on_label);
            }
            alpha = on_record;
        }
        if let Some((arm, cover)) = self.arm.at(p, px) {
            colour = colour.mix(arm, cover);
            alpha = f32::max(alpha, cover);
        }
        paint(self.background, colour, alpha)
    }
}

impl Tonearm {
    /// The tonearm's colour at `p`, and how much of the pixel it covers.
    fn at(&self, p: (f32, f32), px: f32) -> Option<(Rgb, f32)> {
        let w = self.width;
        // Most of the record is nowhere near it.
        let reach = 16.0 * w + px;
        let (lo_x, hi_x) = (
            self.needle.0.min(self.pivot.0),
            self.elbow.0.max(self.pivot.0),
        );
        if p.0 < lo_x - reach
            || p.0 > hi_x + reach
            || p.1 < self.pivot.1 - reach
            || p.1 > self.needle.1 + reach
        {
            return None;
        }
        let arm = Rgb(200, 202, 208);
        let dark = Rgb(66, 68, 74);
        let d_arm = segment_distance(p, self.pivot, self.elbow).min(segment_distance(
            p,
            self.elbow,
            self.needle,
        ));
        let d_head = segment_distance(p, self.needle, self.head);
        let d_pivot = distance(p, self.pivot);
        let mut found = None;
        for (d, width, c) in [
            (d_pivot, 15.0 * w, dark),
            (d_arm, 2.4 * w, arm),
            (d_head, 5.0 * w, arm),
            (d_pivot, 8.0 * w, arm),
        ] {
            let a = ((width - d) / px + 0.5).clamp(0.0, 1.0);
            if a > 0.0 {
                found = Some(match found {
                    Some((under, cover)) => (Rgb::mix(under, c, a), f32::max(cover, a)),
                    None => (c, a),
                });
            }
        }
        found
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
        let frames = vinyl_frames(&checker(), Some(bg), Rgb(255, 0, 128), 36);
        assert_eq!(frames.len(), 36);
        let c = SMALL_PIXELS as u32 / 2;
        // The label moves between frames; the grooves don't.
        assert_ne!(
            frames[0].get_pixel(c + 30, c + 10),
            frames[3].get_pixel(c + 30, c + 10)
        );
        assert_eq!(frames[0].get_pixel(c, 12), frames[5].get_pixel(c, 12));
        // Outside the record is the background.
        assert_eq!(frames[0].get_pixel(2, c * 2 - 3).0, [14, 15, 18, 255]);
    }

    #[test]
    fn layers_line_up_at_the_screens_resolution() {
        let bg = Rgb(14, 15, 18);
        // A 40x20 cell record with Retina-sized cells.
        let cells = (40, 20);
        let font = (16, 34);
        let layers = vinyl_layers(&checker(), Some(bg), Rgb(255, 0, 128), cells, font, 8);
        assert_eq!(layers.disc.dimensions(), (640, 680), "native pixels");
        let (lw, lh) = layers.label_cells;
        assert_eq!((lw % 2, lh % 2), (0, 0), "centred exactly");
        assert_eq!(layers.label.len(), 8);
        let frame = &layers.label[0];
        assert!(frame.width().max(frame.height()) <= LABEL_PIXELS as u32);
        // The box's corners are plain lead-out vinyl, the same in every
        // frame and the same as the still record under them.
        let corner = |i: &RgbaImage| i.get_pixel(1, 1).0;
        assert_eq!(corner(&layers.label[0]), corner(&layers.label[4]));
        let ox = (u32::from(cells.0 - lw) / 2) * u32::from(font.0);
        let oy = (u32::from(cells.1 - lh) / 2) * u32::from(font.1);
        let under = layers.disc.get_pixel(ox + 3, oy + 3).0;
        let over = corner(frame);
        for i in 0..3 {
            assert!(under[i].abs_diff(over[i]) <= 2, "{under:?} vs {over:?}");
        }
    }

    #[test]
    fn label_box_stays_near_the_label() {
        for (cells, font) in [
            ((40, 20), (16, 34)),
            ((24, 12), (8, 17)),
            ((60, 30), (10, 20)),
        ] {
            let (lw, lh) = label_cells(cells, font);
            let radius = (f32::from(cells.0 * font.0)).min(f32::from(cells.1 * font.1)) / 2.0;
            let half = (f32::from(lw * font.0) / 2.0, f32::from(lh * font.1) / 2.0);
            let corner = (half.0 * half.0 + half.1 * half.1).sqrt();
            // The glossy band covers the corners without eating the grooves.
            assert!(corner < radius * 0.8, "{cells:?} {font:?}");
            assert!(half.0.min(half.1) > radius * LABEL);
        }
    }

    #[test]
    fn record_frame_follows_the_song() {
        assert_eq!(vinyl_frame(0, VINYL_FRAMES), 0);
        assert_eq!(vinyl_frame(VINYL_TURN_MS, VINYL_FRAMES), 0);
        assert_eq!(
            vinyl_frame(VINYL_TURN_MS / 2, VINYL_FRAMES),
            VINYL_FRAMES / 2
        );
        assert!(vinyl_frame(u32::MAX, 7) < 7);
        // Slow, and smooth: at least 24 frames a second.
        const { assert!(VINYL_TURN_MS >= 6_000) };
        const { assert!(VINYL_FRAMES as u32 * 1000 / VINYL_TURN_MS >= 24) };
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
