//! Pick a palette from album art with k-means clustering.
//!
//! The art is shrunk to a few hundred pixels and clustered into a handful
//! of colours. The most vivid colour that covers a fair part of the cover
//! becomes the accent, and a second colour from elsewhere in the art (or a
//! soft grey tone of the accent) goes with it. Grey and black-and-white
//! covers get a silver accent and a grey second colour, so the player
//! matches them instead of forcing a bright colour on them.

use image::{DynamicImage, imageops::FilterType};

use super::color::Rgb;

const SAMPLE_SIZE: u32 = 40;
const CLUSTERS: usize = 6;
const ITERATIONS: usize = 12;
/// Ignore clusters smaller than this share of the cover.
const MIN_SHARE: f32 = 0.04;
/// Below this saturation a cover counts as grey.
const MIN_SATURATION: f32 = 0.18;

/// A cover's colours, already adjusted to read on Ember's dark background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Buttons, the progress bar, the line being sung.
    pub accent: Rgb,
    /// A second tone: gradients, secondary marks.
    pub secondary: Rgb,
    /// Whether the cover is grey or black and white.
    pub neutral: bool,
}

/// The palette for a cover.
pub fn palette(image: &DynamicImage) -> Palette {
    let small = image
        .resize_exact(SAMPLE_SIZE, SAMPLE_SIZE, FilterType::Triangle)
        .to_rgb8();
    let pixels: Vec<[f32; 3]> = small
        .pixels()
        .map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
        .collect();
    from_pixels(&pixels)
}

/// The accent colour for a cover (see [`palette`]).
#[cfg(test)]
pub fn accent(image: &DynamicImage) -> Option<Rgb> {
    let p = palette(image);
    (!p.neutral).then_some(p.accent)
}

fn from_pixels(pixels: &[[f32; 3]]) -> Palette {
    let clusters = kmeans(pixels, CLUSTERS, ITERATIONS);
    let total = pixels.len().max(1) as f32;
    // Sizeable clusters with their colour, saturation and share.
    let sizeable: Vec<(Rgb, f32, f32)> = clusters
        .into_iter()
        .filter(|(_, count)| *count as f32 / total >= MIN_SHARE)
        .map(|(centre, count)| {
            let rgb = to_rgb(centre);
            (rgb, rgb.to_hsl().1, count as f32 / total)
        })
        .collect();
    let vivid = sizeable
        .iter()
        .filter(|(_, s, _)| *s >= MIN_SATURATION)
        .map(|&(rgb, s, share)| {
            let (_, _, l) = rgb.to_hsl();
            // Vivid, mid-bright colours that cover more of the art score higher.
            let brightness = 1.0 - (l - 0.5).abs() * 2.0;
            (rgb, s * (0.3 + brightness) * share.sqrt())
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(rgb, _)| rgb);

    let Some(main) = vivid else {
        // Grey art: silver and slate, keeping a breath of any tint it has.
        let light = sizeable
            .iter()
            .max_by(|a, b| a.0.luminance().total_cmp(&b.0.luminance()))
            .map_or(Rgb(200, 200, 200), |c| c.0);
        let (h, s, _) = light.to_hsl();
        let s = s.min(0.10);
        return Palette {
            accent: Rgb::from_hsl(h, s, 0.80),
            secondary: Rgb::from_hsl(h, s, 0.56),
            neutral: true,
        };
    };
    let accent = main.readable_accent();
    let (main_hue, _, _) = main.to_hsl();
    // The second tone: the sizeable colour furthest round the colour wheel
    // from the accent, if it has some colour of its own; muted ones stay
    // muted. Otherwise a soft grey version of the accent.
    let secondary = sizeable
        .iter()
        .filter(|(rgb, s, _)| *s >= 0.10 && *rgb != main)
        .map(|&(rgb, _, share)| {
            let (h, _, _) = rgb.to_hsl();
            let turn = (h - main_hue).abs();
            let apart = turn.min(1.0 - turn) * 2.0;
            (rgb, apart * share.sqrt())
        })
        .filter(|(_, score)| *score > 0.06)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or_else(
            || {
                let (h, s, _) = accent.to_hsl();
                Rgb::from_hsl(h, s * 0.35, 0.62)
            },
            |(rgb, _)| {
                let (h, s, _) = rgb.to_hsl();
                Rgb::from_hsl(h, s.clamp(0.12, 0.75), 0.62)
            },
        );
    Palette {
        accent,
        secondary,
        neutral: false,
    }
}

/// Lloyd's algorithm with deterministic seeds (luminance quantiles), so the
/// same cover always gives the same colour. Returns centres with their sizes.
fn kmeans(pixels: &[[f32; 3]], k: usize, iterations: usize) -> Vec<([f32; 3], usize)> {
    if pixels.is_empty() || k == 0 {
        return Vec::new();
    }
    let mut sorted = pixels.to_vec();
    sorted.sort_by(|a, b| luma(a).total_cmp(&luma(b)));
    let mut centres: Vec<[f32; 3]> = (0..k)
        .map(|i| sorted[(i * 2 + 1) * sorted.len() / (k * 2)])
        .collect();

    let mut assignment = vec![0usize; pixels.len()];
    for _ in 0..iterations {
        let mut changed = false;
        for (slot, p) in assignment.iter_mut().zip(pixels) {
            let nearest = nearest(&centres, p);
            changed |= *slot != nearest;
            *slot = nearest;
        }
        let mut sums = vec![[0f32; 3]; k];
        let mut counts = vec![0usize; k];
        for (&c, p) in assignment.iter().zip(pixels) {
            counts[c] += 1;
            for ch in 0..3 {
                sums[c][ch] += p[ch];
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                centres[c] = sums[c].map(|s| s / counts[c] as f32);
            }
        }
        if !changed {
            break;
        }
    }

    let mut counts = vec![0usize; k];
    for &c in &assignment {
        counts[c] += 1;
    }
    centres.into_iter().zip(counts).collect()
}

fn nearest(centres: &[[f32; 3]], p: &[f32; 3]) -> usize {
    let dist = |c: &[f32; 3]| (0..3).map(|i| (c[i] - p[i]).powi(2)).sum::<f32>();
    centres
        .iter()
        .enumerate()
        .min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)))
        .map_or(0, |(i, _)| i)
}

