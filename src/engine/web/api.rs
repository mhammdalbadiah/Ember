//! A small typed client for the Spotify Web API player endpoints.
//!
//! It refreshes the access token transparently (before expiry and once on a
//! 401) and turns Spotify's error responses into [`ApiError`]s that say what
//! the user can do about them.

use std::{path::PathBuf, sync::Arc, time::Duration};

use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::Mutex;

use super::{
    model::{
        Album, Artist, Device, DevicesResponse, ErrorResponse, Item, Page, Played, PlayerState,
        Playlist, QueueResponse, Saved, SearchResponse, User,
    },
    token::{self, TokenSet, now_secs},
};
use crate::{
    auth::{self, AuthError},
    engine::Repeat,
};

/// Songs asked for at a time, and an artist's albums: the most Spotify gives.
pub const LIST_PAGE: u32 = 50;
pub const ARTIST_PAGE: u32 = 10;

pub const API_BASE: &str = "https://api.spotify.com/v1";

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ApiError {
    #[error("network error: {0}")]
    Network(String),
    #[error("the saved sign-in is no longer valid")]
    SignInRequired,
    #[error("no active device")]
    NoActiveDevice,
    #[error("no Spotify device available")]
    NoDevice,
    #[error("Spotify Premium is required")]
    PremiumRequired,
    #[error("rate limited for {0:?}")]
    RateLimited(Duration),
    #[error("Spotify refused: {0}")]
    Restricted(String),
    #[error("HTTP {status}: {message}")]
    Http { status: u16, message: String },
}

impl ApiError {
    pub fn user_message(&self) -> String {
        match self {
            Self::Network(_) => "Can't reach Spotify. Check your internet connection.".into(),
            Self::SignInRequired => {
                "Your Spotify session has expired. Please sign in again.".into()
            }
            Self::NoActiveDevice => "Nothing is playing right now. Press space to start.".into(),
            Self::NoDevice => "Ember couldn't find the Spotify app. Open Spotify on this \
                 computer or your phone, then try again."
                .into(),
            Self::PremiumRequired => "Controlling playback needs a Spotify Premium account.".into(),
            Self::RateLimited(after) => format!(
                "Spotify asked Ember to slow down. Trying again in {}.",
                wait_text(*after)
            ),
            Self::Restricted(message) => format!("Spotify couldn't do that: {message}"),
            Self::Http { status, .. } => format!("Spotify returned an error (HTTP {status})."),
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        Self::Network(e.to_string())
    }
}

/// What to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayTarget {
    /// Resume whatever was playing.
    Resume,
    /// An album, playlist, artist or Liked Songs.
    Context(String),
    /// The same, asking Spotify to start with its first song.
    ContextStart(String),
    Tracks(Vec<String>),
    /// A list from one of its songs. `rest` (that song and those after it)
    /// plays instead when Spotify can't start the list in the middle.
    From {
        context: String,
        track: String,
        rest: Vec<String>,
    },
}

/// The most songs Spotify is sent to play at once.
pub const MAX_TRACKS: usize = 100;

/// Whether Spotify can start this list at a chosen song.
fn takes_a_place(context: &str) -> bool {
    !context.starts_with("spotify:artist:")
}

/// Where the endpoints live. Overridden in tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub api_base: String,
    pub token_url: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api_base: API_BASE.into(),
            token_url: auth::TOKEN_URL.into(),
        }
    }
}

/// Longest rate-limit wait Ember honours (a day).
const MAX_RATE_LIMIT_WAIT: u64 = 24 * 60 * 60;

/// "45 s", "3 min", "2 h 5 min".
pub fn wait_text(wait: Duration) -> String {
    let secs = wait.as_secs().max(1);
    if secs < 90 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min", secs.div_ceil(60))
    } else {
        let minutes = secs.div_ceil(60);
        match minutes % 60 {
            0 => format!("{} h", minutes / 60),
            m => format!("{} h {m} min", minutes / 60),
        }
    }
}

#[derive(Clone)]
pub struct Api {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    endpoints: Endpoints,
    tokens: Mutex<TokenSet>,
    /// After a 429, no request goes out before this. Asking again while
    /// Spotify says wait only makes the wait longer.
    cooldown_until: std::sync::Mutex<Option<std::time::Instant>>,
    /// Where refreshed tokens are saved. `None` in tests.
    token_path: Option<PathBuf>,
}

