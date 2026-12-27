//! Finding the short looping video that goes with a song (Spotify calls
//! them Canvas).
//!
//! Spotify's Web API doesn't have these, so Ember asks the way Spotify's own
//! apps do, through librespot and the sign-in that Ember's player remembers
//! (see [`super::speaker`]). None of this is documented, and Spotify can
//! change or close it at any time, so every failure just means the cover
//! stays: nothing else in Ember depends on it.
//!
//! Only the address comes from here. The player downloads and shows the
//! video (see `tui::video`).

use crate::{config::AppConfig, engine::Event};

/// What Spotify said about a song's video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Video {
    /// Its address: a silent MP4 of a few seconds.
    At(String),
    /// This song doesn't have one. Many don't.
    None,
    /// Ember's player has to be signed in first (the `E` key).
    NeedsSignIn,
    /// Spotify couldn't be asked, or its answer made no sense.
    Failed,
}

/// Asks for videos in the background, one at a time.
pub struct Videos {
    #[cfg(feature = "librespot-backend")]
    asks: tokio::sync::mpsc::UnboundedSender<String>,
}

impl Videos {
    /// Answers arrive through `emit` as [`Event::Video`].
    #[allow(unused_variables)]
    pub fn start(config: &AppConfig, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        #[cfg(feature = "librespot-backend")]
        {
            let (asks, rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(imp::run(config.clone(), rx, emit));
            Self { asks }
        }
        #[cfg(not(feature = "librespot-backend"))]
        Self {}
    }

    /// Ask for the video of a track. Skipping quickly through songs only
    /// asks for the last one.
    #[allow(unused_variables)]
    pub fn ask(&self, uri: String) {
        #[cfg(feature = "librespot-backend")]
        let _ = self.asks.send(uri);
    }
}

/// Where song videos may come from.
#[cfg(any(feature = "librespot-backend", test))]
fn is_spotifys(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.ends_with(".scdn.co") || h.ends_with(".spotifycdn.com"))
    })
}

/// The address of the video in Spotify's answer.
///
/// The answer is a protobuf message whose layout isn't documented. An
/// address is stored as plain text in it, so it's looked for directly: that
/// keeps working when fields are added or move. Some songs have a still
/// picture here instead, which is no use, so only MP4s count.
#[cfg(any(feature = "librespot-backend", test))]
fn find_video(answer: &[u8]) -> Option<String> {
    const START: &[u8] = b"https://";
    (0..answer.len().saturating_sub(START.len()))
        .filter(|&i| answer[i..].starts_with(START))
        .find_map(|i| {
            let text = &answer[i..];
            let end = text.windows(4).position(|w| w == b".mp4")? + 4;
            let url = std::str::from_utf8(&text[..end]).ok()?;
            let clean = url.bytes().all(|b| b.is_ascii_graphic());
            (clean && is_spotifys(url)).then(|| url.to_owned())
        })
}

/// The question: a list with one track, as a protobuf message.
#[cfg(any(feature = "librespot-backend", test))]
fn question(uri: &str) -> Option<Vec<u8>> {
    // Field 1, text. A length under 128 is one byte.
    let field = |content: &[u8]| -> Option<Vec<u8>> {
        let length = u8::try_from(content.len()).ok().filter(|l| *l < 128)?;
        Some([&[0x0a, length][..], content].concat())
    };
    field(&field(uri.as_bytes())?)
}

