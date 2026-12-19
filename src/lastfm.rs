//! Last.fm scrobbling: what plays in Ember is added to the listener's
//! Last.fm profile, the way Last.fm's own rules count a listen.
//!
//! It is off until the person adds their own Last.fm API account to
//! `config.toml` and signs in once with `ember lastfm login`. Ember then:
//! - shows the song as "now playing" on the profile when it starts, and
//! - scrobbles it once it has played for half its length or four minutes,
//!   whichever comes first (songs under 30 seconds don't count).
//!
//! Scrobbles that can't be sent (offline, Last.fm down) wait in a small
//! file and go out with the next one that can. Nothing here can slow the
//! player: the work runs on a background task.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

const API: &str = "https://ws.audioscrobbler.com/2.0/";
const AUTH_PAGE: &str = "https://www.last.fm/api/auth/";
/// Where to make an API account.
pub const API_ACCOUNT_URL: &str = "https://www.last.fm/api/account/create";
/// Songs shorter than this are never scrobbled (Last.fm's rule).
const MIN_LENGTH_MS: u32 = 30_000;
/// A song counts after this much listening even if it's very long.
const MAX_NEEDED_MS: u64 = 240_000;
/// Clock jumps bigger than this (a laptop waking up) aren't listening.
const MAX_STEP: Duration = Duration::from_secs(5);
/// Last.fm takes at most this many scrobbles in one request.
const BATCH: usize = 50;
/// Scrobbles kept while Last.fm can't be reached.
const QUEUE_LIMIT: usize = 2000;

/// A song, as Last.fm wants it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub uri: String,
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_ms: u32,
}

/// What the tracker decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    NowPlaying(Track),
    /// Scrobble the song that started at this Unix time (seconds).
    Scrobble(Track, i64),
}

/// Follows what plays and decides when a song counts. Pure: no I/O.
#[derive(Debug, Default)]
pub struct Tracker {
    current: Option<Play>,
}

#[derive(Debug)]
struct Play {
    track: Track,
    started_unix: i64,
    heard_ms: u64,
    last_seen: Instant,
    last_position: u32,
    was_playing: bool,
    announced: bool,
    scrobbled: bool,
}

impl Tracker {
    /// Look at the player now. `position_ms` is where the song is.
    pub fn observe(
        &mut self,
        track: Option<&Track>,
        playing: bool,
        position_ms: u32,
        now: Instant,
        unix_now: i64,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(track) = track else {
            self.current = None;
            return events;
        };
        // The same song again from the start (repeat one, or "previous"
        // at the start of a song) is a new listen.
        let restarted = self.current.as_ref().is_some_and(|p| {
            p.track.uri == track.uri
                && p.last_position > position_ms + 10_000
                && position_ms < 5_000
        });
        if restarted
            || self
                .current
                .as_ref()
                .is_none_or(|p| p.track.uri != track.uri)
        {
            self.current = Some(Play {
                track: track.clone(),
                started_unix: unix_now - i64::from(position_ms / 1000),
                heard_ms: 0,
                last_seen: now,
                last_position: position_ms,
                was_playing: false,
                announced: false,
                scrobbled: false,
            });
        }
        let play = self.current.as_mut().expect("just set");
        if play.was_playing && playing {
            let step = now.saturating_duration_since(play.last_seen).min(MAX_STEP);
            play.heard_ms += step.as_millis() as u64;
        }
        play.last_seen = now;
        play.last_position = position_ms;
        // Announce when it starts playing, and again on resume after a pause.
        if playing && (!play.announced || !play.was_playing) && !play.scrobbled {
            play.announced = true;
            events.push(Event::NowPlaying(play.track.clone()));
        }
        play.was_playing = playing;
        let needed = (u64::from(play.track.duration_ms) / 2).min(MAX_NEEDED_MS);
        if !play.scrobbled && play.track.duration_ms >= MIN_LENGTH_MS && play.heard_ms >= needed {
            play.scrobbled = true;
            events.push(Event::Scrobble(play.track.clone(), play.started_unix));
        }
        events
    }
}

/// The saved sign-in from `ember lastfm login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    pub key: String,
}

impl Session {
    pub fn load(path: &Path) -> Option<Session> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        write_private(path, &text)
    }
}

/// Write a file only its owner can read (it holds a sign-in).
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text)
    }
}

