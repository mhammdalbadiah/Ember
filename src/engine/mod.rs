//! The playback engine.
//!
//! The engine runs on its own Tokio runtime in a background thread. The UI
//! talks to it only through [`EngineHandle::send`] (non-blocking) and receives
//! [`Event`]s as a stream, so network and audio work can never freeze the
//! terminal.
//!
//! Backends share this Command/Event API:
//! - [`web`] (default): Ember drives playback through the Spotify Web API.
//!   The sound comes from Ember's own [`speaker`] when Spotify allows it for
//!   the account, otherwise from the official Spotify app.
//! - `librespot` (feature `librespot-backend`, opt-in with
//!   `EMBER_BACKEND=librespot`): Ember plays audio itself.

#[cfg(feature = "librespot-backend")]
pub mod librespot;
pub mod speaker;
pub mod videos;
pub mod volume;
pub mod web;

use std::thread;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::{config::AppConfig, history::Listen, spotify::SpotifyLink};

/// Requests from the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    SignIn,
    CancelSignIn,
    SignOut,
    /// Try to connect again right away after a failure.
    Retry,
    PlayPause,
    /// Pause (never resume), for the sleep timer.
    Pause,
    Next,
    Previous,
    /// Volume in librespot's range, `0..=u16::MAX`.
    SetVolume(u16),
    /// Jump to a position in the current track.
    Seek(u32),
    SetShuffle(bool),
    SetRepeat(Repeat),
    PlayLikedSongs,
    /// Play the playlist or album that's on from its first song.
    PlayFromStart,
    PlayLink(SpotifyLink),
    /// Play a Spotify URI from search or the library: a track or episode on
    /// its own, anything else as a context.
    PlayUri(String),
    /// Play a list from one of its songs. `rest` is that song and the ones
    /// after it, for lists Spotify can't start in the middle.
    PlayFrom {
        list: String,
        track: String,
        rest: Vec<String>,
    },
    /// Fetch the songs of a playlist, album, artist or Liked Songs, from
    /// `offset` on; answered with [`Event::Listing`].
    OpenList {
        item: CatalogItem,
        offset: u32,
    },
    /// Fetch what the account played lately; answered with [`Event::Recent`].
    LoadRecent,
    /// Find the looping video of a track; answered with [`Event::Video`].
    LoadVideo(String),
    /// Add a track or episode URI to the end of the queue.
    AddToQueue(String),
    /// Search the catalogue; answered with [`Event::SearchResults`].
    Search(String),
    /// Fetch the user's playlists; answered with [`Event::Playlists`].
    LoadPlaylists,
    /// Fetch what plays next; answered with [`Event::Queue`].
    LoadQueue,
    /// Save a song to Liked Songs, or remove it; answered with [`Event::Liked`].
    SetLiked {
        uri: String,
        liked: bool,
    },
    /// Ask whether a song is in Liked Songs; answered with [`Event::Liked`].
    CheckLiked(String),
    /// Move playback to another Spotify device.
    TransferTo(String),
    /// Sign Ember's own player in (a browser sign-in with librespot's
    /// client ID, needed once when Ember uses the user's own client ID).
    SignInPlayer,
    /// Use a different Spotify client ID for the next sign-in. Empty means
    /// the default.
    SetClientId(String),
    /// Stop playback and disconnect cleanly before the app exits.
    Shutdown,
}

/// Updates for the UI.
#[derive(Debug, Clone)]
pub enum Event {
    Connection(ConnectionState),
    Playback(PlaybackUpdate),
    /// Spotify devices that can play, with the active one flagged.
    Devices(Vec<DeviceInfo>),
    /// The client ID now in use, and whether it is the user's own.
    ClientId {
        custom: bool,
    },
    SearchResults {
        query: String,
        items: Vec<CatalogItem>,
    },
    Playlists(Vec<CatalogItem>),
    /// Songs of a list, from `offset` on.
    Listing {
        offset: u32,
        listing: Listing,
    },
    /// A list couldn't be loaded; what to tell the user.
    ListingFailed {
        uri: String,
        message: String,
    },
    /// Songs the account played lately, oldest first.
    Recent(Vec<Listen>),
    /// The looping video of a track, if it has one.
    Video {
        uri: String,
        video: videos::Video,
    },
    /// The playlists couldn't be loaded; what to tell the user.
    PlaylistsFailed(String),
    /// Tracks that play after the current one.
    Queue(Vec<TrackInfo>),
    /// Whether a song is in the user's Liked Songs.
    Liked {
        uri: String,
        liked: bool,
    },
    /// Something the user should know about. Shown briefly.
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
    /// Where playback is in the current track, as last reported.
    Position(u32),
    Modes {
        shuffle: bool,
        repeat: Repeat,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    /// Repeat the album or playlist.
    Context,
    Track,
}

impl Repeat {
    /// Off, then all, then one, like the Spotify app.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Context,
            Self::Context => Self::Track,
            Self::Track => Self::Off,
        }
    }

    /// The Web API's name for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Context => "context",
            Self::Track => "track",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "context" => Self::Context,
            "track" => Self::Track,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackInfo {
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: u32,
    /// Cover image URL, around 300 to 640 px wide.
    pub art_url: Option<String>,
    pub album_uri: Option<String>,
    /// The first artist's.
    pub artist_uri: Option<String>,
}

