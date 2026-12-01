//! Background loading for the player: cover art (download, decode, accent
//! colour, terminal encoding) and lyrics. Everything runs off the UI task
//! and reports back through one channel.

use std::{sync::Arc, time::Duration};

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use ratatui::layout::Size;
use ratatui_image::{Resize, picker::Picker, protocol::Protocol};
use tokio::sync::mpsc::UnboundedSender;

use super::{color::Rgb, logo, lyrics, lyrics::Lyrics, palette};
use crate::engine::TrackInfo;

/// A decoded cover and the accent colour taken from it.
#[derive(Debug)]
pub struct Cover {
    pub image: DynamicImage,
    pub accent: Option<Rgb>,
}

/// Results of background work.
pub enum Loaded {
    Cover {
        url: String,
        cover: Option<Arc<Cover>>,
    },
    /// A cover encoded for the terminal at a size in cells, with the
    /// in-between frames of a cross-fade from the previous cover.
    Encoded {
        url: String,
        size: Size,
        protocol: Option<Protocol>,
        fade: Vec<Protocol>,
    },
    Lyrics {
        uri: String,
        lyrics: Lyrics,
    },
    /// The logo's animation frames encoded at a size in cells.
    Logo {
        size: Size,
        frames: Vec<Protocol>,
    },
}

pub struct Media {
    http: reqwest::Client,
    tx: UnboundedSender<Loaded>,
    picker: Option<Picker>,
}

impl Media {
    /// `picker` is `None` when covers are turned off.
    pub fn new(tx: UnboundedSender<Loaded>, picker: Option<Picker>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(6))
            .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { http, tx, picker }
    }

    pub fn covers_enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// Whether covers are drawn with real pixels (kitty, sixel, iTerm2)
    /// rather than coloured half blocks.
    pub fn graphics_protocol(&self) -> Option<&'static str> {
        use ratatui_image::picker::ProtocolType;
        match self.picker.as_ref()?.protocol_type() {
            ProtocolType::Halfblocks => None,
            ProtocolType::Sixel => Some("sixel"),
            ProtocolType::Kitty => Some("kitty"),
            ProtocolType::Iterm2 => Some("iTerm2"),
        }
    }

    pub fn fetch_cover(&self, url: String) {
        let http = self.http.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let cover = match download(&http, &url).await {
                Ok(bytes) => tokio::task::spawn_blocking(move || decode(&bytes))
                    .await
                    .ok()
                    .flatten(),
                Err(e) => {
                    log::debug!("cover download failed: {e}");
                    None
                }
            };
            let _ = tx.send(Loaded::Cover { url, cover });
        });
    }

    /// Encode `cover` at `size`. With `from`, also the frames that fade
    /// from that cover into this one.
    pub fn encode_cover(
        &self,
        url: String,
        cover: Arc<Cover>,
        size: Size,
        from: Option<Arc<Cover>>,
    ) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let encode = |image: DynamicImage, resize: Resize| {
                picker
                    .new_protocol(image, size, resize)
                    .inspect_err(|e| log::debug!("cover encoding failed: {e}"))
                    .ok()
            };
            // Scaled to fill the slot (small covers grow too), so the cover
            // and its fade frames, which are blended small, line up exactly.
            let protocol = encode(
                cover.image.clone(),
                Resize::Scale(Some(FilterType::CatmullRom)),
            );
            let same_size = protocol.as_ref().map(Protocol::size);
            let fade = match (same_size, from) {
                (Some(cells), Some(from)) => fade_frames(&from.image, &cover.image)
                    .into_iter()
                    .filter_map(|frame| {
                        encode(
                            DynamicImage::ImageRgba8(frame),
                            Resize::Scale(Some(FilterType::Triangle)),
                        )
                    })
                    .filter(|p| p.size() == cells)
                    .collect(),
                _ => Vec::new(),
            };
            let _ = tx.send(Loaded::Encoded {
                url,
                size,
                protocol,
                fade,
            });
        });
    }

    /// Encode the logo's frames (or just the first) for terminal graphics.
    pub fn encode_logo(&self, size: Size, background: Option<Rgb>, animated: bool) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let count = if animated { logo::FRAMES } else { 1 };
            let frames = logo::frames()[..count]
                .iter()
                .filter_map(|f| {
                    picker
                        .new_protocol(
                            logo::image(f, background),
                            size,
                            // Pixel art: scale up without smoothing.
                            Resize::Scale(Some(image::imageops::FilterType::Nearest)),
                        )
                        .inspect_err(|e| log::debug!("logo encoding failed: {e}"))
                        .ok()
                })
                .collect();
            let _ = tx.send(Loaded::Logo { size, frames });
        });
    }

    pub fn fetch_lyrics(&self, track: TrackInfo) {
        let http = self.http.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let lyrics = lyrics::fetch(&http, &track).await;
            let _ = tx.send(Loaded::Lyrics {
                uri: track.uri,
                lyrics,
            });
        });
    }
}

/// In-between frames of a cover cross-fade, not counting either end.
pub const FADE_FRAMES: usize = 5;
/// Frames are blended this small; they're on screen for a moment only.
const FADE_PIXELS: u32 = 320;

/// `from` blending into `to`, in [`FADE_FRAMES`] steps, at `to`'s shape.
fn fade_frames(from: &DynamicImage, to: &DynamicImage) -> Vec<RgbaImage> {
    let (w, h) = (to.width().max(1), to.height().max(1));
    let scale = (FADE_PIXELS as f32 / w.max(h) as f32).min(1.0);
    let (w, h) = (
        ((w as f32 * scale) as u32).max(1),
        ((h as f32 * scale) as u32).max(1),
    );
    let a = from.resize_exact(w, h, FilterType::Triangle).to_rgba8();
    let b = to.resize_exact(w, h, FilterType::Triangle).to_rgba8();
    (1..=FADE_FRAMES)
        .map(|i| blend(&a, &b, i as f32 / (FADE_FRAMES + 1) as f32))
        .collect()
}

fn blend(a: &RgbaImage, b: &RgbaImage, t: f32) -> RgbaImage {
    let mut out = a.clone();
    for (o, q) in out.pixels_mut().zip(b.pixels()) {
        for (c, d) in o.0.iter_mut().zip(q.0) {
            *c = (f32::from(*c) + (f32::from(d) - f32::from(*c)) * t).round() as u8;
        }
    }
    out
}

async fn download(http: &reqwest::Client, url: &str) -> reqwest::Result<Vec<u8>> {
    let response = http.get(url).send().await?.error_for_status()?;
    Ok(response.bytes().await?.to_vec())
}

fn decode(bytes: &[u8]) -> Option<Arc<Cover>> {
    let image = image::load_from_memory(bytes)
        .inspect_err(|e| log::debug!("cover decoding failed: {e}"))
        .ok()?;
    let accent = palette::accent(&image);
    Some(Arc::new(Cover { image, accent }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn fade_goes_from_one_cover_to_the_other() {
        let black = DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 255])));
        let white =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255])));
        let frames = fade_frames(&black, &white);
        assert_eq!(frames.len(), FADE_FRAMES);
        let greys: Vec<u8> = frames.iter().map(|f| f.get_pixel(5, 5).0[0]).collect();
        assert!(greys.windows(2).all(|w| w[0] < w[1]), "{greys:?}");
        assert!(greys[0] > 0 && greys[FADE_FRAMES - 1] < 255);
        // Blended at the new cover's size.
        assert_eq!(frames[0].dimensions(), (32, 32));
    }
}