#[cfg(feature = "librespot-backend")]
mod imp {
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };

    use librespot_core::{cache::Cache, config::SessionConfig, session::Session};
    use tokio::{sync::mpsc::UnboundedReceiver, time::timeout};

    use super::{Video, find_video, question};
    use crate::{
        config::AppConfig,
        engine::{Event, librespot::open_cache},
    };

    const CONNECT: Duration = Duration::from_secs(20);
    const ANSWER: Duration = Duration::from_secs(12);
    /// After this many failures in a row, leave Spotify alone for a while.
    const FAILURES: u32 = 3;
    const REST: Duration = Duration::from_secs(15 * 60);
    /// Answers remembered.
    const REMEMBER: usize = 500;

    pub async fn run(
        config: AppConfig,
        mut asks: UnboundedReceiver<String>,
        emit: impl Fn(Event) + Send + Sync + 'static,
    ) {
        let mut known: HashMap<String, Video> = HashMap::new();
        let mut session: Option<Session> = None;
        let mut failures = 0;
        let mut rest_until: Option<Instant> = None;
        while let Some(mut uri) = asks.recv().await {
            while let Ok(later) = asks.try_recv() {
                uri = later;
            }
            #[cfg(debug_assertions)]
            if let Ok(base) = std::env::var("EMBER_DEV_VIDEO_BASE") {
                let id = uri.rsplit(':').next().unwrap_or_default();
                let video = Video::At(format!("{base}/{id}.mp4"));
                emit(Event::Video { uri, video });
                continue;
            }
            let video = if let Some(video) = known.get(&uri) {
                video.clone()
            } else if rest_until.is_some_and(|t| Instant::now() < t) {
                Video::Failed
            } else {
                look_up(&config, &mut session, &uri).await
            };
            match video {
                Video::At(_) | Video::None => {
                    failures = 0;
                    rest_until = None;
                    if known.len() >= REMEMBER {
                        known.clear();
                    }
                    known.insert(uri.clone(), video.clone());
                }
                Video::Failed if rest_until.is_none_or(|t| Instant::now() >= t) => {
                    failures += 1;
                    rest_until = (failures >= FAILURES).then(|| Instant::now() + REST);
                }
                _ => {}
            }
            emit(Event::Video { uri, video });
        }
        if let Some(session) = session.filter(|s| !s.is_invalid()) {
            session.shutdown();
        }
    }

    /// Ask Spotify, signing in first when needed.
    async fn look_up(config: &AppConfig, session: &mut Option<Session>, uri: &str) -> Video {
        if session.as_ref().is_none_or(Session::is_invalid) {
            let cache = open_cache(config);
            let Some(credentials) = cache.as_ref().and_then(Cache::credentials) else {
                return Video::NeedsSignIn;
            };
            // A session only: no player and no device in Spotify's list.
            let new = Session::new(SessionConfig::default(), cache);
            match timeout(CONNECT, new.connect(credentials, false)).await {
                Ok(Ok(())) => *session = Some(new),
                Ok(Err(e)) => {
                    log::warn!("videos: couldn't sign in: {e}");
                    return Video::Failed;
                }
                Err(_) => {
                    log::warn!("videos: signing in took too long");
                    new.shutdown();
                    return Video::Failed;
                }
            }
        }
        let (Some(session), Some(body)) = (session.as_ref(), question(uri)) else {
            return Video::Failed;
        };
        use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
        let mut headers = HeaderMap::new();
        let protobuf = HeaderValue::from_static("application/x-protobuf");
        headers.insert(CONTENT_TYPE, protobuf.clone());
        headers.insert(ACCEPT, protobuf);
        let client = session.spclient();
        let answer = client.request(
            &reqwest::Method::POST,
            "/canvaz-cache/v0/canvases",
            Some(headers),
            Some(&body),
        );
        match timeout(ANSWER, answer).await {
            Ok(Ok(answer)) => {
                let video = find_video(&answer);
                log::info!(
                    "videos: {uri}: {} bytes, {}",
                    answer.len(),
                    if video.is_some() { "a video" } else { "none" }
                );
                video.map_or(Video::None, Video::At)
            }
            Ok(Err(e)) => {
                log::warn!("videos: Spotify didn't answer for {uri}: {e}");
                Video::Failed
            }
            Err(_) => {
                log::warn!("videos: no answer for {uri} in time");
                Video::Failed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_address_in_an_answer() {
        let url = "https://canvaz.scdn.co/upload/licensor/abc/video/0123.cnvs.mp4";
        let mut answer = vec![0x0a, 0x90, 0x01, 0x0a, 0x03, b'i', b'd', b'x', 0x12, 0x3e];
        answer.extend(url.as_bytes());
        answer.extend([0x2a, 0x24]);
        answer.extend(b"spotify:track:4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(find_video(&answer).as_deref(), Some(url));
    }

    #[test]
    fn ignores_pictures_other_places_and_noise() {
        assert_eq!(find_video(b""), None);
        assert_eq!(find_video(b"https://"), None);
        assert_eq!(find_video(b"\x0ahttps://canvaz.scdn.co/a.jpg\x00"), None);
        assert_eq!(find_video(b"https://example.com/a.mp4"), None);
        assert_eq!(find_video(b"https://evil.test/?x.scdn.co/a.mp4"), None);
        // A picture first, then the artist's address, then a video.
        let two = b"https://i.scdn.co/a\x00\x01https://canvaz.scdn.co/b.mp4\x00";
        assert_eq!(
            find_video(two).as_deref(),
            Some("https://canvaz.scdn.co/b.mp4")
        );
    }

    #[test]
    fn asks_for_one_track() {
        let uri = "spotify:track:4uLU6hMCjMI75M1A2tKUQC";
        let body = question(uri).unwrap();
        assert_eq!(&body[..4], &[0x0a, 38, 0x0a, 36]);
        assert_eq!(&body[4..], uri.as_bytes());
        assert_eq!(question(&"x".repeat(200)), None);
    }
}
