//! Discord status ("Rich Presence"): while Ember plays, the person's
//! Discord profile shows "Listening to Ember" with the song, the artist, the
//! cover and a time bar.
//!
//! It talks to the Discord app on this computer over its local socket
//! (named pipe on Windows), so it costs no Spotify requests. Everything runs
//! on one background thread: when Discord isn't open, Ember quietly tries
//! again now and then, and nothing ever reaches the player's screen.

use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};

/// Ember's logo, shown small in the corner of the cover. A public link, so
/// no image has to be uploaded to the Discord application.
const LOGO_URL: &str =
    "https://raw.githubusercontent.com/mhammdalbadiah/Ember/main/assets/logo-teal/png/coal-512.png";
/// How often to look for Discord when it isn't running.
const RETRY: Duration = Duration::from_secs(20);
/// Discord accepts five status changes per 20 seconds; skipping through
/// songs quickly sends only where the skipping stops.
const MIN_GAP: Duration = Duration::from_secs(4);
/// A seek moves the time bar's start by more than this.
const SEEK_TOLERANCE_MS: i64 = 2500;
/// Discord cuts text longer than this (and refuses text shorter than 2).
const MAX_TEXT: usize = 128;

/// The song to show, or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    /// An `https` cover image.
    pub cover_url: Option<String>,
    /// When the song started, in Unix milliseconds (now minus the position).
    pub started_ms: i64,
    pub duration_ms: u32,
}

impl NowPlaying {
    /// Whether `other` shows the same thing (a time bar a few hundred
    /// milliseconds off isn't worth a message).
    fn same_as(&self, other: &Self) -> bool {
        Self {
            started_ms: 0,
            ..self.clone()
        } == Self {
            started_ms: 0,
            ..other.clone()
        } && (self.started_ms - other.started_ms).abs() <= SEEK_TOLERANCE_MS
    }
}

/// The current Unix time in milliseconds.
pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Keeps Discord showing what plays. Dropping it clears the status.
pub struct Presence {
    tx: Sender<Option<NowPlaying>>,
    last: Option<Option<NowPlaying>>,
}

impl Presence {
    /// Start the background thread for the Discord application `app_id`.
    pub fn start(app_id: String) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("ember-discord".into())
            .spawn(move || run(&app_id, &rx))
            .inspect_err(|e| log::warn!("Discord status: could not start: {e}"))
            .ok()?;
        Some(Self { tx, last: None })
    }

    /// Show `playing` (or clear the status). Cheap: only real changes are
    /// passed on.
    pub fn show(&mut self, playing: Option<NowPlaying>) {
        let same = match (&self.last, &playing) {
            (Some(Some(a)), Some(b)) => a.same_as(b),
            (Some(None), None) => true,
            _ => false,
        };
        if !same {
            self.last = Some(playing.clone());
            let _ = self.tx.send(playing);
        }
    }
}