fn luma(p: &[f32; 3]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

fn to_rgb(p: [f32; 3]) -> Rgb {
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    Rgb(c(p[0]), c(p[1]), c(p[2]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb as Px, RgbImage};

    fn cover(f: impl Fn(u32, u32) -> [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(64, 64, |x, y| Px(f(x, y))))
    }

    #[test]
    fn picks_the_vivid_colour_over_dark_background() {
        // Mostly near-black with a red block.
        let img = cover(|x, y| {
            if x < 24 && y < 24 {
                [220, 30, 30]
            } else {
                [12, 12, 14]
            }
        });
        let accent = accent(&img).expect("an accent");
        let (h, _, _) = accent.to_hsl();
        assert!(!(0.05..=0.95).contains(&h), "expected red, got {accent:?}");
    }

    #[test]
    fn grey_cover_gets_silver_and_slate() {
        let img = cover(|x, _| {
            let v = (x * 4) as u8;
            [v, v, v]
        });
        assert_eq!(accent(&img), None);
        let p = palette(&img);
        assert!(p.neutral);
        assert!(p.accent.to_hsl().1 <= 0.1, "{:?}", p.accent);
        assert!(p.accent.luminance() > p.secondary.luminance());
    }

    #[test]
    fn two_colour_cover_gives_both() {
        // Red and blue halves.
        let img = cover(|x, _| if x < 32 { [210, 40, 40] } else { [40, 60, 200] });
        let p = palette(&img);
        assert!(!p.neutral);
        let (a, _, _) = p.accent.to_hsl();
        let (b, _, _) = p.secondary.to_hsl();
        let turn = (a - b).abs();
        assert!(
            turn.min(1.0 - turn) > 0.25,
            "{:?} {:?}",
            p.accent,
            p.secondary
        );
    }

    #[test]
    fn deterministic() {
        let img = cover(|x, y| [(x * 3) as u8, (y * 3) as u8, 120]);
        assert_eq!(accent(&img), accent(&img));
    }

    #[test]
    fn kmeans_separates_two_colours() {
        let mut pixels = vec![[255.0, 0.0, 0.0]; 50];
        pixels.extend(vec![[0.0, 0.0, 255.0]; 50]);
        let clusters = kmeans(&pixels, 2, 10);
        let mut sizes: Vec<usize> = clusters.iter().map(|c| c.1).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![50, 50]);
    }
}
