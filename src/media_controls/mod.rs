//! The system's media controls: the song in the desktop's media widget
//! (MPRIS on Linux, Now Playing on macOS) and the media keys (play/pause,
//! next, previous) working while Ember is in the background.
//!
//! The player sends what plays through [`Updater`]; presses come back as
//! [`Control`]s. The platform side runs in [`Host`]: on Linux it's a task
//! on the player's runtime, on macOS it's the main thread, which must
//! run the system's event loop for the media keys to arrive.
//! Elsewhere there's nothing to host, and Ember behaves as before.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod mpris;

use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::engine::Repeat;

/// Whether this system has media controls Ember can use.
pub const SUPPORTED: bool = cfg!(any(
    target_os = "macos",
    all(unix, not(target_os = "macos"))
));

/// Something pressed in the system's media controls.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    /// Move by this many milliseconds (negative is back).
    SeekBy(i64),
    /// Jump to this many milliseconds into the song.
    SetPosition(u32),
    /// `0.0..=1.0`.
    SetVolume(f64),
    SetShuffle(bool),
    SetRepeat(Repeat),
    /// A Spotify link or URI to play.
    OpenUri(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// The song the controls show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub art_url: Option<String>,
    pub duration_ms: u32,
}

/// Everything the controls show.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub song: Option<Song>,
    pub status: Status,
    /// Where the song was at `at`.
    pub position_ms: u32,
    pub at: Instant,
    /// `0..=100`.
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Ember's own speaker plays (not the Spotify app or another device).
    pub ember_plays: bool,
}

impl State {
    /// Where the song is at `now`.
    pub fn position(&self, now: Instant) -> u32 {
        let moved = if self.status == Status::Playing {
            now.saturating_duration_since(self.at).as_millis() as u64
        } else {
            0
        };
        let at = u64::from(self.position_ms) + moved;
        let end = self
            .song
            .as_ref()
            .map_or(u64::MAX, |s| u64::from(s.duration_ms));
        at.min(end) as u32
    }

    /// Whether `next` shows anything different, counting a position that
    /// isn't where the clock says it should be (a seek) but not the clock
    /// moving on by itself.
    fn differs(&self, next: &State) -> bool {
        let same_rest = State {
            position_ms: 0,
            at: next.at,
            ..self.clone()
        } == State {
            position_ms: 0,
            ..next.clone()
        };
        if !same_rest {
            return true;
        }
        let expected = i64::from(self.position(next.at));
        (expected - i64::from(next.position_ms)).abs() > SEEK_TOLERANCE.as_millis() as i64
    }
}

/// A position this far from the expected one is a seek.
const SEEK_TOLERANCE: Duration = Duration::from_millis(1500);

/// The player's side: sends only real changes.
pub struct Updater {
    tx: UnboundedSender<State>,
    last: Option<State>,
}

impl Updater {
    pub fn show(&mut self, state: State) {
        if self.last.as_ref().is_none_or(|last| last.differs(&state)) {
            self.last = Some(state.clone());
            let _ = self.tx.send(state);
        }
    }
}

/// The system's side, to be run with [`Host::serve`] (Linux) or
/// [`Host::run_main_thread`] (macOS).
pub struct Host {
    #[allow(dead_code)]
    states: UnboundedReceiver<State>,
    #[allow(dead_code)]
    controls: UnboundedSender<Control>,
}

/// Make the two ends: what the player keeps (updates out, presses in) and
/// what the platform side runs.
pub fn channels() -> (Updater, UnboundedReceiver<Control>, Host) {
    let (tx, states) = unbounded_channel();
    let (controls, presses) = unbounded_channel();
    (
        Updater { tx, last: None },
        presses,
        Host { states, controls },
    )
}

impl Host {
    /// Linux: serve MPRIS on the session bus until the player stops. Does
    /// nothing (quietly) where there's no session bus.
    pub async fn serve(self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        mpris::serve(self.states, self.controls).await;
    }

    /// macOS: run the system's event loop on this (the main) thread, which
    /// delivers the media keys, until `done` says the player has closed.
    #[cfg(target_os = "macos")]
    pub fn run_main_thread(self, done: impl Fn() -> bool) {
        macos::run(self.states, self.controls, done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(status: Status, position_ms: u32, at: Instant) -> State {
        State {
            song: Some(Song {
                uri: "spotify:track:abc".into(),
                title: "Song".into(),
                artists: vec!["Artist".into()],
                album: None,
                art_url: None,
                duration_ms: 200_000,
            }),
            status,
            position_ms,
            at,
            volume: 50,
            shuffle: false,
            repeat: Repeat::Off,
            ember_plays: false,
        }
    }

    #[test]
    fn the_clock_moving_on_is_not_news() {
        let t0 = Instant::now();
        let (mut updater, _presses, mut host) = channels();
        updater.show(state(Status::Playing, 1000, t0));
        updater.show(state(Status::Playing, 11_000, t0 + Duration::from_secs(10)));
        updater.show(state(Status::Playing, 11_400, t0 + Duration::from_secs(10)));
        assert_eq!(host.states.try_recv().map(|s| s.position_ms), Ok(1000));
        assert!(host.states.try_recv().is_err());
        // A seek is.
        updater.show(state(Status::Playing, 90_000, t0 + Duration::from_secs(10)));
        assert_eq!(host.states.try_recv().map(|s| s.position_ms), Ok(90_000));
        // So is a pause.
        updater.show(state(Status::Paused, 90_000, t0 + Duration::from_secs(10)));
        assert_eq!(host.states.try_recv().map(|s| s.status), Ok(Status::Paused));
    }

    #[test]
    fn position_stops_at_the_end_and_while_paused() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(500);
        assert_eq!(state(Status::Playing, 1000, t0).position(later), 200_000);
        assert_eq!(state(Status::Paused, 1000, t0).position(later), 1000);
    }
}