/// The background thread: connect when there's something to show, send the
/// newest state no more often than Discord allows, and reconnect after
/// Discord restarts.
fn run(app_id: &str, rx: &Receiver<Option<NowPlaying>>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut wanted: Option<NowPlaying> = None;
    // What Discord shows now; `None` before the first message.
    let mut shown: Option<Option<NowPlaying>> = None;
    let mut last_sent = Instant::now() - MIN_GAP;
    let mut last_try: Option<Instant> = None;
    let mut logged_missing = false;

    loop {
        // Wait for news, or until the next send or retry is due.
        let pending = shown.as_ref() != Some(&wanted);
        let wait = if !pending {
            None
        } else if client.is_none() {
            Some(last_try.map_or(Duration::ZERO, |t| RETRY.saturating_sub(t.elapsed())))
        } else {
            Some(MIN_GAP.saturating_sub(last_sent.elapsed()))
        };
        let message = match wait {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(wait) => rx.recv_timeout(wait),
        };
        match message {
            Ok(next) => {
                wanted = next;
                // Take everything else waiting: only the newest counts.
                while let Ok(next) = rx.try_recv() {
                    wanted = next;
                }
                if shown.as_ref() == Some(&wanted) {
                    continue;
                }
                // A new song goes out after a short pause; let a burst settle.
                if last_sent.elapsed() < MIN_GAP {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if client.is_none() {
            if wanted.is_none() {
                // Nothing to show and nothing shown: no need for Discord.
                shown = Some(None);
                continue;
            }
            if last_try.is_some_and(|t| t.elapsed() < RETRY) {
                continue;
            }
            last_try = Some(Instant::now());
            let mut new = DiscordIpcClient::new(app_id);
            match new.connect() {
                Ok(()) => {
                    log::info!("Discord status: connected");
                    logged_missing = false;
                    client = Some(new);
                }
                Err(e) => {
                    if !logged_missing {
                        log::info!(
                            "Discord status: Discord isn't reachable ({e}); will keep trying"
                        );
                        logged_missing = true;
                    }
                    continue;
                }
            }
        }
        let Some(connected) = client.as_mut() else {
            continue;
        };
        let result = match &wanted {
            Some(playing) => connected.set_activity(activity(playing)),
            None => connected.clear_activity(),
        };
        last_sent = Instant::now();
        match result {
            Ok(()) => shown = Some(wanted.clone()),
            Err(e) => {
                // Discord closed or restarted: start over.
                log::info!("Discord status: lost Discord ({e})");
                let _ = connected.close();
                client = None;
                shown = None;
                last_try = None;
            }
        }
    }

    if let Some(mut client) = client {
        let _ = client.clear_activity();
        let _ = client.close();
    }
}

/// Discord's view of a song: "Listening to Ember", the title and artist,
/// the cover with Ember's logo in its corner, and a time bar.
fn activity(playing: &NowPlaying) -> Activity<'_> {
    let mut assets = Assets::new().small_image(LOGO_URL).small_text("Ember");
    match &playing.cover_url {
        Some(url) => {
            assets = assets.large_image(url.as_str());
            if let Some(album) = playing.album.as_deref().and_then(text) {
                assets = assets.large_text(album);
            }
        }
        // No cover: the logo takes its place.
        None => {
            assets = Assets::new().large_image(LOGO_URL).large_text("Ember");
        }
    }
    let mut activity = Activity::new()
        .name("Ember")
        .activity_type(ActivityType::Listening)
        // The member list says "Listening to <song>", like Spotify's own.
        .status_display_type(StatusDisplayType::Details)
        .details(text(&playing.title).unwrap_or_else(|| "Unknown song".into()))
        .assets(assets);
    if let Some(artists) = text(&playing.artists) {
        activity = activity.state(format!("by {artists}"));
    }
    let mut times = Timestamps::new().start(playing.started_ms);
    if playing.duration_ms > 0 {
        times = times.end(playing.started_ms + i64::from(playing.duration_ms));
    }
    activity = activity.timestamps(times);
    if let Some(url) = open_url(&playing.uri) {
        activity = activity.buttons(vec![Button::new("Play on Spotify", url)]);
    }
    activity
}

/// Text Discord accepts: 2 to 128 characters, cut with an ellipsis.
fn text(s: &str) -> Option<String> {
    let s = s.trim();
    let count = s.chars().count();
    if count == 0 {
        return None;
    }
    if count > MAX_TEXT {
        let cut: String = s.chars().take(MAX_TEXT - 1).collect();
        return Some(format!("{}…", cut.trim_end()));
    }
    // Discord refuses one-character text; pad it invisibly.
    Some(if count < 2 {
        format!("{s}\u{2800}")
    } else {
        s.to_owned()
    })
}

/// `spotify:track:ID` to its open.spotify.com page.
fn open_url(uri: &str) -> Option<String> {
    let mut parts = uri.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("spotify"), Some(kind @ ("track" | "episode")), Some(id), None)
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            Some(format!("https://open.spotify.com/{kind}/{id}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> NowPlaying {
        NowPlaying {
            uri: "spotify:track:4uLU6hMCjMI75M1A2tKUQC".into(),
            title: "Never Gonna Give You Up".into(),
            artists: "Rick Astley".into(),
            album: Some("Whenever You Need Somebody".into()),
            cover_url: Some("https://i.scdn.co/image/ab67616d0000b273abc".into()),
            started_ms: 1_700_000_000_000,
            duration_ms: 213_000,
        }
    }

    #[test]
    fn activity_shows_song_cover_and_time() {
        let json = serde_json::to_value(activity(&song())).unwrap();
        assert_eq!(json["type"], 2);
        assert_eq!(json["status_display_type"], 2);
        assert_eq!(json["details"], "Never Gonna Give You Up");
        assert_eq!(json["state"], "by Rick Astley");
        assert_eq!(
            json["assets"]["large_image"],
            "https://i.scdn.co/image/ab67616d0000b273abc"
        );
        assert_eq!(json["assets"]["large_text"], "Whenever You Need Somebody");
        assert_eq!(json["assets"]["small_image"], LOGO_URL);
        assert_eq!(json["timestamps"]["start"], 1_700_000_000_000_i64);
        assert_eq!(json["timestamps"]["end"], 1_700_000_213_000_i64);
        assert_eq!(
            json["buttons"][0]["url"],
            "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"
        );
    }

    #[test]
    fn logo_stands_in_for_a_missing_cover() {
        let playing = NowPlaying {
            cover_url: None,
            ..song()
        };
        let json = serde_json::to_value(activity(&playing)).unwrap();
        assert_eq!(json["assets"]["large_image"], LOGO_URL);
        assert!(json["assets"].get("small_image").is_none());
    }

    #[test]
    fn text_fits_discord_limits() {
        assert_eq!(text("  "), None);
        assert_eq!(text("A").unwrap().chars().count(), 2);
        let long = "ا".repeat(300);
        let cut = text(&long).unwrap();
        assert_eq!(cut.chars().count(), MAX_TEXT);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn small_clock_drift_is_not_a_change() {
        let a = song();
        let b = NowPlaying {
            started_ms: a.started_ms + 800,
            ..song()
        };
        assert!(a.same_as(&b));
        let seeked = NowPlaying {
            started_ms: a.started_ms - 30_000,
            ..song()
        };
        assert!(!a.same_as(&seeked));
    }

    #[test]
    fn local_files_get_no_button() {
        assert_eq!(open_url("spotify:local:a:b:c:1"), None);
        assert_eq!(
            open_url("spotify:episode:abc123").as_deref(),
            Some("https://open.spotify.com/episode/abc123")
        );
    }
}