impl TrackInfo {
    pub fn artist_line(&self) -> String {
        self.artists.join(", ")
    }
}

/// What a catalogue entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CatalogKind {
    #[default]
    Track,
    Album,
    Artist,
    Playlist,
    /// The user's Liked Songs.
    Collection,
}

impl CatalogKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Song",
            Self::Album => "Album",
            Self::Artist => "Artist",
            Self::Playlist => "Playlist",
            Self::Collection => "Library",
        }
    }
}

/// A search result or library entry the user can play.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogItem {
    pub kind: CatalogKind,
    pub uri: String,
    pub name: String,
    /// Artists, owner or track count, depending on the kind.
    pub detail: String,
    pub duration_ms: Option<u32>,
    /// Its picture, 300 to 640 px wide.
    pub art_url: Option<String>,
    /// A song's album.
    pub album: Option<String>,
    /// Changes whenever a playlist does, so a saved copy can be trusted.
    pub version: Option<String>,
}

impl CatalogItem {
    /// Whether it's a list that can be opened, rather than one song.
    pub fn is_list(&self) -> bool {
        self.kind != CatalogKind::Track
    }
}

/// The songs of a playlist, album, artist or Liked Songs, as far as they
/// have been loaded. An artist's also has their albums.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listing {
    pub uri: String,
    pub items: Vec<CatalogItem>,
    /// How many songs there are in all, when Spotify says.
    pub total: Option<u32>,
    /// Where the next page starts, when there is one.
    pub next: Option<u32>,
    /// Its name, picture and a line about it, when they came along.
    pub name: Option<String>,
    pub art_url: Option<String>,
    pub detail: Option<String>,
}

impl Listing {
    /// Add the page that starts at `offset`. False when it doesn't follow
    /// on from what's here.
    pub fn extend(&mut self, offset: u32, page: Listing) -> bool {
        if self.next != Some(offset) || self.uri != page.uri {
            return false;
        }
        self.items.extend(page.items);
        self.total = page.total.or(self.total);
        self.next = page.next;
        true
    }
}

/// A Spotify Connect device (the Spotify app, a phone, a speaker).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_active: bool,
}

impl std::fmt::Display for DeviceInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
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
            runtime.block_on(run_backend(config, cmd_rx, thread_events));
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

async fn run_backend(
    config: AppConfig,
    commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<Event>,
) {
    #[cfg(feature = "librespot-backend")]
    if std::env::var("EMBER_BACKEND").is_ok_and(|b| b.eq_ignore_ascii_case("librespot")) {
        log::info!("using the built-in librespot player");
        return librespot::Engine::new(config, commands, events).run().await;
    }
    log::info!("playing through the Web API");
    #[cfg(debug_assertions)]
    let config = {
        let mut config = config;
        // A mock Web API's token means nothing to Spotify's servers.
        if std::env::var_os("EMBER_DEV_API_BASE").is_some() {
            config.speaker = false;
        }
        config
    };
    let engine = web::Engine::new(config, commands, events);
    // Debug builds can talk to a local mock of the Web API, for UI work
    // without a Spotify account.
    #[cfg(debug_assertions)]
    let engine = match std::env::var("EMBER_DEV_API_BASE") {
        Ok(base) => engine.with_endpoints(web::api::Endpoints {
            token_url: format!("{base}/api/token"),
            api_base: base,
        }),
        Err(_) => engine,
    };
    engine.run().await
}
