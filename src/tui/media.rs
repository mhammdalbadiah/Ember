//! Background loading for the player: cover art (download, decode, accent
//! colour, terminal encoding) and lyrics. Everything runs off the UI task
//! and reports back through one channel.

use std::{sync::Arc, time::Duration};

use image::DynamicImage;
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
    /// A cover encoded for the terminal at a size in cells.
    Encoded {
        url: String,
        size: Size,
        protocol: Option<Protocol>,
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

    pub fn encode_cover(&self, url: String, cover: Arc<Cover>, size: Size) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let protocol = picker
                .new_protocol(
                    cover.image.clone(),
                    size,
                    Resize::Fit(Some(image::imageops::FilterType::CatmullRom)),
                )
                .inspect_err(|e| log::debug!("cover encoding failed: {e}"))
                .ok();
            let _ = tx.send(Loaded::Encoded {
                url,
                size,
                protocol,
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
