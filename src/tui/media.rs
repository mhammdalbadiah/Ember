//! Background loading for the player: cover art (download, decode, accent
//! colour, terminal encoding) and lyrics. Everything runs off the UI task
//! and reports back through one channel.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    widgets::Widget,
};
use ratatui_image::{Image, Resize, picker::Picker, protocol::Protocol};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    app::{ArtJob, ArtKey, ArtKind, VideoJob},
    art,
    color::Rgb,
    kitty::KittyImage,
    logo, lyrics,
    lyrics::Lyrics,
    palette, video,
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

/// A picture of two cells by one, for tests.
#[cfg(test)]
pub fn test_picture() -> Picture {
    let image = RgbaImage::new(2, 2);
    Picture::Kitty(KittyImage::new(&image, Size::new(2, 1), true))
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
    /// A song's looping video, picture by picture; empty when it couldn't be
    /// made.
    Video {
        job: VideoJob,
        pictures: Vec<Picture>,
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
    keep: Keep,
}

/// Where things are kept so they needn't be downloaded again.
#[derive(Debug, Clone)]
pub struct Keep {
    pub lyrics: PathBuf,
    pub videos: PathBuf,
}

/// Videos kept on disk, and the largest one worth downloading.
const VIDEOS_KEPT: usize = 40;
const VIDEO_BYTES: usize = 24 * 1024 * 1024;
/// Pixels a video may take in the terminal, all its pictures together.
const VIDEO_PIXELS: u64 = 26_000_000;

impl Media {
    /// `picker` is `None` when covers are turned off.
    /// `kitty_compression`: the terminal is known to inflate `o=z` images.
    pub fn new(
        tx: UnboundedSender<Loaded>,
        picker: Option<Picker>,
        kitty_compression: bool,
        keep: Keep,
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
            keep,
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
        // Real pixels can show more than Spotify's 640 px covers: ask its
        // image server for the original, and fall back to the usual one.
        // These come from Spotify's CDN, not the Web API, so they don't
        // count towards its rate limit.
        let original = self
            .graphics_protocol()
            .is_some()
            .then(|| original_cover_url(&url))
            .flatten();
        tokio::spawn(async move {
            let original = match original {
                Some(big) => match download(&http, &big).await {
                    Ok(bytes) => tokio::task::spawn_blocking(move || decode(&bytes))
                        .await
                        .ok()
                        .flatten(),
                    Err(e) => {
                        log::debug!("original cover unavailable, using 640 px: {e}");
                        None
                    }
                },
                None => None,
            };
            if let Some(cover) = original {
                let _ = tx.send(Loaded::Cover {
                    url,
                    cover: Some(cover),
                });
                return;
            }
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
            let font = picker.font_size();
            let (cells, native) = fit_cells(&cover.image, size, (font.width, font.height));
            let protocol = encode_still(&picker, kitty, &cover.image, cells, native);
            let shown = protocol.as_ref().map(Picture::size);
            let fade = match (shown, from) {
                (Some(shown), Some(from)) => fade_frames(&from.image, &cover.image)
                    .into_iter()
                    .filter_map(|frame| {
                        let frame = DynamicImage::ImageRgba8(frame);
                        encode_still(&picker, kitty, &frame, cells, native)
                    })
                    .filter(|p| p.size() == shown)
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
                ArtKind::Page => vec![page_cover(
                    &cover.image,
                    key.size,
                    picker.font_size(),
                    kitty.is_some(),
                )],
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
                    None if picker.protocol_type()
                        == ratatui_image::picker::ProtocolType::Halfblocks =>
                    {
                        let image = DynamicImage::ImageRgba8(image);
                        ratatui_image::protocol::halfblocks::Halfblocks::new(
                            half_block_pixels(&image, key.size),
                            key.size,
                        )
                        .ok()
                        .map(|h| Picture::Encoded(Protocol::Halfblocks(h)))
                    }
                    None => picker
                        .new_protocol(
                            DynamicImage::ImageRgba8(image),
                            key.size,
                            Resize::Scale(Some(FilterType::Lanczos3)),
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

    /// Download a song's video (or take it from disk) and cut it into
    /// pictures for the terminal.
    pub fn load_video(&self, job: VideoJob) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let (http, tx) = (self.http.clone(), self.tx.clone());
        let (dir, kitty) = (self.keep.videos.clone(), self.kitty);
        tokio::spawn(async move {
            let file = video_file(&http, &dir, &job.url).await;
            let size = job.size;
            let pictures = match file {
                Some(file) => {
                    tokio::task::spawn_blocking(move || encode_video(&file, size, &picker, kitty))
                        .await
                        .unwrap_or_default()
                }
                None => Vec::new(),
            };
            let _ = tx.send(Loaded::Video { job, pictures });
        });
    }

    pub fn fetch_lyrics(&self, track: TrackInfo) {
        let http = self.http.clone();
        let tx = self.tx.clone();
        let dir = self.keep.lyrics.clone();
        tokio::spawn(async move {
            let lyrics = lyrics::fetch(&http, &track, &dir).await;
            let _ = tx.send(Loaded::Lyrics {
                uri: track.uri,
                lyrics,
            });
        });
    }
}

/// The video at `url`, from `dir` when it was shown before.
async fn video_file(http: &reqwest::Client, dir: &Path, url: &str) -> Option<Vec<u8>> {
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(url.as_bytes())
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    let path = dir.join(format!("{name}.mp4"));
    if let Ok(file) = tokio::fs::read(&path).await {
        return Some(file);
    }
    let file = match download_up_to(http, url, VIDEO_BYTES).await {
        Ok(file) => file?,
        Err(e) => {
            log::debug!("video download failed: {e}");
            return None;
        }
    };
    let part = path.with_extension("part");
    let kept = async {
        tokio::fs::create_dir_all(dir).await?;
        tokio::fs::write(&part, &file).await?;
        tokio::fs::rename(&part, &path).await
    };
    if let Err(e) = kept.await {
        log::debug!("could not keep a video: {e}");
    }
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || drop_oldest(&dir, VIDEOS_KEPT));
    Some(file)
}

/// Download `url` unless it's bigger than `most`.
async fn download_up_to(
    http: &reqwest::Client,
    url: &str,
    most: usize,
) -> reqwest::Result<Option<Vec<u8>>> {
    let mut response = http
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;
    let mut file = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        file.extend_from_slice(&chunk);
        if file.len() > most {
            log::debug!("a video is over {most} bytes, so it's left out");
            return Ok(None);
        }
    }
    Ok(Some(file))
}

/// Keep the newest `keep` files in `dir`.
fn drop_oldest(dir: &Path, keep: usize) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = files
        .flatten()
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
}

/// A video's pictures at `size` cells, encoded for the terminal.
fn encode_video(file: &[u8], size: Size, picker: &Picker, kitty: Option<bool>) -> Vec<Picture> {
    let started = std::time::Instant::now();
    let (w, h) = (u32::from(size.width.max(1)), u32::from(size.height.max(1)));
    let font = picker.font_size();
    let cut = match kitty {
        Some(_) => video::Cut {
            shape: (w * u32::from(font.width), h * u32::from(font.height)),
            budget: VIDEO_PIXELS,
        },
        // Half blocks: two pixels a cell.
        None => video::Cut {
            shape: (w, h * 2),
            budget: u64::MAX,
        },
    };
    let Some(frames) = video::decode(file, cut) else {
        return Vec::new();
    };
    let pixels = frames.first().map(RgbaImage::dimensions);
    // Compressing takes a while: shared out across the cores.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().clamp(1, 8));
    let per = frames.len().div_ceil(threads).max(1);
    let encode = |frame: &RgbaImage| match kitty {
        Some(compress) => Some(Picture::Kitty(KittyImage::new(frame, size, compress))),
        None => {
            let frame = DynamicImage::ImageRgba8(frame.clone());
            ratatui_image::protocol::halfblocks::Halfblocks::new(
                half_block_pixels(&frame, size),
                size,
            )
            .ok()
            .map(|p| Picture::Encoded(Protocol::Halfblocks(p)))
        }
    };
    let pictures: Vec<Picture> = std::thread::scope(|scope| {
        let parts: Vec<_> = frames
            .chunks(per)
            .map(|part| scope.spawn(move || part.iter().filter_map(encode).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap_or_default())
            .collect()
    });
    log::info!(
        "video: {} pictures of {pixels:?} in {} ms",
        pictures.len(),
        started.elapsed().as_millis()
    );
    pictures
}

/// A cover for a page, cut square: pictures of playlists and artists come in
/// other shapes too.
fn page_cover(
    cover: &DynamicImage,
    size: Size,
    font: ratatui_image::FontSize,
    native: bool,
) -> RgbaImage {
    let (w, h) = (u32::from(size.width.max(1)), u32::from(size.height.max(1)));
    let (w, h) = if native {
        (w * u32::from(font.width), h * u32::from(font.height))
    } else {
        (w, h * 2)
    };
    let scale = (f64::from(PAGE_COVER_PIXELS) / f64::from(w.max(h))).min(1.0);
    let to = |n: u32| ((f64::from(n) * scale) as u32).max(1);
    cover
        .resize_to_fill(to(w), to(h), FilterType::Lanczos3)
        .to_rgba8()
}

/// Covers on pages are sent at most this many pixels across.
const PAGE_COVER_PIXELS: u32 = 1_200;

/// Covers are kept at most this big after decoding. Spotify's originals
/// can be 3000 px; nothing on screen needs more than this.
const COVER_PIXELS: u32 = 2048;
/// Kitty and iTerm2 covers are sent at most this many pixels across; the
/// terminal fits them to their cells.
const SENT_COVER_PIXELS: u32 = 2048;

/// The cells `image` fills inside `area` (keeping its shape), and its size
/// in screen pixels there.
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
    let pixels = ((pw.round() as u32).max(1), (ph.round() as u32).max(1));
    (cells, pixels)
}

/// `image` scaled down to fit `limit` (never up), with a sharp filter.
fn shrink_to(image: &DynamicImage, limit: (u32, u32)) -> DynamicImage {
    if image.width() <= limit.0 && image.height() <= limit.1 {
        return image.clone();
    }
    image.resize(limit.0.max(1), limit.1.max(1), FilterType::Lanczos3)
}

/// `pixels` scaled by `factor`, no bigger than [`SENT_COVER_PIXELS`] across.
fn capped(pixels: (u32, u32), factor: f32) -> (u32, u32) {
    let (w, h) = (pixels.0 as f32 * factor, pixels.1 as f32 * factor);
    let cap = (SENT_COVER_PIXELS as f32 / w.max(h)).min(1.0);
    (((w * cap) as u32).max(1), ((h * cap) as u32).max(1))
}

/// A still cover (or a fade frame) for `cells`, which is `native` screen
/// pixels, in the terminal's best protocol.
///
/// - kitty: sent at the screen's own resolution and scaled by the terminal
///   to its cells, so it's pixel-for-pixel on Retina screens too.
/// - iTerm2 / WezTerm: sized in cells, not pixels, and sent at twice the
///   reported size, because iTerm2 reports points on Retina screens.
/// - sixel: drawn pixel for pixel, so resized exactly, with Lanczos.
/// - half blocks: two pixels a cell, so the cover is shrunk straight to
///   that size (one clean resize, not two).
fn encode_still(
    picker: &Picker,
    kitty: Option<bool>,
    image: &DynamicImage,
    cells: Size,
    native: (u32, u32),
) -> Option<Picture> {
    use ratatui_image::{
        picker::ProtocolType,
        protocol::{halfblocks::Halfblocks, iterm2::Iterm2},
    };
    if let Some(compress) = kitty {
        let image = shrink_to(image, capped(native, 1.0)).to_rgba8();
        return Some(Picture::Kitty(KittyImage::new(&image, cells, compress)));
    }
    let encoded = match picker.protocol_type() {
        ProtocolType::Iterm2 if !picker.tmux_detected() => {
            let image = shrink_to(image, capped(native, 2.0));
            iterm2_inline(&image, cells).map(|data| {
                Protocol::ITerm2(Iterm2 {
                    data,
                    size: cells,
                    is_tmux: false,
                })
            })
        }
        ProtocolType::Halfblocks => {
            let image = half_block_pixels(image, cells);
            Halfblocks::new(image, cells).ok().map(Protocol::Halfblocks)
        }
        _ => picker
            .new_protocol(
                image.clone(),
                cells,
                Resize::Scale(Some(FilterType::Lanczos3)),
            )
            .inspect_err(|e| log::debug!("cover encoding failed: {e}"))
            .ok(),
    };
    encoded.map(Picture::Encoded)
}

/// The cover at two pixels a cell (one per half block), shrunk in one step
/// with a sharp filter: the general encoder resizes twice, which blurs.
fn half_block_pixels(image: &DynamicImage, cells: Size) -> DynamicImage {
    let (w, h) = (
        u32::from(cells.width).max(1),
        u32::from(cells.height).max(1) * 2,
    );
    image.resize_exact(w, h, FilterType::Lanczos3)
}

/// An iTerm2 inline image filling exactly `cells`: a JPEG for opaque
/// covers (a fraction of a PNG's size), else a PNG.
fn iterm2_inline(image: &DynamicImage, cells: Size) -> Option<String> {
    use base64::Engine as _;
    use std::fmt::Write as _;
    let mut bytes = Vec::new();
    let opaque = image.to_rgba8().pixels().all(|p| p.0[3] == 255);
    let written = if opaque {
        let rgb = DynamicImage::ImageRgb8(image.to_rgb8());
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
        rgb.write_with_encoder(encoder)
    } else {
        image.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
    };
    written
        .inspect_err(|e| log::debug!("cover encoding failed: {e}"))
        .ok()?;
    let (w, h) = (cells.width, cells.height);
    let mut seq = String::with_capacity(bytes.len() * 4 / 3 + 64 + usize::from(h) * 12);
    // Clear the cells first, as the general encoder does: WezTerm keeps
    // old text under transparent parts otherwise.
    if h == 1 {
        let _ = write!(seq, "\x1b[{w}X");
    } else {
        for _ in 0..h {
            let _ = write!(seq, "\x1b[{w}X\x1b[1B");
        }
        let _ = write!(seq, "\x1b[{h}A");
    }
    let _ = write!(
        seq,
        "\x1b]1337;File=inline=1;size={};width={w};height={h};preserveAspectRatio=0;doNotMoveCursor=1:",
        bytes.len()
    );
    base64::engine::general_purpose::STANDARD.encode_string(&bytes, &mut seq);
    seq.push('\x07');
    Some(seq)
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

/// Spotify's cover URLs name their size in the path: `ab67616d0000b273`
/// is 640 px, `ab67616d000082c1` the original upload (often 1400 px to
/// 3000 px). `None` for URLs that aren't a 640 or 300 px album cover.
fn original_cover_url(url: &str) -> Option<String> {
    const SIZES: [&str; 2] = ["ab67616d0000b273", "ab67616d00001e02"];
    const ORIGINAL: &str = "ab67616d000082c1";
    let (base, id) = url.rsplit_once('/')?;
    if !base.ends_with("i.scdn.co/image") {
        return None;
    }
    let size = SIZES.iter().find(|s| id.starts_with(**s))?;
    Some(format!("{base}/{ORIGINAL}{}", &id[size.len()..]))
}

fn decode(bytes: &[u8]) -> Option<Arc<Cover>> {
    let image = image::load_from_memory(bytes)
        .inspect_err(|e| log::debug!("cover decoding failed: {e}"))
        .ok()?;
    let image = shrink_to(&image, (COVER_PIXELS, COVER_PIXELS));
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
        assert_eq!(pixels, (1200, 1200), "the screen's own pixels");
        assert_eq!(capped(pixels, 1.0), (1200, 1200));
        assert_eq!(capped(pixels, 2.0), (2048, 2048));
        // A wide slot: the cover keeps its shape.
        let (cells, _) = fit_cells(&square, Size::new(100, 20), (10, 20));
        assert_eq!(cells, Size::new(40, 20));
    }

    #[test]
    fn original_cover_urls() {
        let id = "e8b066f70c206551210d902b";
        assert_eq!(
            original_cover_url(&format!("https://i.scdn.co/image/ab67616d0000b273{id}")),
            Some(format!("https://i.scdn.co/image/ab67616d000082c1{id}"))
        );
        assert_eq!(
            original_cover_url(&format!("https://i.scdn.co/image/ab67616d00001e02{id}")),
            Some(format!("https://i.scdn.co/image/ab67616d000082c1{id}"))
        );
        // Playlist mosaics, podcast art and other hosts stay as they are.
        assert_eq!(original_cover_url("https://mosaic.scdn.co/640/abc"), None);
        assert_eq!(
            original_cover_url(&format!("https://i.scdn.co/image/ab6765630000ba8a{id}")),
            None
        );
        assert_eq!(original_cover_url("https://img/spotify:track:a"), None);
    }

    #[test]
    fn half_block_covers_get_two_pixels_a_cell() {
        let picker = Picker::halfblocks();
        let square =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(640, 640, Rgba([200, 30, 30, 255])));
        let (cells, native) = fit_cells(&square, Size::new(40, 20), (10, 20));
        assert_eq!(cells, Size::new(40, 20));
        let picture = encode_still(&picker, None, &square, cells, native).expect("encoded");
        assert_eq!(picture.size(), cells);
        let pixels = half_block_pixels(&square, cells);
        assert_eq!((pixels.width(), pixels.height()), (40, 40));
    }

    #[test]
    fn iterm2_covers_are_sized_in_cells() {
        let square = DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 64, Rgba([1, 2, 3, 255])));
        let seq = iterm2_inline(&square, Size::new(30, 15)).expect("encoded");
        assert!(
            seq.contains("width=30;height=15;preserveAspectRatio=0"),
            "{seq:.200}"
        );
        assert!(seq.ends_with('\x07'));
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