impl Api {
    pub fn new(
        http: reqwest::Client,
        endpoints: Endpoints,
        tokens: TokenSet,
        token_path: Option<PathBuf>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                http,
                endpoints,
                tokens: Mutex::new(tokens),
                cooldown_until: std::sync::Mutex::new(None),
                token_path,
            }),
        }
    }

    // ---- endpoints -----------------------------------------------------

    pub async fn me(&self) -> Result<User, ApiError> {
        self.get_json("/me").await?.ok_or(ApiError::Http {
            status: 204,
            message: "empty profile".into(),
        })
    }

    /// `None` when no device is active.
    pub async fn player(&self) -> Result<Option<PlayerState>, ApiError> {
        self.get_json("/me/player?additional_types=episode").await
    }

    pub async fn devices(&self) -> Result<Vec<Device>, ApiError> {
        Ok(self
            .get_json::<DevicesResponse>("/me/player/devices")
            .await?
            .map(|r| r.devices)
            .unwrap_or_default())
    }

    pub async fn play(&self, target: &PlayTarget, device: Option<&str>) -> Result<(), ApiError> {
        let body = match target {
            PlayTarget::Resume => None,
            PlayTarget::Context(uri) => Some(json!({ "context_uri": uri })),
            PlayTarget::ContextStart(uri) => {
                Some(json!({ "context_uri": uri, "offset": { "position": 0 } }))
            }
            PlayTarget::Tracks(uris) => Some(json!({ "uris": uris })),
            PlayTarget::From { context, track, .. } if takes_a_place(context) => {
                Some(json!({ "context_uri": context, "offset": { "uri": track } }))
            }
            PlayTarget::From { rest, .. } => Some(json!({ "uris": rest })),
        };
        let path = with_device("/me/player/play", device);
        let result = self.send(Method::PUT, &path, body).await;
        match (target, result) {
            // Some lists, such as an artist's songs, don't take a starting
            // place. Playing them afresh is the closest there is.
            (PlayTarget::ContextStart(uri), Err(ApiError::Http { status, message })) => {
                log::info!("no starting place for {uri} (HTTP {status}: {message})");
                let body = json!({ "context_uri": uri });
                self.send(Method::PUT, &path, Some(body)).await.map(drop)
            }
            (
                PlayTarget::From { context, rest, .. },
                Err(ApiError::Http { .. } | ApiError::Restricted(_)),
            ) if takes_a_place(context) && !rest.is_empty() => {
                log::info!("{context} can't start in the middle: playing its songs");
                let body = json!({ "uris": rest });
                self.send(Method::PUT, &path, Some(body)).await.map(drop)
            }
            (_, result) => result.map(drop),
        }
    }

    pub async fn pause(&self, device: Option<&str>) -> Result<(), ApiError> {
        self.send(Method::PUT, &with_device("/me/player/pause", device), None)
            .await
            .map(drop)
    }

    pub async fn next(&self, device: Option<&str>) -> Result<(), ApiError> {
        self.send(Method::POST, &with_device("/me/player/next", device), None)
            .await
            .map(drop)
    }

    pub async fn previous(&self, device: Option<&str>) -> Result<(), ApiError> {
        self.send(
            Method::POST,
            &with_device("/me/player/previous", device),
            None,
        )
        .await
        .map(drop)
    }

    pub async fn set_volume(&self, percent: u8, device: Option<&str>) -> Result<(), ApiError> {
        let path = format!("/me/player/volume?volume_percent={}", percent.min(100));
        self.send(Method::PUT, &with_device(&path, device), None)
            .await
            .map(drop)
    }

    pub async fn transfer(&self, device_id: &str, play: bool) -> Result<(), ApiError> {
        let body = json!({ "device_ids": [device_id], "play": play });
        self.send(Method::PUT, "/me/player", Some(body))
            .await
            .map(drop)
    }

    pub async fn seek(&self, position_ms: u32, device: Option<&str>) -> Result<(), ApiError> {
        let path = format!("/me/player/seek?position_ms={position_ms}");
        self.send(Method::PUT, &with_device(&path, device), None)
            .await
            .map(drop)
    }

    pub async fn set_shuffle(&self, on: bool, device: Option<&str>) -> Result<(), ApiError> {
        let path = format!("/me/player/shuffle?state={on}");
        self.send(Method::PUT, &with_device(&path, device), None)
            .await
            .map(drop)
    }

    pub async fn set_repeat(&self, mode: Repeat, device: Option<&str>) -> Result<(), ApiError> {
        let path = format!("/me/player/repeat?state={}", mode.as_str());
        self.send(Method::PUT, &with_device(&path, device), None)
            .await
            .map(drop)
    }

    pub async fn add_to_queue(&self, uri: &str, device: Option<&str>) -> Result<(), ApiError> {
        let path = format!("/me/player/queue?uri={}", encode(uri));
        self.send(Method::POST, &with_device(&path, device), None)
            .await
            .map(drop)
    }

    /// Save items (songs, albums…) to the user's library.
    pub async fn save_to_library(&self, uris: &[&str]) -> Result<(), ApiError> {
        let path = format!("/me/library?uris={}", encode(&uris.join(",")));
        self.send(Method::PUT, &path, None).await.map(drop)
    }

    /// Remove items from the user's library.
    pub async fn remove_from_library(&self, uris: &[&str]) -> Result<(), ApiError> {
        let path = format!("/me/library?uris={}", encode(&uris.join(",")));
        self.send(Method::DELETE, &path, None).await.map(drop)
    }

    /// Whether each item is in the user's library, in the same order.
    pub async fn library_contains(&self, uris: &[&str]) -> Result<Vec<bool>, ApiError> {
        let path = format!("/me/library/contains?uris={}", encode(&uris.join(",")));
        Ok(self.get_json::<Vec<bool>>(&path).await?.unwrap_or_default())
    }

    /// What plays after the current item.
    pub async fn queue(&self) -> Result<Vec<Item>, ApiError> {
        Ok(self
            .get_json::<QueueResponse>("/me/player/queue")
            .await?
            .map(|r| r.queue.into_iter().flatten().collect())
            .unwrap_or_default())
    }

    pub async fn search(&self, query: &str) -> Result<SearchResponse, ApiError> {
        let path = format!(
            "/search?q={}&type=track,artist,album,playlist&limit=10",
            encode(query)
        );
        Ok(self.get_json(&path).await?.unwrap_or_default())
    }

    /// The user's playlists, up to 200.
    pub async fn playlists(&self) -> Result<Vec<Playlist>, ApiError> {
        let mut all = Vec::new();
        for page in 0..4 {
            let path = format!("/me/playlists?limit=50&offset={}", page * 50);
            let items: Vec<Playlist> = self
                .get_json::<Page<Playlist>>(&path)
                .await?
                .map(|p| p.into_items().collect())
                .unwrap_or_default();
            let done = items.len() < 50;
            all.extend(items);
            if done {
                break;
            }
        }
        Ok(all)
    }

    /// One page of a playlist's songs.
    pub async fn playlist_items(&self, id: &str, offset: u32) -> Result<Page<Saved>, ApiError> {
        let path = format!("/playlists/{id}/items?limit={LIST_PAGE}&offset={offset}");
        Ok(self.get_json(&path).await?.unwrap_or_default())
    }

    /// One page of Liked Songs, newest first.
    pub async fn liked_songs(&self, offset: u32) -> Result<Page<Saved>, ApiError> {
        let path = format!("/me/tracks?limit={LIST_PAGE}&offset={offset}");
        Ok(self.get_json(&path).await?.unwrap_or_default())
    }

    /// An album with its first songs.
    pub async fn album(&self, id: &str) -> Result<Album, ApiError> {
        let album = self.get_json(&format!("/albums/{id}")).await?;
        Ok(album.unwrap_or_default())
    }

    /// More of an album's songs.
    pub async fn album_tracks(&self, id: &str, offset: u32) -> Result<Page<Item>, ApiError> {
        let path = format!("/albums/{id}/tracks?limit={LIST_PAGE}&offset={offset}");
        Ok(self.get_json(&path).await?.unwrap_or_default())
    }

    pub async fn artist(&self, id: &str) -> Result<Option<Artist>, ApiError> {
        self.get_json(&format!("/artists/{id}")).await
    }

    /// One page of an artist's albums and singles.
    pub async fn artist_albums(&self, id: &str, offset: u32) -> Result<Page<Album>, ApiError> {
        let path = format!(
            "/artists/{id}/albums?include_groups=album,single&limit={ARTIST_PAGE}&offset={offset}"
        );
        Ok(self.get_json(&path).await?.unwrap_or_default())
    }

    /// Songs by an artist, best known first. Spotify has no list of an
    /// artist's top songs for apps any more, but search puts them first.
    pub async fn artist_songs(&self, name: &str) -> Result<Vec<Item>, ApiError> {
        let query = format!("artist:\"{}\"", name.replace('"', ""));
        let path = format!("/search?q={}&type=track&limit=10", encode(&query));
        let found: SearchResponse = self.get_json(&path).await?.unwrap_or_default();
        Ok(found.tracks.into_items().collect())
    }

    /// The last songs the account played, newest first.
    pub async fn recently_played(&self) -> Result<Vec<Played>, ApiError> {
        let page: Page<Played> = self
            .get_json("/me/player/recently-played?limit=50")
            .await?
            .unwrap_or_default();
        Ok(page.into_items().collect())
    }

    // ---- plumbing ------------------------------------------------------

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>, ApiError> {
        match self.send(Method::GET, path, None).await? {
            None => Ok(None),
            Some(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| ApiError::Http {
                    status: 200,
                    message: format!("unexpected response: {e}"),
                }),
        }
    }

    /// Send a request. Returns the body, or `None` for an empty response.
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Option<String>, ApiError> {
        if let Some(left) = self.cooldown_left() {
            log::debug!("holding {method} {path} for {left:?} (rate limited)");
            return Err(ApiError::RateLimited(left));
        }
        let mut token = self.access_token().await?;
        for attempt in 0..2 {
            let url = format!("{}{path}", self.inner.endpoints.api_base);
            let mut request = self
                .inner
                .http
                .request(method.clone(), &url)
                .bearer_auth(&token);
            request = match &body {
                Some(body) => request.json(body),
                // Spotify wants a Content-Length on bodiless PUT/POST.
                None if method != Method::GET => request.header("Content-Length", "0"),
                None => request,
            };
            let response = request.send().await?;
            let status = response.status();

            if status == StatusCode::UNAUTHORIZED && attempt == 0 {
                token = self.refresh(&token).await?;
                continue;
            }
            if status == StatusCode::TOO_MANY_REQUESTS {
                let secs = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(5);
                log::warn!("{method} {path}: rate limited, Spotify says wait {secs} s");
                // Spotify can ask for long waits (hours) once a client ID has
                // gone over its quota. Asking earlier only extends them, so
                // honour the whole wait.
                let wait = Duration::from_secs(secs.clamp(1, MAX_RATE_LIMIT_WAIT));
                if let Ok(mut until) = self.inner.cooldown_until.lock() {
                    *until = Some(std::time::Instant::now() + wait);
                }
                return Err(ApiError::RateLimited(wait));
            }
            let text = response.text().await?;
            if status.is_success() {
                return Ok((!text.trim().is_empty()).then_some(text));
            }
            return Err(classify(status, &text));
        }
        Err(ApiError::SignInRequired)
    }

    /// Time left before requests may go out again after a 429.
    fn cooldown_left(&self) -> Option<Duration> {
        let until = (*self.inner.cooldown_until.lock().ok()?)?;
        until
            .checked_duration_since(std::time::Instant::now())
            .filter(|left| !left.is_zero())
            .map(|left| left.max(Duration::from_secs(1)))
    }

    /// A valid access token, refreshing first if it's about to expire.
    pub(crate) async fn access_token(&self) -> Result<String, ApiError> {
        let tokens = self.inner.tokens.lock().await;
        if !tokens.needs_refresh(now_secs()) {
            return Ok(tokens.access_token.clone());
        }
        let stale = tokens.access_token.clone();
        drop(tokens);
        self.refresh(&stale).await
    }

    /// Refresh the access token unless another request already did.
    async fn refresh(&self, stale: &str) -> Result<String, ApiError> {
        let mut tokens = self.inner.tokens.lock().await;
        if tokens.access_token != stale && !tokens.needs_refresh(now_secs()) {
            return Ok(tokens.access_token.clone());
        }
        let grant = auth::refresh_token(
            &self.inner.http,
            &self.inner.endpoints.token_url,
            &tokens.client_id,
            &tokens.refresh_token,
        )
        .await
        .map_err(|e| match e {
            AuthError::Network(e) => ApiError::Network(e.to_string()),
            other => {
                log::warn!("token refresh rejected: {other}");
                ApiError::SignInRequired
            }
        })?;
        tokens.apply_refresh(grant, now_secs());
        if let Some(path) = &self.inner.token_path
            && let Err(e) = token::save(path, &tokens).await
        {
            log::warn!("could not save refreshed sign-in: {e}");
        }
        log::debug!("access token refreshed");
        Ok(tokens.access_token.clone())
    }
}

