//! Pick an accent colour from album art with k-means clustering.
//!
//! The art is shrunk to a few hundred pixels, clustered into a handful of
//! colours, and the most vivid colour that covers a fair part of the cover
//! wins. Grey or nearly monochrome covers return `None`, so the default
//! accent is kept.

use image::{DynamicImage, imageops::FilterType};

use super::color::Rgb;

const SAMPLE_SIZE: u32 = 40;
const CLUSTERS: usize = 6;
const ITERATIONS: usize = 12;
/// Ignore clusters smaller than this share of the cover.
const MIN_SHARE: f32 = 0.04;
/// Below this saturation a cover counts as grey.
const MIN_SATURATION: f32 = 0.18;

/// The accent colour for a cover, already adjusted to be readable.
pub fn accent(image: &DynamicImage) -> Option<Rgb> {
    let small = image
        .resize_exact(SAMPLE_SIZE, SAMPLE_SIZE, FilterType::Triangle)
        .to_rgb8();
    let pixels: Vec<[f32; 3]> = small
        .pixels()
        .map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
        .collect();
    dominant_vivid(&pixels).map(Rgb::readable_accent)
}

/// The most vivid sizeable cluster centre in `pixels`.
fn dominant_vivid(pixels: &[[f32; 3]]) -> Option<Rgb> {
    let clusters = kmeans(pixels, CLUSTERS, ITERATIONS);
    let total = pixels.len().max(1) as f32;
    clusters
        .into_iter()
        .filter(|(_, count)| *count as f32 / total >= MIN_SHARE)
        .map(|(centre, count)| {
            let rgb = to_rgb(centre);
            let (_, s, l) = rgb.to_hsl();
            // Vivid, mid-bright colours that cover more of the art score higher.
            let brightness = 1.0 - (l - 0.5).abs() * 2.0;
            let score = s * (0.3 + brightness) * (count as f32 / total).sqrt();
            (rgb, s, score)
        })
        .filter(|(_, s, _)| *s >= MIN_SATURATION)
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(rgb, _, _)| rgb)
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
    fn grey_cover_has_no_accent() {
        let img = cover(|x, _| {
            let v = (x * 4) as u8;
            [v, v, v]
        });
        assert_eq!(accent(&img), None);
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