/// Why a Last.fm request failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LastfmError {
    /// The sign-in was revoked or the API account changed.
    #[error("Last.fm sign-in no longer works. Run `ember lastfm login` again.")]
    SignIn,
    /// The API key or secret is wrong.
    #[error("Last.fm doesn't accept the api_key / api_secret in config.toml ({0}).")]
    Credentials(String),
    /// The browser sign-in hasn't been approved yet.
    #[error("waiting for approval in the browser")]
    NotApproved,
    /// Worth trying again later (offline, Last.fm busy or down).
    #[error("Last.fm can't be reached right now ({0}).")]
    Later(String),
    #[error("Last.fm said: {0}")]
    Other(String),
}

/// Talks to the Last.fm API with the person's own key.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    api_key: String,
    secret: String,
    base: String,
}

impl Client {
    pub fn new(http: reqwest::Client, api_key: String, secret: String) -> Self {
        Self {
            http,
            api_key,
            secret,
            base: API.to_owned(),
        }
    }

    /// The `api_sig` Last.fm wants: every parameter sorted by name and run
    /// together with the secret, then MD5.
    fn sign(&self, params: &BTreeMap<String, String>) -> String {
        let mut text = String::new();
        for (key, value) in params {
            text.push_str(key);
            text.push_str(value);
        }
        text.push_str(&self.secret);
        let digest = Md5::digest(text.as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    async fn call(
        &self,
        method: &str,
        mut params: BTreeMap<String, String>,
    ) -> Result<serde_json::Value, LastfmError> {
        params.insert("method".into(), method.into());
        params.insert("api_key".into(), self.api_key.clone());
        let sig = self.sign(&params);
        params.insert("api_sig".into(), sig);
        params.insert("format".into(), "json".into());
        let response = self
            .http
            .post(&self.base)
            .form(&params)
            .send()
            .await
            .map_err(|e| LastfmError::Later(e.to_string()))?;
        let status = response.status();
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|e| LastfmError::Later(format!("HTTP {status}: {e}")))?;
        if let Some(code) = body.get("error").and_then(serde_json::Value::as_i64) {
            let message = body
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown error")
                .to_owned();
            return Err(match code {
                // Invalid session key, or the app was disconnected.
                9 | 4 if method != "auth.getSession" => LastfmError::SignIn,
                // Not approved yet (auth.getSession before the browser step).
                14 => LastfmError::NotApproved,
                // Invalid API key, or the signature doesn't match the secret.
                10 | 13 | 26 => LastfmError::Credentials(message),
                // Service offline, temporarily unavailable, rate limited.
                8 | 11 | 16 | 29 => LastfmError::Later(message),
                _ => LastfmError::Other(message),
            });
        }
        if status.is_server_error() {
            return Err(LastfmError::Later(format!("HTTP {status}")));
        }
        Ok(body)
    }

    /// Step one of signing in: a token to approve in the browser.
    pub async fn token(&self) -> Result<String, LastfmError> {
        let body = self.call("auth.getToken", BTreeMap::new()).await?;
        body.get("token")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| LastfmError::Other("no token in the answer".into()))
    }

    /// The page where the person approves `token`.
    pub fn approve_url(&self, token: &str) -> String {
        let mut url = url::Url::parse(AUTH_PAGE).expect("valid URL");
        url.query_pairs_mut()
            .append_pair("api_key", &self.api_key)
            .append_pair("token", token);
        url.into()
    }

    /// Step two: once approved, the token becomes a lasting session.
    pub async fn session(&self, token: &str) -> Result<Session, LastfmError> {
        let params = BTreeMap::from([("token".to_owned(), token.to_owned())]);
        let body = self.call("auth.getSession", params).await?;
        let session = body
            .get("session")
            .ok_or_else(|| LastfmError::Other("no session in the answer".into()))?;
        let field = |name: &str| {
            session
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        match (field("name"), field("key")) {
            (Some(name), Some(key)) => Ok(Session { name, key }),
            _ => Err(LastfmError::Other("incomplete session".into())),
        }
    }

    pub async fn now_playing(&self, session: &Session, track: &Track) -> Result<(), LastfmError> {
        let mut params = BTreeMap::from([
            ("sk".to_owned(), session.key.clone()),
            ("artist".to_owned(), track.artist.clone()),
            ("track".to_owned(), track.title.clone()),
            (
                "duration".to_owned(),
                (track.duration_ms / 1000).to_string(),
            ),
        ]);
        if let Some(album) = &track.album {
            params.insert("album".into(), album.clone());
        }
        self.call("track.updateNowPlaying", params).await.map(drop)
    }

    /// Send up to [`BATCH`] scrobbles in one request.
    pub async fn scrobble(&self, session: &Session, batch: &[Scrobble]) -> Result<(), LastfmError> {
        let mut params = BTreeMap::from([("sk".to_owned(), session.key.clone())]);
        for (i, s) in batch.iter().take(BATCH).enumerate() {
            params.insert(format!("artist[{i}]"), s.track.artist.clone());
            params.insert(format!("track[{i}]"), s.track.title.clone());
            params.insert(format!("timestamp[{i}]"), s.started_unix.to_string());
            params.insert(
                format!("duration[{i}]"),
                (s.track.duration_ms / 1000).to_string(),
            );
            if let Some(album) = &s.track.album {
                params.insert(format!("album[{i}]"), album.clone());
            }
        }
        self.call("track.scrobble", params).await.map(drop)
    }
}

/// A listen waiting to be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scrobble {
    pub track: Track,
    pub started_unix: i64,
}

