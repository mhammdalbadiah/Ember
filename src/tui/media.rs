//! Background loading for the player: cover art (download, decode, accent
//! colour, terminal encoding) and lyrics. Everything runs off the UI task
//! and reports back through one channel.

use std::{sync::Arc, time::Duration};

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    widgets::Widget,
};
use ratatui_image::{Image, Resize, picker::Picker, protocol::Protocol};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    app::{ArtJob, ArtKey, ArtKind},
    art,
    color::Rgb,
    kitty::KittyImage,
    logo, lyrics,
    lyrics::Lyrics,
    palette,
};
use crate::engine::TrackInfo;

/// A decoded cover and the accent colour taken from it.
#[derive(Debug)]
pub struct Cover {
    pub image: DynamicImage,
    pub accent: Option<Rgb>,
    /// The cover's second tone (a grey for black-and-white art).
    pub secondary: Rgb,
    /// For the Glass theme.
    pub backdrop: art::Backdrop,
}

/// An image ready to draw: from the general encoder, or the small
/// compressed kind Ember sends itself to kitty-speaking terminals.
pub enum Picture {
    Encoded(Protocol),
    Kitty(KittyImage),
}

impl Picture {
    pub fn size(&self) -> Size {
        match self {
            Picture::Encoded(p) => p.size(),
            Picture::Kitty(k) => k.size(),
        }
    }
}

impl Widget for &Picture {
    fn render(self, area: Rect, buf: &mut Buffer) {
        match self {
            Picture::Encoded(p) => Image::new(p).render(area, buf),
            Picture::Kitty(k) => k.render(area, buf),
        }
    }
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
        protocol: Option<Picture>,
        fade: Vec<Picture>,
    },
    Lyrics {
        uri: String,
        lyrics: Lyrics,
    },
    /// Theme art (see [`ArtKey`]); empty when it couldn't be made.
    Art {
        key: ArtKey,
        frames: Vec<Picture>,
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
    /// Kitty graphics: theme art goes out small, and compressed if `true`.
    kitty: Option<bool>,
}

