//! Song videos: a silent MP4 of a few seconds, decoded and cut into the
//! pictures the terminal shows in turn.
//!
//! All of it is plain Rust, so nothing has to be installed. A video is
//! decoded once, straight to the size it's shown at. After that the terminal
//! holds every picture, and playing it costs no more than the turning record.

use std::ops::Range;

use image::{RgbImage, RgbaImage, buffer::ConvertBuffer, imageops};
use rusty_h264_common::YuvFrame;
use rusty_h264_decoder::Decoder;

/// Pictures a second. The videos are slow, so this looks smooth.
const FPS: u32 = 15;
/// The longest video, and the largest picture, worth decoding.
const LONGEST_MS: u64 = 20_000;
const LARGEST: usize = 2_160;
const MOST_SAMPLES: usize = 1_500;

/// How long each picture stays.
pub const FRAME_MS: u32 = 1_000 / FPS;

/// The size and shape to cut a video to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    /// Screen pixels it covers; it's cropped to this shape.
    pub shape: (u32, u32),
    /// The most pixels a picture may have, given how many there are.
    pub budget: u64,
}

/// The picture to show `position_ms` into the song, so the video stops
/// with the music.
pub fn frame_at(position_ms: u32, frames: usize) -> usize {
    (position_ms / FRAME_MS) as usize % frames.max(1)
}

/// Decode `file` into pictures. `None` when it isn't a video Ember can show.
pub fn decode(file: &[u8], cut: Cut) -> Option<Vec<RgbaImage>> {
    let mp4 = re_mp4::Mp4::read_bytes(file)
        .inspect_err(|e| log::debug!("video: not an MP4: {e}"))
        .ok()?;
    let track = mp4
        .tracks()
        .values()
        .find(|t| t.kind == Some(re_mp4::TrackKind::Video))?;
    if track.samples.is_empty() || track.samples.len() > MOST_SAMPLES {
        return None;
    }
    let config = Config::read(&track.raw_codec_config(&mp4)?)?;
    let ms = |ticks: i64| ticks.max(0) as u64 * 1_000 / track.timescale.max(1);

    // Each picture's place in the video, in the order they're shown: a file
    // keeps them in the order they decode.
    let mut shown: Vec<(u64, usize)> = track
        .samples
        .iter()
        .enumerate()
        .map(|(i, s)| (ms(s.composition_timestamp), i))
        .collect();
    shown.sort_unstable();
    let start = shown[0].0;
    let last = track.samples.last()?;
    let end = ms(last.decode_timestamp + last.duration as i64)
        .max(shown.last()?.0 - start + 1)
        .min(LONGEST_MS);
    let count = (end / u64::from(FRAME_MS)).max(1);
    let wanted: Vec<usize> = (0..count)
        .map(|k| {
            let at = start + k * u64::from(FRAME_MS);
            let next = shown.partition_point(|(t, _)| *t <= at);
            shown[next.saturating_sub(1)].1
        })
        .collect();

    let mut decoder = Decoder::new();
    let mut parts: Vec<Option<RgbaImage>> = vec![None; track.samples.len()];
    let mut stream = config.sets.clone();
    // Decoding goes one by one; shrinking is shared out across the cores.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().clamp(1, 8));
    let mut batch = Vec::with_capacity(threads);
    let mut shrink = |batch: &mut Vec<(usize, YuvFrame)>| {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = batch
                .drain(..)
                .map(|(i, frame)| (i, scope.spawn(move || picture(&frame, cut, count))))
                .collect();
            for (i, job) in jobs {
                parts[i] = job.join().ok().flatten();
            }
        });
    };
    for (i, sample) in track.samples.iter().enumerate() {
        config.unpack(file.get(range(sample))?, &mut stream)?;
        let frame = decoder
            .decode(&stream)
            .inspect_err(|e| log::debug!("video: {e:?}"))
            .ok()?;
        stream.clear();
        if let Some(frame) = frame
            && wanted.contains(&i)
        {
            batch.push((i, frame));
            if batch.len() == threads {
                shrink(&mut batch);
            }
        }
    }
    shrink(&mut batch);
    let frames: Vec<RgbaImage> = wanted.iter().filter_map(|i| parts[*i].clone()).collect();
    (frames.len() * 2 > wanted.len()).then_some(frames)
}

fn range(sample: &re_mp4::Sample) -> Range<usize> {
    let start = sample.offset as usize;
    start..start.saturating_add(sample.size as usize)
}

/// The decoder's settings from the MP4 (its `avcC` box).
struct Config {
    /// Bytes in front of every unit that give its length.
    length: usize,
    /// The parameter sets, ready for the decoder.
    sets: Vec<u8>,
}

/// What the decoder wants in front of every unit.
const MARK: [u8; 4] = [0, 0, 0, 1];

impl Config {
    fn read(raw: &[u8]) -> Option<Config> {
        let length = usize::from(raw.get(4)? & 3) + 1;
        let mut rest = raw.get(5..)?;
        let mut sets = Vec::new();
        for mask in [0x1f, 0xff] {
            let count = rest.first()? & mask;
            rest = &rest[1..];
            for _ in 0..count {
                let size = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
                sets.extend(MARK);
                sets.extend(rest.get(2..2 + size)?);
                rest = &rest[2 + size..];
            }
        }
        Some(Config { length, sets })
    }

    /// Add a sample's units to `out`, each with a mark instead of its length.
    fn unpack(&self, mut sample: &[u8], out: &mut Vec<u8>) -> Option<()> {
        while sample.len() > self.length {
            let (head, rest) = sample.split_at(self.length);
            let size = head.iter().fold(0, |n, b| n << 8 | usize::from(*b));
            out.extend(MARK);
            out.extend(rest.get(..size)?);
            sample = &rest[size..];
        }
        Some(())
    }
}