fn load_queue(path: &Path) -> Vec<Scrobble> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_queue(path: &Path, queue: &[Scrobble]) {
    let result = if queue.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        serde_json::to_string(queue)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(path, text))
    };
    if let Err(e) = result {
        log::warn!("Last.fm: could not save waiting scrobbles: {e}");
    }
}

/// The background task: sends what the tracker decides. Problems the
/// person must fix go to `notices` once; passing ones only to the log.
pub async fn run(
    client: Client,
    session: Session,
    queue_file: PathBuf,
    mut events: UnboundedReceiver<Event>,
    notices: UnboundedSender<String>,
) {
    let mut queue = load_queue(&queue_file);
    let mut stopped = false;
    log::info!(
        "Last.fm: scrobbling as {} ({} waiting)",
        session.name,
        queue.len()
    );
    while let Some(event) = events.recv().await {
        if stopped {
            continue;
        }
        let result = match event {
            Event::NowPlaying(track) => client.now_playing(&session, &track).await,
            Event::Scrobble(track, started_unix) => {
                queue.push(Scrobble {
                    track,
                    started_unix,
                });
                if queue.len() > QUEUE_LIMIT {
                    queue.drain(..queue.len() - QUEUE_LIMIT);
                }
                let mut result = Ok(());
                while !queue.is_empty() {
                    let n = queue.len().min(BATCH);
                    match client.scrobble(&session, &queue[..n]).await {
                        Ok(()) => {
                            queue.drain(..n);
                        }
                        // Last.fm refused these for good (e.g. bad data):
                        // don't keep them forever.
                        Err(LastfmError::Other(why)) => {
                            log::warn!("Last.fm refused {n} scrobble(s): {why}");
                            queue.drain(..n);
                        }
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                }
                save_queue(&queue_file, &queue);
                result
            }
        };
        match result {
            Ok(()) => {}
            Err(e @ (LastfmError::SignIn | LastfmError::Credentials(_))) => {
                log::warn!("Last.fm: {e}");
                let _ = notices.send(e.to_string());
                stopped = true;
            }
            Err(e) => log::info!("Last.fm: {e}"),
        }
    }
}

/// Whether scrobbling is set up, and if not, why — for `ember doctor`
/// and `ember lastfm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    /// No API account in config.toml: off (the default).
    NoApiAccount,
    /// `enabled = false` in config.toml.
    Paused,
    /// The API account is there; `ember lastfm login` hasn't been run.
    NotSignedIn,
    On(Session),
}