impl Media {
    /// `picker` is `None` when covers are turned off.
    /// `kitty_compression`: the terminal is known to inflate `o=z` images.
    pub fn new(
        tx: UnboundedSender<Loaded>,
        picker: Option<Picker>,
        kitty_compression: bool,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(6))
            .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        let kitty = picker
            .as_ref()
            .filter(|p| p.protocol_type() == ratatui_image::picker::ProtocolType::Kitty)
            .map(|_| kitty_compression);
        Self {
            http,
            tx,
            picker,
            kitty,
        }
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
        let kitty = self.kitty;
        tokio::task::spawn_blocking(move || {
            let encode = |image: DynamicImage, resize: Resize| {
                picker
                    .new_protocol(image, size, resize)
                    .inspect_err(|e| log::debug!("cover encoding failed: {e}"))
                    .ok()
            };
            // Scaled to fill the slot (small covers grow too), so the cover
            // and its fade frames, which are blended small, line up exactly.
            let protocol = match kitty {
                Some(compress) => {
                    let font = picker.font_size();
                    let (fw, fh) = (font.width, font.height);
                    let (cells, pixels) = fit_cells(&cover.image, size, (fw, fh));
                    let image = cover
                        .image
                        .resize_exact(pixels.0, pixels.1, FilterType::CatmullRom)
                        .to_rgba8();
                    Some(Picture::Kitty(KittyImage::new(&image, cells, compress)))
                }
                None => encode(
                    cover.image.clone(),
                    Resize::Scale(Some(FilterType::CatmullRom)),
                )
                .map(Picture::Encoded),
            };
            let same_size = protocol.as_ref().map(Picture::size);
            let fade = match (same_size, from) {
                (Some(cells), Some(from)) => fade_frames(&from.image, &cover.image)
                    .into_iter()
                    .filter_map(|frame| match kitty {
                        Some(compress) => {
                            Some(Picture::Kitty(KittyImage::new(&frame, cells, compress)))
                        }
                        None => encode(
                            DynamicImage::ImageRgba8(frame),
                            Resize::Scale(Some(FilterType::Triangle)),
                        )
                        .filter(|p| p.size() == cells)
                        .map(Picture::Encoded),
                    })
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

    /// Make and encode theme art: the record's frames or a neighbour cover.
    pub fn encode_art(&self, job: ArtJob) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let kitty = self.kitty;
        tokio::task::spawn_blocking(move || {
            let ArtJob {
                key,
                cover,
                background,
                accent,
            } = job;
            if key.kind == ArtKind::Vinyl
                && let Some(compress) = kitty
            {
                // Two layers: the still record once, sharp, and the label
                // turning in its own small box of cells.
                let font = picker.font_size();
                let cells = (key.size.width, key.size.height);
                let layers = art::vinyl_layers(
                    &cover.image,
                    background,
                    accent,
                    cells,
                    (font.width, font.height),
                    art::VINYL_FRAMES,
                );
                let (lw, lh) = layers.label_cells;
                let label = Size::new(lw, lh);
                let mut frames = vec![Picture::Kitty(KittyImage::new(
                    &layers.disc,
                    key.size,
                    compress,
                ))];
                frames.extend(
                    layers
                        .label
                        .iter()
                        .map(|f| Picture::Kitty(KittyImage::new(f, label, compress))),
                );
                let _ = tx.send(Loaded::Art { key, frames });
                return;
            }
            let images = match key.kind {
                ArtKind::Vinyl => {
                    art::vinyl_frames(&cover.image, background, accent, art::VINYL_BLOCK_FRAMES)
                }
                ArtKind::Before | ArtKind::After => {
                    // The share of the cover that shows: cells are twice as
                    // tall as wide, so a square cover is 2h cells wide.
                    let visible = f32::from(key.size.width) / f32::from(key.size.height.max(1) * 2);
                    let left = key.kind == ArtKind::Before;
                    vec![art::side_cover(&cover.image, visible, left, background)]
                }
            };
            let frames = images
                .into_iter()
                .filter_map(|image| match kitty {
                    Some(compress) => {
                        Some(Picture::Kitty(KittyImage::new(&image, key.size, compress)))
                    }
                    None => picker
                        .new_protocol(
                            DynamicImage::ImageRgba8(image),
                            key.size,
                            Resize::Scale(Some(FilterType::Triangle)),
                        )
                        .inspect_err(|e| log::debug!("theme art encoding failed: {e}"))
                        .ok()
                        .map(Picture::Encoded),
                })
                .collect();
            let _ = tx.send(Loaded::Art { key, frames });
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

/// Kitty covers are sent at most this many pixels across; the terminal
/// scales them to their cells. Sharp on any screen, a fraction of the data.
const KITTY_COVER_PIXELS: u32 = 640;

/// The cells `image` fills inside `area` (keeping its shape), and the pixel
/// size to send it at.
fn fit_cells(image: &DynamicImage, area: Size, (fw, fh): (u16, u16)) -> (Size, (u32, u32)) {
    let (fw, fh) = (f32::from(fw.max(1)), f32::from(fh.max(1)));
    let (iw, ih) = (image.width().max(1) as f32, image.height().max(1) as f32);
    let (aw, ah) = (f32::from(area.width) * fw, f32::from(area.height) * fh);
    let scale = (aw / iw).min(ah / ih);
    let (pw, ph) = (iw * scale, ih * scale);
    let cells = Size::new(
        ((pw / fw).round() as u16).clamp(1, area.width.max(1)),
        ((ph / fh).round() as u16).clamp(1, area.height.max(1)),
    );
    let shrink = (KITTY_COVER_PIXELS as f32 / pw.max(ph)).min(1.0);
    let pixels = (((pw * shrink) as u32).max(1), ((ph * shrink) as u32).max(1));
    (cells, pixels)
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
    let palette = palette::palette(&image);
    let backdrop = art::Backdrop::new(&image);
    Some(Arc::new(Cover {
        image,
        accent: Some(palette.accent),
        secondary: palette.secondary,
        backdrop,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn kitty_covers_fill_their_cells_and_stay_small() {
        let square = DynamicImage::ImageRgba8(RgbaImage::new(640, 640));
        // A Retina screen: 20 x 40 pixel cells, a 60 x 30 cell slot.
        let (cells, pixels) = fit_cells(&square, Size::new(60, 30), (20, 40));
        assert_eq!(cells, Size::new(60, 30));
        assert_eq!(pixels, (640, 640));
        // A wide slot: the cover keeps its shape.
        let (cells, _) = fit_cells(&square, Size::new(100, 20), (10, 20));
        assert_eq!(cells, Size::new(40, 20));
    }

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
