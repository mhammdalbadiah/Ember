//! The playback engine: Spotify session, Spotify Connect and audio output.
//!
//! The engine runs on its own Tokio runtime in a background thread. The UI
//! talks to it only through [`EngineHandle::send`] (non-blocking) and receives
//! [`Event`]s as a stream, so network, decoding and audio work can never
//! freeze the window.

mod connection;
mod convert;
mod error;
mod runner;
pub mod volume;

use std::thread;

use tokio::sync::mpsc;

use crate::{config::AppConfig, spotify::SpotifyLink};

pub use error::ConnectFailure;

/// Requests from the UI.
#[derive(Debug, Clone)]
pub enum Command {
    SignIn,
    CancelSignIn,
    SignOut,
    /// Try to connect again right away after a failure.
    Retry,
    PlayPause,
    Next,
    Previous,
    /// Volume in librespot's range, `0..=u16::MAX`.
    SetVolume(u16),
    PlayLikedSongs,
    PlayLink(SpotifyLink),
    /// Stop playback and disconnect cleanly before the app exits.
    Shutdown,
}

/// Updates for the UI.
#[derive(Debug, Clone)]
pub enum Event {
    Connection(ConnectionState),
    Playback(PlaybackUpdate),
    Notice(String),
    /// The engine has shut down; the app can exit.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    /// Checking for saved credentials.
    Starting,
    SignedOut {
        message: Option<String>,
    },
    /// The browser was opened on Spotify's sign-in page.
    WaitingForBrowser {
        url: String,
        browser_opened: bool,
    },
    Connecting,
    Connected {
        username: String,
    },
    /// Temporarily disconnected (for example offline). Retries automatically.
    Reconnecting {
        message: String,
        retry_in_secs: u64,
    },
    /// A problem the user has to fix (no Premium, no audio device).
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackUpdate {
    Track(TrackInfo),
    Loading,
    Playing,
    Paused,
    /// Nothing is playing on this device (e.g. playback moved elsewhere).
    Stopped,
    Volume(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: u32,
}

impl TrackInfo {
    pub fn artist_line(&self) -> String {
        self.artists.join(", ")
    }
}

/// Cheap, cloneable handle the UI uses to control the engine.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    commands: mpsc::UnboundedSender<Command>,
}

impl EngineHandle {
    /// Queue a command. Never blocks.
    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            log::warn!("engine is not running; command dropped");
        }
    }
}

/// Start the engine on a background thread.
pub fn spawn(config: AppConfig) -> (EngineHandle, mpsc::UnboundedReceiver<Event>) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (event_tx, event_rx) = mpsc::unbounded_channel();

    let thread_events = event_tx.clone();
    let spawned = thread::Builder::new()
        .name("ember-engine".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("ember-engine-worker")
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    log::error!("failed to start engine runtime: {e}");
                    let _ = thread_events.send(Event::Connection(ConnectionState::Failed {
                        message: "Ember couldn't start its playback engine. Please restart Ember."
                            .into(),
                    }));
                    return;
                }
            };
            runtime.block_on(runner::Engine::new(config, cmd_rx, thread_events).run());
            // Don't wait on stray librespot tasks when quitting.
            runtime.shutdown_timeout(std::time::Duration::from_millis(500));
        });

    if let Err(e) = spawned {
        log::error!("failed to spawn engine thread: {e}");
        let _ = event_tx.send(Event::Connection(ConnectionState::Failed {
            message: "Ember couldn't start its playback engine. Please restart Ember.".into(),
        }));
    }

    (EngineHandle { commands: cmd_tx }, event_rx)
}