pub fn setup(settings: &crate::settings::LastfmSettings, session_file: &Path) -> Setup {
    if settings.credentials().is_none() {
        Setup::NoApiAccount
    } else if settings.paused() {
        Setup::Paused
    } else {
        match Session::load(session_file) {
            Some(session) => Setup::On(session),
            None => Setup::NotSignedIn,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(uri: &str, duration_ms: u32) -> Track {
        Track {
            uri: uri.into(),
            artist: "Fairuz".into(),
            title: "Li Beirut".into(),
            album: None,
            duration_ms,
        }
    }

    /// Play `t` for `secs` seconds, a second at a time.
    fn play(tracker: &mut Tracker, t: &Track, from: u32, secs: u32, start: Instant) -> Vec<Event> {
        let mut out = Vec::new();
        for s in 0..=secs {
            let at = start + Duration::from_secs(u64::from(s));
            out.extend(tracker.observe(
                Some(t),
                true,
                (from + s) * 1000,
                at,
                1_000_000 + i64::from(s),
            ));
        }
        out
    }

    #[test]
    fn scrobbles_at_half_the_song() {
        let t = track("spotify:track:a", 200_000);
        let mut tracker = Tracker::default();
        let start = Instant::now();
        let events = play(&mut tracker, &t, 0, 99, start);
        assert_eq!(events, vec![Event::NowPlaying(t.clone())]);
        let events = tracker.observe(
            Some(&t),
            true,
            100_000,
            start + Duration::from_secs(100),
            1_000_100,
        );
        assert_eq!(events, vec![Event::Scrobble(t.clone(), 1_000_000)]);
        // Only once.
        let events = play(&mut tracker, &t, 101, 50, start + Duration::from_secs(101));
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn long_songs_count_after_four_minutes() {
        let t = track("spotify:track:long", 20 * 60_000);
        let mut tracker = Tracker::default();
        let events = play(&mut tracker, &t, 0, 240, Instant::now());
        assert!(matches!(events.last(), Some(Event::Scrobble(..))));
    }

    #[test]
    fn short_songs_never_count() {
        let t = track("spotify:track:short", 25_000);
        let mut tracker = Tracker::default();
        let events = play(&mut tracker, &t, 0, 25, Instant::now());
        assert_eq!(events, vec![Event::NowPlaying(t)]);
    }

    #[test]
    fn paused_time_and_seeking_ahead_dont_count() {
        let t = track("spotify:track:a", 200_000);
        let mut tracker = Tracker::default();
        let start = Instant::now();
        play(&mut tracker, &t, 0, 10, start);
        // Seek to the end: position jumps but listening doesn't.
        let events = tracker.observe(Some(&t), true, 190_000, start + Duration::from_secs(11), 0);
        assert!(events.is_empty());
        // A long pause.
        tracker.observe(Some(&t), false, 190_000, start + Duration::from_secs(12), 0);
        let events = tracker.observe(
            Some(&t),
            false,
            190_000,
            start + Duration::from_secs(500),
            0,
        );
        assert!(events.is_empty());
        // Resuming announces again.
        let events = tracker.observe(Some(&t), true, 190_000, start + Duration::from_secs(501), 0);
        assert_eq!(events, vec![Event::NowPlaying(t)]);
    }

    #[test]
    fn a_clock_jump_isnt_listening() {
        let t = track("spotify:track:a", 200_000);
        let mut tracker = Tracker::default();
        let start = Instant::now();
        tracker.observe(Some(&t), true, 0, start, 0);
        let events = tracker.observe(Some(&t), true, 1000, start + Duration::from_secs(3600), 0);
        assert!(events.is_empty());
    }

    #[test]
    fn repeat_one_counts_again() {
        let t = track("spotify:track:a", 60_000);
        let mut tracker = Tracker::default();
        let start = Instant::now();
        let first = play(&mut tracker, &t, 0, 59, start);
        assert!(first.iter().any(|e| matches!(e, Event::Scrobble(..))));
        let again = play(&mut tracker, &t, 0, 31, start + Duration::from_secs(60));
        assert!(
            matches!(again.first(), Some(Event::NowPlaying(_))),
            "{again:?}"
        );
        assert!(again.iter().any(|e| matches!(e, Event::Scrobble(..))));
    }

    #[test]
    fn signature_matches_lastfm_rules() {
        let client = Client::new(reqwest::Client::new(), "key".into(), "secret".into());
        let params = BTreeMap::from([
            ("method".to_owned(), "auth.getSession".to_owned()),
            ("api_key".to_owned(), "key".to_owned()),
            ("token".to_owned(), "tok".to_owned()),
        ]);
        // md5("api_keykeymethodauth.getSessiontokentoksecret")
        let expected: String = Md5::digest(b"api_keykeymethodauth.getSessiontokentoksecret")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(client.sign(&params), expected);
        assert_eq!(expected.len(), 32);
    }

    #[test]
    fn approve_url_carries_key_and_token() {
        let client = Client::new(reqwest::Client::new(), "k1".into(), "s".into());
        assert_eq!(
            client.approve_url("t 2"),
            "https://www.last.fm/api/auth/?api_key=k1&token=t+2"
        );
    }

    #[test]
    fn session_and_queue_round_trip() {
        let dir = std::env::temp_dir().join(format!("ember-lastfm-{}", std::process::id()));
        let file = dir.join("lastfm.json");
        let session = Session {
            name: "mo".into(),
            key: "abc".into(),
        };
        session.save(&file).unwrap();
        assert_eq!(Session::load(&file), Some(session));
        let queue_file = dir.join("queue.json");
        let queue = vec![Scrobble {
            track: track("spotify:track:a", 1000),
            started_unix: 5,
        }];
        save_queue(&queue_file, &queue);
        assert_eq!(load_queue(&queue_file), queue);
        save_queue(&queue_file, &[]);
        assert!(!queue_file.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