fn with_device(path: &str, device: Option<&str>) -> String {
    match device {
        Some(id) => {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{path}{sep}device_id={}", encode(id))
        }
        None => path.to_owned(),
    }
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

/// Map an error response to something Ember can act on.
pub fn classify(status: StatusCode, body: &str) -> ApiError {
    let detail = serde_json::from_str::<ErrorResponse>(body)
        .ok()
        .map(|r| r.error);
    let reason = detail
        .as_ref()
        .and_then(|d| d.reason.clone())
        .unwrap_or_default();
    let message = detail.map(|d| d.message).unwrap_or_default();
    let lower = message.to_ascii_lowercase();

    match status {
        StatusCode::UNAUTHORIZED => ApiError::SignInRequired,
        _ if reason == "NO_ACTIVE_DEVICE" || lower.contains("no active device") => {
            ApiError::NoActiveDevice
        }
        StatusCode::FORBIDDEN if reason == "PREMIUM_REQUIRED" || lower.contains("premium") => {
            ApiError::PremiumRequired
        }
        StatusCode::FORBIDDEN => ApiError::Restricted(if message.is_empty() {
            "that action isn't allowed right now".into()
        } else {
            message
        }),
        _ if status.is_server_error() => ApiError::Network(format!("HTTP {status}")),
        _ => ApiError::Http {
            status: status.as_u16(),
            message,
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn waits_read_naturally() {
        use super::wait_text;
        assert_eq!(wait_text(Duration::from_secs(7)), "7 s");
        assert_eq!(wait_text(Duration::from_secs(120)), "2 min");
        assert_eq!(wait_text(Duration::from_secs(3600)), "1 h");
        assert_eq!(wait_text(Duration::from_secs(7500)), "2 h 5 min");
    }

    use super::*;

    #[test]
    fn classifies_spotify_errors() {
        let no_device = r#"{"error":{"status":404,"message":"Player command failed: No active device found","reason":"NO_ACTIVE_DEVICE"}}"#;
        assert_eq!(
            classify(StatusCode::NOT_FOUND, no_device),
            ApiError::NoActiveDevice
        );

        let premium = r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#;
        assert_eq!(
            classify(StatusCode::FORBIDDEN, premium),
            ApiError::PremiumRequired
        );

        let restricted = r#"{"error":{"status":403,"message":"Player command failed: Restriction violated","reason":"UNKNOWN"}}"#;
        assert!(matches!(
            classify(StatusCode::FORBIDDEN, restricted),
            ApiError::Restricted(m) if m.contains("Restriction")
        ));

        assert_eq!(
            classify(StatusCode::UNAUTHORIZED, ""),
            ApiError::SignInRequired
        );
        assert!(matches!(
            classify(StatusCode::BAD_GATEWAY, "<html>"),
            ApiError::Network(_)
        ));
        assert!(matches!(
            classify(StatusCode::BAD_REQUEST, "garbage"),
            ApiError::Http { status: 400, .. }
        ));
    }

    #[test]
    fn device_query_parameter() {
        assert_eq!(with_device("/me/player/play", None), "/me/player/play");
        assert_eq!(
            with_device("/me/player/play", Some("a b")),
            "/me/player/play?device_id=a+b"
        );
        assert_eq!(
            with_device("/me/player/volume?volume_percent=5", Some("d")),
            "/me/player/volume?volume_percent=5&device_id=d"
        );
    }

    #[test]
    fn every_error_has_a_message() {
        for e in [
            ApiError::Network("x".into()),
            ApiError::SignInRequired,
            ApiError::NoActiveDevice,
            ApiError::NoDevice,
            ApiError::PremiumRequired,
            ApiError::RateLimited(Duration::from_secs(3)),
            ApiError::Restricted("x".into()),
            ApiError::Http {
                status: 418,
                message: "x".into(),
            },
        ] {
            assert!(!e.user_message().is_empty());
        }
    }
}