/// The largest part of `size` in the shape of `shape`, in the middle.
fn crop(size: (usize, usize), shape: (u32, u32)) -> (Range<usize>, Range<usize>) {
    let (w, h) = (size.0 as f64, size.1 as f64);
    let ratio = f64::from(shape.0.max(1)) / f64::from(shape.1.max(1));
    let (cw, ch) = if w / h > ratio {
        (h * ratio, h)
    } else {
        (w, w / ratio)
    };
    let middle = |all: usize, part: f64| {
        let part = (part.round() as usize).clamp(1, all);
        let from = (all - part) / 2;
        from..from + part
    };
    (middle(size.0, cw), middle(size.1, ch))
}

/// One decoded picture, cropped and shrunk.
fn picture(frame: &YuvFrame, cut: Cut, count: u64) -> Option<RgbaImage> {
    let (w, h) = (frame.width, frame.height);
    if w == 0 || h == 0 || w > LARGEST || h > LARGEST {
        return None;
    }
    let half = w.div_ceil(2);
    if frame.y.len() < w * h || frame.u.len().min(frame.v.len()) < half * h.div_ceil(2) {
        return None;
    }
    let (columns, rows) = crop((w, h), cut.shape);
    let mut rgb = RgbImage::new(columns.len() as u32, rows.len() as u32);
    // The usual colours of a video this size (BT.709 from 720 up, else 601).
    let (rv, gu, gv, bu) = if w.max(h) >= 720 {
        (1.793, 0.213, 0.533, 2.112)
    } else {
        (1.596, 0.392, 0.813, 2.017)
    };
    for (y, line) in rows.zip(rgb.chunks_exact_mut(columns.len() * 3)) {
        for (x, pixel) in columns.clone().zip(line.as_chunks_mut::<3>().0) {
            let l = (f32::from(frame.y[y * w + x]) - 16.0) * 1.164;
            let at = y / 2 * half + x / 2;
            let u = f32::from(frame.u[at]) - 128.0;
            let v = f32::from(frame.v[at]) - 128.0;
            // `as` keeps these between 0 and 255.
            pixel[0] = (l + rv * v) as u8;
            pixel[1] = (l - gu * u - gv * v) as u8;
            pixel[2] = (l + bu * u) as u8;
        }
    }
    let (w, h) = fitted((rgb.width(), rgb.height()), cut, count);
    let small = if (w, h) == rgb.dimensions() {
        rgb
    } else {
        imageops::thumbnail(&rgb, w, h)
    };
    Some(small.convert())
}

/// The size to send a picture at: no bigger than the video, the screen or
/// this picture's share of the budget.
fn fitted(size: (u32, u32), cut: Cut, count: u64) -> (u32, u32) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let share = (cut.budget / count.max(1)) as f64;
    let scale = (share / (w * h))
        .sqrt()
        .min(f64::from(cut.shape.1) / h)
        .min(1.0);
    let to = |n: f64| ((n * scale).round() as u32).max(1);
    (to(w), to(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two seconds, 90 by 160: a white square going down over blue, made
    /// with B-frames as phones and studios do.
    const CLIP: &[u8] = include_bytes!("../../tests/data/clip.mp4");

    const CUT: Cut = Cut {
        shape: (90, 160),
        budget: u64::MAX,
    };

    /// How far down the white square is.
    fn square(image: &RgbaImage) -> f32 {
        let rows: Vec<u32> = image
            .enumerate_pixels()
            .filter(|(_, _, p)| p.0[0] > 180)
            .map(|(_, y, _)| y)
            .collect();
        rows.iter().sum::<u32>() as f32 / rows.len().max(1) as f32
    }

    #[test]
    fn decodes_in_the_order_things_happen() {
        let frames = decode(CLIP, CUT).unwrap();
        assert!((29..=31).contains(&frames.len()), "{}", frames.len());
        assert_eq!(frames[0].dimensions(), (90, 160));
        let down: Vec<f32> = frames.iter().map(square).collect();
        assert!(down.windows(2).all(|w| w[0] < w[1]), "{down:?}");
        let sky = frames[0].get_pixel(2, 150).0;
        assert!(sky[2] > 180 && sky[0] < 60, "blue, not {sky:?}");
    }

    #[test]
    fn crops_and_shrinks() {
        let cut = Cut {
            shape: (40, 40),
            budget: u64::MAX,
        };
        assert_eq!(decode(CLIP, cut).unwrap()[0].dimensions(), (40, 40));
        let tight = Cut {
            budget: 30 * 45 * 80,
            ..CUT
        };
        let size = decode(CLIP, tight).unwrap()[0].dimensions();
        assert!(size.0 <= 46 && size.1 <= 81, "{size:?}");
        assert_eq!(crop((90, 160), (1, 1)), (0..90, 35..125));
        assert_eq!(crop((160, 90), (1, 1)), (35..125, 0..90));
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(decode(b"", CUT).is_none());
        assert!(decode(b"not a video at all", CUT).is_none());
        for cut_at in [100, CLIP.len() / 2, CLIP.len() - 200] {
            // Whatever comes out, it mustn't bring Ember down.
            let _ = decode(&CLIP[..cut_at], CUT);
        }
        let mut noisy = CLIP.to_vec();
        for i in (1_000..noisy.len()).step_by(97) {
            noisy[i] ^= 0x5a;
        }
        let _ = decode(&noisy, CUT);
    }

    #[test]
    fn loops_and_stops_with_the_song() {
        assert_eq!(frame_at(0, 30), 0);
        assert_eq!(frame_at(FRAME_MS * 31, 30), 1);
        assert_eq!(frame_at(5, 0), 0);
    }
}
