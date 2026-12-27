//! The Web API engine loop.
//!
//! Every request runs in its own task and reports back through a channel, so
//! a slow request never delays the next command. Player state is polled
//! (faster while playing) and only changes are sent to the UI.

use std::{future::pending, time::Duration};

use tokio::{
    sync::{
        mpsc::{self, UnboundedReceiver, UnboundedSender},
        watch,
    },
    task::JoinHandle,
    time::{Instant, sleep, sleep_until},
};

use super::{
    api::{Api, ApiError, Endpoints, PlayTarget},
    browse,
    model::{Device, PlayerState, User, pick_device},
    token::{self, TokenSet, now_secs},
};
use crate::{
    auth::{AuthError, OAuthSettings, PendingSignIn, TokenGrant},
    config::{AppConfig, DEFAULT_CLIENT_ID, is_valid_client_id},
    engine::{
        CatalogItem, CatalogKind, Command, ConnectionState, DeviceInfo, Event, PlaybackUpdate,
        Repeat,
        speaker::{Speaker, SpeakerCommand, SpeakerEvent},
        videos::Videos,
        volume,
    },
};

// Spotify rate-limits per client ID over a rolling window. The player
// extrapolates progress between polls and polls again right when a track
// ends, so a calm pace costs nothing visible.
const POLL_PLAYING: Duration = Duration::from_secs(2);
const POLL_IDLE: Duration = Duration::from_secs(5);
/// Once nothing has played for [`IDLE_AFTER`], poll this slowly. Pressing a
/// key still checks at once, so this only delays noticing music started
/// elsewhere (a phone), and it spares the client ID's quota.
const POLL_ASLEEP: Duration = Duration::from_secs(30);
const IDLE_AFTER: Duration = Duration::from_secs(60);
const DEVICE_REFRESH: Duration = Duration::from_secs(30);
/// Check the result of a command this soon after it succeeds.
const CONFIRM_DELAY: Duration = Duration::from_millis(300);
/// Ignore polled play state and volume this long after the user changes them,
/// so a poll that raced the command doesn't flip the UI back.
const OPTIMISTIC_HOLD: Duration = Duration::from_millis(1500);
/// While the volume or position keeps changing (held keys, a dragged bar,
/// the mouse wheel), send at most one request per this interval. The first
/// change goes out at once; the last one always goes out.
const THROTTLE: Duration = Duration::from_millis(150);
/// Poll this long after a track should have ended, to pick up the next one.
const TRACK_END_SLACK: Duration = Duration::from_millis(250);
/// After a skip, poll this often until Spotify reports the new track…
const SKIP_POLL: Duration = Duration::from_millis(200);
/// …for at most this long. After that the skip is taken as not happening.
const SKIP_WAIT: Duration = Duration::from_secs(4);
/// How long to wait for the Spotify app to appear after opening it.
const DEVICE_WAIT: Duration = Duration::from_secs(20);
const NEEDS_SIGN_IN: &str = "Press E to let Ember play music itself, without the Spotify app. \
     It takes one more Spotify sign-in in your browser, only once.";
/// How long a play request waits for Ember's speaker to finish starting.
const SPEAKER_WAIT: Duration = Duration::from_secs(10);
/// How long Spotify may take to list Ember's speaker once it is ready.
const SPEAKER_LISTING_WAIT: Duration = Duration::from_secs(5);
/// Give up restarting a speaker that keeps dropping after this many tries.
const SPEAKER_MAX_RESTARTS: u32 = 6;
/// Look for speakers or headphones again after this long.
const SPEAKER_DEVICE_RETRY: Duration = Duration::from_secs(30);

/// Where Ember's own speaker is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerState {
    /// Not running: turned off, not built in, or waiting to restart.
    Off,
    /// Signing in and checking that Spotify sends keys.
    Starting,
    /// Can play.
    Ready,
    /// Spotify won't let Ember play here; the Spotify app plays instead.
    Unusable,
    /// Waiting for the user to sign Ember's player in (key E).
    NeedsSignIn,
}

/// Which device a play request may use when nothing is playing.
#[derive(Debug, Clone)]
struct Route {
    speaker: watch::Receiver<SpeakerState>,
    /// Ember's device name in Spotify's list.
    speaker_name: String,
}

/// A playback request, performed in a background task.
#[derive(Debug, Clone)]
enum Action {
    Play(PlayTarget),
    Pause,
    Next,
    Previous,
    Volume(u8),
    Seek(u32),
    Shuffle(bool),
    Repeat(Repeat),
    Queue(String),
    Transfer(String),
    /// Move playback from Ember's speaker to the Spotify app.
    ToApp,
}

impl Action {
    /// Whether this action should find (or open) a device when none is active.
    fn starts_playback(&self) -> bool {
        matches!(self, Self::Play(_))
    }

    async fn perform(&self, api: &Api, device: Option<&str>) -> Result<(), ApiError> {
        match self {
            Self::Play(target) => api.play(target, device).await,
            Self::Pause => api.pause(device).await,
            Self::Next => api.next(device).await,
            Self::Previous => api.previous(device).await,
            Self::Volume(percent) => api.set_volume(*percent, device).await,
            Self::Seek(ms) => api.seek(*ms, device).await,
            Self::Shuffle(on) => api.set_shuffle(*on, device).await,
            Self::Repeat(mode) => api.set_repeat(*mode, device).await,
            Self::Queue(uri) => api.add_to_queue(uri, device).await,
            Self::Transfer(id) => api.transfer(id, true).await,
            Self::ToApp => unreachable!("handled in perform_with_device"),
        }
    }
}

/// Results of background work, tagged with the session they belong to.
enum Internal {
    SignInUrl {
        session: u64,
        url: String,
        opened: bool,
    },
    SignInDone {
        session: u64,
        result: Result<TokenGrant, AuthError>,
    },
    Connected {
        session: u64,
        result: Result<(Api, User), ApiError>,
    },
    Polled {
        session: u64,
        result: Result<Option<Box<PlayerState>>, ApiError>,
    },
    Devices {
        session: u64,
        result: Result<Vec<Device>, ApiError>,
    },
    ActionDone {
        session: u64,
        result: Result<(), ApiError>,
    },
    /// The browser sign-in for Ember's player has a URL.
    PlayerSignInUrl {
        attempt: u64,
        url: String,
        opened: bool,
    },
    /// The browser sign-in for Ember's player finished.
    PlayerSignInDone {
        attempt: u64,
        result: Result<String, AuthError>,
    },
    /// News from Ember's speaker, tagged with the start it belongs to.
    Speaker {
        generation: u64,
        event: SpeakerEvent,
    },
    /// A search, playlist or queue lookup; the event goes straight to the UI.
    Query {
        session: u64,
        /// `None`: nothing to tell the UI.
        result: Result<Option<Event>, ApiError>,
    },
}

/// What the server last told us.
#[derive(Debug, Default)]
struct Snapshot {
    track_uri: Option<String>,
    /// The list it plays from, if any.
    context_uri: Option<String>,
    is_playing: bool,
    volume: Option<u8>,
    device_id: Option<String>,
    /// Whether the UI has the play state for the current track.
    status_sent: bool,
    /// Shuffle and repeat, once known.
    modes: Option<(bool, Repeat)>,
    /// Position at the last poll.
    progress_ms: u32,
}

/// A skip the UI already shows, waiting for Spotify to catch up.
#[derive(Debug)]
struct SkipWait {
    from_uri: Option<String>,
    from_progress: u32,
    until: Instant,
}

impl SkipWait {
    /// Whether `state` shows the skip happened: another track, or (for
    /// "previous" late in a song) the same one started over.
    fn landed(&self, state: Option<&PlayerState>) -> bool {
        let uri = state.and_then(|s| s.item.as_ref()).map(|i| i.uri.as_str());
        if uri != self.from_uri.as_deref() {
            return true;
        }
        let progress = state
            .and_then(|s| s.progress_ms)
            .map_or(0, |p| u32::try_from(p).unwrap_or(u32::MAX));
        progress.saturating_add(1500) < self.from_progress
    }
}

pub struct Engine {
    config: AppConfig,
    commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
    internal_tx: UnboundedSender<Internal>,
    internal_rx: UnboundedReceiver<Internal>,
    http: reqwest::Client,
    endpoints: Endpoints,

    /// Bumped whenever sign-in state changes; stale task results are dropped.
    session: u64,
    api: Option<Api>,
    user: Option<User>,
    sign_in_task: Option<JoinHandle<()>>,
    connect_task: Option<JoinHandle<()>>,
    /// Network trouble while connected; cleared by the next successful poll.
    degraded: bool,
    failures: u32,
    retry_at: Option<Instant>,

    next_poll: Option<Instant>,
    poll_in_flight: bool,
    next_devices: Option<Instant>,
    devices_in_flight: bool,
    snapshot: Snapshot,
    devices: Vec<DeviceInfo>,
    /// The play state the user asked for, until the server catches up.
    optimistic_playing: Option<(bool, Instant)>,
    hold_volume_until: Option<Instant>,
    hold_modes_until: Option<Instant>,
    hold_position_until: Option<Instant>,
    volume: Throttle<u8>,
    seek: Throttle<u32>,
    skip: Option<SkipWait>,
    /// Since when nothing has been playing.
    idle_since: Option<Instant>,

    /// Ember's own speaker, while it runs.
    speaker: Option<Speaker>,
    speaker_state: watch::Sender<SpeakerState>,
    /// Asks for song videos, once the player wants one.
    videos: Option<Videos>,
    /// Bumped on every speaker start, so news from an old one is ignored.
    speaker_generation: u64,
    speaker_restart_at: Option<Instant>,
    speaker_restarts: u32,
    /// The speaker's id in Spotify's device list, once seen there.
    speaker_device: Option<String>,
    /// The browser sign-in for the speaker, while it runs.
    player_sign_in: Option<JoinHandle<()>>,
    player_sign_in_attempt: u64,
}

/// Leading- and trailing-edge throttle for requests that repeat quickly.
#[derive(Debug)]
struct Throttle<T> {
    pending: Option<T>,
    /// When the pending value may go out.
    send_at: Option<Instant>,
    /// No new request before this.
    quiet_until: Option<Instant>,
}

impl<T> Default for Throttle<T> {
    fn default() -> Self {
        Self {
            pending: None,
            send_at: None,
            quiet_until: None,
        }
    }
}

impl<T> Throttle<T> {
    /// Offer a new value. Returns it when it should be sent right away.
    fn offer(&mut self, value: T, now: Instant) -> Option<T> {
        if self.quiet_until.is_some_and(|t| now < t) {
            self.pending = Some(value);
            self.send_at = self.quiet_until;
            None
        } else {
            self.pending = None;
            self.send_at = None;
            self.quiet_until = Some(now + THROTTLE);
            Some(value)
        }
    }

    /// The pending value, when its time has come.
    fn due(&mut self, now: Instant) -> Option<T> {
        self.send_at = None;
        let value = self.pending.take()?;
        self.quiet_until = Some(now + THROTTLE);
        Some(value)
    }

    fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn clear(&mut self) {
        *self = Self {
            pending: None,
            send_at: None,
            quiet_until: None,
        };
    }
}

impl Engine {
    pub fn new(
        config: AppConfig,
        commands: UnboundedReceiver<Command>,
        events: UnboundedSender<Event>,
    ) -> Self {
        let (internal_tx, internal_rx) = mpsc::unbounded_channel();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            config,
            commands,
            events,
            internal_tx,
            internal_rx,
            http,
            endpoints: Endpoints::default(),
            session: 0,
            api: None,
            user: None,
            sign_in_task: None,
            connect_task: None,
            degraded: false,
            failures: 0,
            retry_at: None,
            next_poll: None,
            poll_in_flight: false,
            next_devices: None,
            devices_in_flight: false,
            snapshot: Snapshot::default(),
            devices: Vec::new(),
            optimistic_playing: None,
            hold_volume_until: None,
            hold_modes_until: None,
            hold_position_until: None,
            volume: Throttle::default(),
            seek: Throttle::default(),
            skip: None,
            idle_since: None,
            speaker: None,
            videos: None,
            speaker_state: watch::Sender::new(SpeakerState::Off),
            speaker_generation: 0,
            speaker_restart_at: None,
            speaker_restarts: 0,
            speaker_device: None,
            player_sign_in: None,
            player_sign_in_attempt: 0,
        }
    }

    /// Use other API endpoints (tests).
    pub fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    pub async fn run(mut self) {
        self.emit_state(ConnectionState::Starting);
        self.emit(Event::ClientId {
            custom: self.config.uses_custom_client_id(),
        });
        self.connect_saved().await;

        loop {
            tokio::select! {
                command = self.commands.recv() => match command {
                    Some(Command::Shutdown) | None => break,
                    Some(command) => self.handle_command(command).await,
                },
                Some(internal) = self.internal_rx.recv() => self.handle_internal(internal).await,
                _ = sleep_opt(self.retry_at) => {
                    self.retry_at = None;
                    self.connect_saved().await;
                }
                _ = sleep_opt(self.next_poll) => self.start_poll(),
                _ = sleep_opt(self.next_devices) => self.start_device_refresh(),
                _ = sleep_opt(self.volume.send_at) => self.flush_volume(),
                _ = sleep_opt(self.seek.send_at) => self.flush_seek(),
                _ = sleep_opt(self.speaker_restart_at) => {
                    self.speaker_restart_at = None;
                    self.start_speaker();
                }
            }
        }

        abort(&mut self.sign_in_task);
        abort(&mut self.connect_task);
        // Music from Ember's own speaker stops with Ember. The Spotify app
        // keeps playing after Ember closes, like any remote.
        if let Some(speaker) = self.speaker.take() {
            speaker.close().await;
        }
        self.emit(Event::Stopped);
    }

    // ---- commands ------------------------------------------------------

    async fn handle_command(&mut self, command: Command) {
        log::debug!("command: {command:?}");
        // The user is here: poll at the normal pace again.
        self.idle_since = None;
        match command {
            Command::SignIn => self.start_sign_in(),
            Command::CancelSignIn => {
                self.session += 1;
                abort(&mut self.sign_in_task);
                self.emit_state(ConnectionState::SignedOut { message: None });
            }
            Command::SignOut => {
                token::delete(&self.config.paths.token_file()).await;
                // Ember's player's own sign-in too.
                let _ = tokio::fs::remove_file(self.config.paths.credentials_file()).await;
                self.saved_lists().clear().await;
                self.videos = None;
                self.disconnect(None);
            }
            Command::Retry => {
                if self.api.is_some() {
                    self.next_poll = Some(Instant::now());
                } else {
                    self.connect_saved().await;
                }
            }
            Command::SetClientId(id) => self.set_client_id(id).await,
            Command::SignInPlayer => self.start_player_sign_in(),
            Command::Shutdown => unreachable!("handled in run"),
            _ if self.api.is_none() => {}
            Command::PlayPause => {
                let playing = self.expected_playing();
                self.optimistic_playing = Some((!playing, Instant::now() + OPTIMISTIC_HOLD));
                if playing {
                    self.perform_or_local(Action::Pause, SpeakerCommand::Pause);
                } else {
                    self.perform_or_local(Action::Play(PlayTarget::Resume), SpeakerCommand::Play);
                }
            }
            Command::Pause => {
                self.optimistic_playing = Some((false, Instant::now() + OPTIMISTIC_HOLD));
                self.perform_or_local(Action::Pause, SpeakerCommand::Pause);
            }
            Command::Next => self.skip(Action::Next, SpeakerCommand::Next),
            Command::Previous => self.skip(Action::Previous, SpeakerCommand::Previous),
            Command::SetVolume(v) => {
                let now = Instant::now();
                self.hold_volume_until = Some(now + OPTIMISTIC_HOLD);
                // Ember's own speaker takes every step at once: no network
                // round trip, no rate limit.
                if self.local(SpeakerCommand::Volume(v), CONFIRM_DELAY) {
                    self.volume.clear();
                } else if let Some(percent) = self.volume.offer(volume::to_percent(v), now) {
                    self.perform(Action::Volume(percent));
                }
            }
            Command::PlayLikedSongs => {
                if let Some(user) = &self.user {
                    let uri = format!("spotify:user:{}:collection", user.id);
                    self.start_playing(PlayTarget::Context(uri));
                }
            }
            Command::PlayFromStart => self.play_from_start(),
            Command::PlayLink(link) => self.start_playing(play_target(&link.uri())),
            Command::PlayUri(uri) => self.start_playing(play_target(&uri)),
            Command::PlayFrom { list, track, rest } => self.start_playing(PlayTarget::From {
                context: list,
                track,
                rest,
            }),
            Command::OpenList { item, offset } => {
                let saved = self.saved_lists();
                self.query(move |api| async move {
                    match browse::load(&api, &item, offset, &saved).await {
                        Ok(listing) => Ok(Event::Listing { offset, listing }),
                        Err(ApiError::SignInRequired) => Err(ApiError::SignInRequired),
                        Err(e) => {
                            log::warn!("loading {} failed: {e}", item.uri);
                            Ok(Event::ListingFailed {
                                uri: item.uri,
                                message: browse::problem(&e),
                            })
                        }
                    }
                });
            }
            Command::LoadRecent => self.query_quiet(|api| async move {
                let played = api.recently_played().await?;
                let listens = played.iter().rev().filter_map(browse::listen).collect();
                Ok(Event::Recent(listens))
            }),
            Command::LoadVideo(uri) => {
                let events = self.events.clone();
                let config = &self.config;
                self.videos
                    .get_or_insert_with(|| {
                        Videos::start(config, move |event| {
                            let _ = events.send(event);
                        })
                    })
                    .ask(uri);
            }
            Command::Seek(ms) => self.seek_to(ms),
            Command::SetLiked { uri, liked } => {
                let events = self.events.clone();
                self.query(move |api| async move {
                    let result = if liked {
                        api.save_to_library(&[&uri]).await
                    } else {
                        api.remove_from_library(&[&uri]).await
                    };
                    if result.is_err() {
                        // The heart already changed: put it back.
                        let _ = events.send(Event::Liked {
                            uri: uri.clone(),
                            liked: !liked,
                        });
                    }
                    result.map(|()| Event::Liked { uri, liked })
                });
            }
            // A background check: if it fails, the heart just stays hidden.
            Command::CheckLiked(uri) => self.query_quiet(move |api| async move {
                let liked = api.library_contains(&[&uri]).await?;
                Ok(Event::Liked {
                    liked: liked.first().copied().unwrap_or(false),
                    uri,
                })
            }),
            Command::SetShuffle(on) => {
                let repeat = self.snapshot.modes.map_or(Repeat::Off, |m| m.1);
                self.set_modes(on, repeat);
                self.perform(Action::Shuffle(on));
            }
            Command::SetRepeat(mode) => {
                let shuffle = self.snapshot.modes.is_some_and(|m| m.0);
                self.set_modes(shuffle, mode);
                self.perform(Action::Repeat(mode));
            }
            Command::AddToQueue(uri) => {
                self.notice("Added to queue.");
                self.perform(Action::Queue(uri));
            }
            Command::Search(query) => self.query(move |api| async move {
                let items = api.search(&query).await?.catalog_items();
                Ok(Event::SearchResults { query, items })
            }),
            Command::LoadPlaylists => {
                let liked = self.user.as_ref().map(|user| CatalogItem {
                    kind: CatalogKind::Collection,
                    uri: format!("spotify:user:{}:collection", user.id),
                    name: "Liked Songs".into(),
                    detail: "Every song you've liked".into(),
                    ..CatalogItem::default()
                });
                let saved = self.saved_lists();
                let events = self.events.clone();
                self.query(move |api| async move {
                    // Last time's playlists show at once, while Spotify
                    // is asked for today's.
                    if let Some(items) = saved.playlists().await {
                        let _ = events.send(Event::Playlists(items));
                    }
                    let playlists = match api.playlists().await {
                        Ok(playlists) => playlists,
                        Err(ApiError::SignInRequired) => return Err(ApiError::SignInRequired),
                        // Shown in the library, which would otherwise keep
                        // saying "Loading".
                        Err(e) => {
                            log::warn!("loading playlists failed: {e}");
                            return Ok(Event::PlaylistsFailed(e.user_message()));
                        }
                    };
                    let items: Vec<CatalogItem> = liked
                        .into_iter()
                        .chain(playlists.iter().map(|p| p.catalog_item()))
                        .collect();
                    saved.keep_playlists(&items).await;
                    Ok(Event::Playlists(items))
                });
            }
            Command::LoadQueue => self.query(|api| async move {
                let queue = api.queue().await?;
                Ok(Event::Queue(queue.iter().map(|i| i.track_info()).collect()))
            }),
            Command::TransferTo(id) => {
                self.notice("Moving playback…");
                self.perform(Action::Transfer(id));
            }
        }
    }

    fn saved_lists(&self) -> browse::Saved {
        browse::Saved::new(self.config.paths.lists_dir())
    }

    fn start_playing(&mut self, target: PlayTarget) {
        self.optimistic_playing = Some((true, Instant::now() + OPTIMISTIC_HOLD));
        // Known before the next poll, so "from the first song" pressed right
        // after means this list.
        self.snapshot.context_uri = match &target {
            PlayTarget::Resume => self.snapshot.context_uri.take(),
            PlayTarget::Context(uri) | PlayTarget::ContextStart(uri) => Some(uri.clone()),
            PlayTarget::From { context, .. } => Some(context.clone()),
            PlayTarget::Tracks(_) => None,
        };
        self.perform(Action::Play(target));
    }

    /// Go back to the first song of the list that's playing, or to the start
    /// of a song playing on its own.
    fn play_from_start(&mut self) {
        if let Some(uri) = self.snapshot.context_uri.clone() {
            // Poll quickly until the first song is on, as after a skip.
            self.skip = Some(self.skip_wait());
            self.notice("Playing from the first song.");
            self.start_playing(PlayTarget::ContextStart(uri));
        } else if self.snapshot.track_uri.is_some() {
            self.notice("This song isn't part of a list, so it starts over.");
            self.seek_to(0);
            self.emit(Event::Playback(PlaybackUpdate::Position(0)));
        } else {
            self.notice("Nothing is playing yet.");
        }
    }

    fn seek_to(&mut self, ms: u32) {
        let now = Instant::now();
        self.hold_position_until = Some(now + OPTIMISTIC_HOLD);
        if self.local(SpeakerCommand::Seek(ms), CONFIRM_DELAY) {
            self.seek.clear();
        } else if let Some(ms) = self.seek.offer(ms, now) {
            self.perform(Action::Seek(ms));
        }
    }

    /// Run an action in the background.
    fn perform(&mut self, action: Action) {
        let Some(api) = self.api.clone() else { return };
        let session = self.session;
        let tx = self.internal_tx.clone();
        let events = self.events.clone();
        let route = Route {
            speaker: self.speaker_state.subscribe(),
            speaker_name: self.config.device_name.clone(),
        };
        tokio::spawn(async move {
            let result = perform_with_device(&api, &action, &events, &route).await;
            if let Err(e) = &result {
                log::warn!("{action:?} failed: {e}");
            }
            let _ = tx.send(Internal::ActionDone { session, result });
        });
    }

    /// Send a control straight to Ember's speaker when it is the device
    /// playing, then check the result soon. False when it isn't.
    fn local(&mut self, command: SpeakerCommand, confirm_in: Duration) -> bool {
        if !self.speaker_active() {
            return false;
        }
        let sent = self.speaker.as_ref().is_some_and(|s| s.send(command));
        if sent {
            self.poll_soon(confirm_in);
        }
        sent
    }

    fn perform_or_local(&mut self, action: Action, command: SpeakerCommand) {
        if !self.local(command, CONFIRM_DELAY) {
            self.perform(action);
        }
    }

    fn skip_wait(&self) -> SkipWait {
        SkipWait {
            from_uri: self.snapshot.track_uri.clone(),
            from_progress: self.snapshot.progress_ms,
            until: Instant::now() + SKIP_WAIT,
        }
    }

    /// Next or previous. The UI has already moved; poll quickly until
    /// Spotify has too, instead of waiting for the regular poll.
    fn skip(&mut self, action: Action, command: SpeakerCommand) {
        self.skip = Some(self.skip_wait());
        if !self.local(command, SKIP_POLL) {
            self.perform(action);
        }
    }

    /// Run a lookup in the background and pass its result to the UI.
    fn query<F, Fut>(&mut self, lookup: F)
    where
        F: FnOnce(Api) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Event, ApiError>> + Send,
    {
        let Some(api) = self.api.clone() else { return };
        let session = self.session;
        let tx = self.internal_tx.clone();
        tokio::spawn(async move {
            let result = lookup(api).await.map(Some);
            let _ = tx.send(Internal::Query { session, result });
        });
    }

    /// Like [`Self::query`], but failures (other than an expired sign-in)
    /// are only logged, not shown.
    fn query_quiet<F, Fut>(&mut self, lookup: F)
    where
        F: FnOnce(Api) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Event, ApiError>> + Send,
    {
        let Some(api) = self.api.clone() else { return };
        let session = self.session;
        let tx = self.internal_tx.clone();
        tokio::spawn(async move {
            let result = match lookup(api).await {
                Ok(event) => Ok(Some(event)),
                Err(ApiError::SignInRequired) => Err(ApiError::SignInRequired),
                Err(e) => {
                    log::debug!("background lookup failed: {e}");
                    Ok(None)
                }
            };
            let _ = tx.send(Internal::Query { session, result });
        });
    }

    /// Show new shuffle/repeat modes now and keep them until the server agrees.
    fn set_modes(&mut self, shuffle: bool, repeat: Repeat) {
        self.snapshot.modes = Some((shuffle, repeat));
        self.hold_modes_until = Some(Instant::now() + OPTIMISTIC_HOLD);
        self.emit(Event::Playback(PlaybackUpdate::Modes { shuffle, repeat }));
    }

    fn flush_volume(&mut self) {
        let now = Instant::now();
        if let Some(percent) = self.volume.due(now) {
            self.perform(Action::Volume(percent));
            // Anything that arrives while this is in flight waits a beat.
            self.hold_volume_until = Some(now + OPTIMISTIC_HOLD);
        }
    }

    fn flush_seek(&mut self) {
        let now = Instant::now();
        if let Some(ms) = self.seek.due(now) {
            self.perform(Action::Seek(ms));
            self.hold_position_until = Some(now + OPTIMISTIC_HOLD);
        }
    }

    fn expected_playing(&self) -> bool {
        match self.optimistic_playing {
            Some((playing, until)) if Instant::now() < until => playing,
            _ => self.snapshot.is_playing,
        }
    }

    async fn set_client_id(&mut self, id: String) {
        let id = id.trim().to_owned();
        let path = self.config.paths.client_id_file();
        let previous = self.config.client_id.clone();
        if id.is_empty() {
            let _ = tokio::fs::remove_file(&path).await;
            self.config.client_id = DEFAULT_CLIENT_ID.to_owned();
        } else if is_valid_client_id(&id) {
            if let Some(dir) = path.parent() {
                let _ = tokio::fs::create_dir_all(dir).await;
            }
            if let Err(e) = tokio::fs::write(&path, &id).await {
                log::warn!("could not save client ID: {e}");
            }
            self.config.client_id = id;
        } else {
            self.notice("That doesn't look like a Spotify client ID (32 letters and digits).");
            return;
        }
        self.emit(Event::ClientId {
            custom: self.config.uses_custom_client_id(),
        });
        if self.config.client_id == previous {
            self.notice("Client ID saved.");
            return;
        }
        // A sign-in belongs to the client ID it was made with, so start over,
        // even mid-retry.
        token::delete(&self.config.paths.token_file()).await;
        self.disconnect(None);
        self.notice("Client ID saved. Press enter to sign in.");
    }

    // ---- sign-in and connection ----------------------------------------

    fn start_sign_in(&mut self) {
        self.session += 1;
        let session = self.session;
        abort(&mut self.sign_in_task);
        abort(&mut self.connect_task);
        let settings = OAuthSettings {
            client_id: self.config.client_id.clone(),
            redirect_port: self.config.redirect_port,
        };
        let http = self.http.clone();
        let tx = self.internal_tx.clone();
        self.sign_in_task = Some(tokio::spawn(async move {
            let pending = match PendingSignIn::start(settings).await {
                Ok(pending) => pending,
                Err(e) => {
                    let _ = tx.send(Internal::SignInDone {
                        session,
                        result: Err(e),
                    });
                    return;
                }
            };
            let url = pending.url().to_string();
            let open_url = url.clone();
            let opened = tokio::task::spawn_blocking(move || open::that_detached(open_url))
                .await
                .map(|r| r.is_ok())
                .unwrap_or(false);
            let _ = tx.send(Internal::SignInUrl {
                session,
                url,
                opened,
            });
            let result = pending.finish(&http).await;
            let _ = tx.send(Internal::SignInDone { session, result });
        }));
    }

    async fn connect_saved(&mut self) {
        match token::load(&self.config.paths.token_file(), &self.config.client_id).await {
            Some(tokens) => self.connect(tokens),
            None => self.emit_state(ConnectionState::SignedOut { message: None }),
        }
    }

    fn connect(&mut self, tokens: TokenSet) {
        self.session += 1;
        let session = self.session;
        abort(&mut self.connect_task);
        self.retry_at = None;
        self.emit_state(ConnectionState::Connecting);

        let api = Api::new(
            self.http.clone(),
            self.endpoints.clone(),
            tokens,
            Some(self.config.paths.token_file()),
        );
        let tx = self.internal_tx.clone();
        self.connect_task = Some(tokio::spawn(async move {
            let result = api.me().await.map(|user| (api, user));
            let _ = tx.send(Internal::Connected { session, result });
        }));
    }

    /// Forget the connection and show the sign-in screen.
    fn disconnect(&mut self, message: Option<String>) {
        self.session += 1;
        abort(&mut self.sign_in_task);
        abort(&mut self.connect_task);
        self.api = None;
        self.user = None;
        self.retry_at = None;
        self.next_poll = None;
        self.next_devices = None;
        self.poll_in_flight = false;
        self.devices_in_flight = false;
        self.skip = None;
        abort(&mut self.player_sign_in);
        self.stop_speaker();
        self.reset_playback();
        self.emit_state(ConnectionState::SignedOut { message });
    }

    fn reset_playback(&mut self) {
        self.snapshot = Snapshot::default();
        self.optimistic_playing = None;
        self.volume.clear();
        self.seek.clear();
        self.devices.clear();
        self.emit(Event::Playback(PlaybackUpdate::Stopped));
        self.emit(Event::Devices(Vec::new()));
    }

    fn schedule_retry(&mut self, error: &ApiError) {
        let delay = match error {
            ApiError::RateLimited(after) => *after,
            _ => backoff(self.failures),
        };
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Some(Instant::now() + delay);
        self.emit_state(ConnectionState::Reconnecting {
            message: error.user_message(),
            retry_in_secs: delay.as_secs().max(1),
        });
    }

    // ---- background results --------------------------------------------

    async fn handle_internal(&mut self, internal: Internal) {
        match internal {
            Internal::SignInUrl {
                session,
                url,
                opened,
            } if session == self.session => {
                self.emit_state(ConnectionState::WaitingForBrowser {
                    url,
                    browser_opened: opened,
                });
            }
            Internal::SignInDone { session, result } if session == self.session => {
                self.sign_in_task = None;
                match result
                    .map(|grant| TokenSet::from_grant(&self.config.client_id, grant, now_secs()))
                {
                    Ok(Some(tokens)) => {
                        if let Err(e) = token::save(&self.config.paths.token_file(), &tokens).await
                        {
                            log::warn!("could not save sign-in: {e}");
                        }
                        self.connect(tokens);
                    }
                    Ok(None) => self.emit_state(ConnectionState::SignedOut {
                        message: Some(
                            "Spotify didn't return a complete sign-in. Please try again.".into(),
                        ),
                    }),
                    Err(e) => {
                        log::warn!("sign-in failed: {e}");
                        self.emit_state(ConnectionState::SignedOut {
                            message: Some(e.user_message()),
                        });
                    }
                }
            }
            Internal::Connected { session, result } if session == self.session => {
                self.connect_task = None;
                self.on_connected(result).await;
            }
            Internal::Polled { session, result } if session == self.session => {
                self.poll_in_flight = false;
                self.on_polled(result).await;
            }
            Internal::Devices { session, result } if session == self.session => {
                self.devices_in_flight = false;
                self.next_devices = Some(Instant::now() + DEVICE_REFRESH);
                match result {
                    Ok(devices) => {
                        if self.speaker_ready() {
                            self.speaker_device = speaker_id(&devices, &self.config.device_name);
                        }
                        self.set_devices(devices.iter().filter_map(Device::info).collect())
                    }
                    Err(e) => log::debug!("device refresh failed: {e}"),
                }
            }
            Internal::ActionDone { session, result } if session == self.session => match result {
                Ok(()) if self.skip.is_some() => self.poll_soon(SKIP_POLL),
                Ok(()) => self.poll_soon(CONFIRM_DELAY),
                Err(e) => self.on_action_failed(e).await,
            },
            Internal::PlayerSignInUrl {
                attempt,
                url,
                opened,
            } if attempt == self.player_sign_in_attempt => {
                if opened {
                    self.notice("Finish signing in to Spotify in your browser.");
                } else {
                    self.notice(&format!("Open this link to sign in Ember's player: {url}"));
                }
            }
            Internal::PlayerSignInDone { attempt, result }
                if attempt == self.player_sign_in_attempt =>
            {
                self.player_sign_in = None;
                match result {
                    Ok(token) => {
                        self.notice("Signed in. Starting Ember's player…");
                        self.restart_speaker(Some(token));
                    }
                    Err(e) => {
                        log::warn!("player sign-in failed: {e}");
                        self.notice(&e.user_message());
                    }
                }
            }
            Internal::Speaker { generation, event } if generation == self.speaker_generation => {
                self.on_speaker(event);
            }
            Internal::Query { session, result } if session == self.session => match result {
                Ok(Some(event)) => self.emit(event),
                Ok(None) => {}
                Err(ApiError::SignInRequired) => {
                    token::delete(&self.config.paths.token_file()).await;
                    self.disconnect(Some(ApiError::SignInRequired.user_message()));
                }
                Err(e) => {
                    log::warn!("lookup failed: {e}");
                    self.notice(&e.user_message());
                }
            },
            _ => log::trace!("dropping result from an earlier session"),
        }
    }

    async fn on_connected(&mut self, result: Result<(Api, User), ApiError>) {
        match result {
            Ok((api, user)) => {
                if user.is_premium() == Some(false) {
                    self.emit_state(ConnectionState::Failed {
                        message: "Ember needs a Spotify Premium account to control playback. \
                                  Upgrade at spotify.com/premium, then sign in again."
                            .into(),
                    });
                    return;
                }
                log::info!("signed in to Spotify as {}", user.id);
                self.failures = 0;
                self.degraded = false;
                self.emit_state(ConnectionState::Connected {
                    username: user.label(),
                });
                self.api = Some(api);
                self.user = Some(user);
                self.next_poll = Some(Instant::now());
                self.next_devices = Some(Instant::now());
                self.start_speaker();
            }
            Err(ApiError::SignInRequired) => {
                token::delete(&self.config.paths.token_file()).await;
                self.disconnect(Some(ApiError::SignInRequired.user_message()));
            }
            Err(e) => {
                log::warn!("connecting failed: {e}");
                match connect_failure(&e, self.config.uses_custom_client_id()) {
                    Some(message) => self.emit_state(ConnectionState::Failed { message }),
                    None => self.schedule_retry(&e),
                }
            }
        }
    }

    async fn on_action_failed(&mut self, error: ApiError) {
        // Undo the optimistic change: show what the server says.
        self.optimistic_playing = None;
        self.hold_volume_until = None;
        self.hold_modes_until = None;
        self.hold_position_until = None;
        if self.skip.take().is_some() {
            // The UI moved to a track that isn't playing: resend the real one.
            self.snapshot.track_uri = None;
        }
        self.emit_current_status();
        match error {
            ApiError::SignInRequired => {
                token::delete(&self.config.paths.token_file()).await;
                self.disconnect(Some(ApiError::SignInRequired.user_message()));
            }
            ApiError::RateLimited(after) => {
                self.next_poll = Some(Instant::now() + after);
                self.notice(&ApiError::RateLimited(after).user_message());
            }
            other => {
                self.notice(&other.user_message());
                self.poll_soon(CONFIRM_DELAY);
            }
        }
    }

    // ---- polling -------------------------------------------------------

    fn poll_soon(&mut self, delay: Duration) {
        let at = Instant::now() + delay;
        self.next_poll = Some(self.next_poll.map_or(at, |t| t.min(at)));
    }

    fn start_poll(&mut self) {
        self.next_poll = None;
        let Some(api) = self.api.clone() else { return };
        if self.poll_in_flight {
            // Poll again as soon as the current one lands.
            self.next_poll = Some(Instant::now() + CONFIRM_DELAY);
            return;
        }
        self.poll_in_flight = true;
        let session = self.session;
        let tx = self.internal_tx.clone();
        tokio::spawn(async move {
            let result = api.player().await.map(|s| s.map(Box::new));
            let _ = tx.send(Internal::Polled { session, result });
        });
    }

    fn start_device_refresh(&mut self) {
        self.next_devices = None;
        let Some(api) = self.api.clone() else { return };
        if self.devices_in_flight {
            return;
        }
        self.devices_in_flight = true;
        let session = self.session;
        let tx = self.internal_tx.clone();
        tokio::spawn(async move {
            let result = api.devices().await;
            let _ = tx.send(Internal::Devices { session, result });
        });
    }

    async fn on_polled(&mut self, result: Result<Option<Box<PlayerState>>, ApiError>) {
        let result = result.map(|s| s.map(|s| *s));
        match result {
            Ok(state) => {
                if self.degraded {
                    self.degraded = false;
                    self.failures = 0;
                    if let Some(user) = &self.user {
                        self.emit_state(ConnectionState::Connected {
                            username: user.label(),
                        });
                        // The UI cleared playback while degraded; resend it.
                        self.snapshot = Snapshot::default();
                        let devices = std::mem::take(&mut self.devices);
                        self.set_devices(devices);
                    }
                }
                if let Some(skip) = &self.skip {
                    let landed = skip.landed(state.as_ref());
                    if !landed && Instant::now() < skip.until {
                        // Spotify hasn't caught up. Keep the UI on the new
                        // track rather than flashing the old one back.
                        self.next_poll = Some(Instant::now() + SKIP_POLL);
                        return;
                    }
                    let same_track = state.as_ref().and_then(|s| s.item.as_ref()).map(|i| &i.uri)
                        == skip.from_uri.as_ref();
                    if same_track {
                        // Restarted, or the skip never happened: the UI may be
                        // showing a guess, so send the track again.
                        self.snapshot.track_uri = None;
                    }
                    self.skip = None;
                }
                let remaining = state.as_ref().and_then(remaining_ms);
                self.apply_state(state);
                let now = Instant::now();
                let idle_for = if self.snapshot.is_playing {
                    self.idle_since = None;
                    Duration::ZERO
                } else {
                    now - *self.idle_since.get_or_insert(now)
                };
                let mut interval = if self.snapshot.is_playing {
                    POLL_PLAYING
                } else if idle_for >= IDLE_AFTER {
                    POLL_ASLEEP
                } else {
                    POLL_IDLE
                };
                // Pick up the next track the moment this one ends.
                if let Some(ms) = remaining.filter(|_| self.snapshot.is_playing) {
                    interval = interval.min(Duration::from_millis(ms) + TRACK_END_SLACK);
                }
                if self.next_poll.is_none() {
                    self.next_poll = Some(Instant::now() + interval);
                }
            }
            Err(ApiError::SignInRequired) => {
                token::delete(&self.config.paths.token_file()).await;
                self.disconnect(Some(ApiError::SignInRequired.user_message()));
            }
            Err(ApiError::RateLimited(after)) => {
                log::warn!("rate limited for {after:?}");
                self.next_poll = Some(Instant::now() + after);
            }
            Err(e @ ApiError::Network(_)) => {
                let delay = backoff(self.failures);
                self.failures = self.failures.saturating_add(1);
                self.degraded = true;
                self.next_poll = Some(Instant::now() + delay);
                self.emit_state(ConnectionState::Reconnecting {
                    message: e.user_message(),
                    retry_in_secs: delay.as_secs(),
                });
            }
            Err(e) => {
                log::warn!("polling failed: {e}");
                self.next_poll = Some(Instant::now() + POLL_IDLE);
            }
        }
    }

    /// Compare with the last snapshot and tell the UI what changed.
    fn apply_state(&mut self, state: Option<PlayerState>) {
        let now = Instant::now();
        let Some(state) = state else {
            if self.snapshot.track_uri.is_some() || self.snapshot.is_playing {
                self.emit(Event::Playback(PlaybackUpdate::Stopped));
            }
            self.snapshot.track_uri = None;
            self.snapshot.context_uri = None;
            self.snapshot.is_playing = false;
            self.snapshot.status_sent = false;
            if self.snapshot.device_id.take().is_some() {
                self.mark_active(None);
            }
            return;
        };

        self.snapshot.context_uri = state.context.as_ref().and_then(|c| c.uri.clone());
        if let Some(item) = &state.item
            && self.snapshot.track_uri.as_deref() != Some(item.uri.as_str())
        {
            self.snapshot.track_uri = Some(item.uri.clone());
            // Always follow a new track with its play state: the UI may be
            // showing "loading" after choosing something to play, and the
            // state might not change (playing before, playing now).
            self.snapshot.status_sent = false;
            self.emit(Event::Playback(PlaybackUpdate::Track(item.track_info())));
        }

        // Play state: hold the user's choice until the server agrees or the hold expires.
        let held = match self.optimistic_playing {
            Some((wanted, until)) if now < until && wanted != state.is_playing => true,
            _ => {
                self.optimistic_playing = None;
                false
            }
        };
        if !held
            && self.snapshot.track_uri.is_some()
            && (!self.snapshot.status_sent || self.snapshot.is_playing != state.is_playing)
        {
            self.snapshot.is_playing = state.is_playing;
            self.snapshot.status_sent = true;
            self.emit_current_status();
        }

        if let Some(progress) = state.progress_ms
            && state.item.is_some()
            && !self.hold_position_until.is_some_and(|t| now < t)
            && !self.seek.is_pending()
        {
            let progress = u32::try_from(progress).unwrap_or(u32::MAX);
            self.snapshot.progress_ms = progress;
            self.emit(Event::Playback(PlaybackUpdate::Position(progress)));
        }

        let modes = (state.shuffle_state, state.repeat());
        if !self.hold_modes_until.is_some_and(|t| now < t) && self.snapshot.modes != Some(modes) {
            self.snapshot.modes = Some(modes);
            self.emit(Event::Playback(PlaybackUpdate::Modes {
                shuffle: modes.0,
                repeat: modes.1,
            }));
        }

        let device = state.device.as_ref();
        if let Some(percent) = device.and_then(|d| d.volume_percent) {
            let holding =
                self.hold_volume_until.is_some_and(|t| now < t) || self.volume.is_pending();
            if !holding && self.snapshot.volume != Some(percent) {
                self.snapshot.volume = Some(percent);
                self.emit(Event::Playback(PlaybackUpdate::Volume(
                    volume::from_percent(f32::from(percent)),
                )));
            }
        }

        let device_id = device.and_then(|d| d.id.clone());
        if self.speaker_ready()
            && let Some(device) = device.filter(|d| d.name == self.config.device_name)
        {
            self.speaker_device = device.id.clone();
        }
        if device_id != self.snapshot.device_id {
            self.snapshot.device_id = device_id.clone();
            let known = device_id
                .as_ref()
                .is_none_or(|id| self.devices.iter().any(|d| &d.id == id));
            if known {
                self.mark_active(device_id.as_deref());
            } else {
                // A device Ember hasn't seen yet: fetch the list now.
                self.next_devices = Some(now);
            }
        }
    }

    fn emit_current_status(&self) {
        let update = match (&self.snapshot.track_uri, self.snapshot.is_playing) {
            (None, _) => PlaybackUpdate::Stopped,
            (Some(_), true) => PlaybackUpdate::Playing,
            (Some(_), false) => PlaybackUpdate::Paused,
        };
        self.emit(Event::Playback(update));
    }

    fn mark_active(&mut self, id: Option<&str>) {
        let devices = self
            .devices
            .iter()
            .map(|d| DeviceInfo {
                is_active: Some(d.id.as_str()) == id,
                ..d.clone()
            })
            .collect();
        self.set_devices(devices);
    }

    fn set_devices(&mut self, devices: Vec<DeviceInfo>) {
        if devices != self.devices || devices.is_empty() {
            self.devices = devices.clone();
            self.emit(Event::Devices(devices));
        }
    }

    // ---- Ember's own speaker ---------------------------------------------

    fn start_speaker(&mut self) {
        self.start_speaker_with(None);
    }

    /// Stop the speaker if it runs, and start it again with a new sign-in.
    fn restart_speaker(&mut self, login: Option<String>) {
        self.speaker_generation += 1;
        if let Some(speaker) = self.speaker.take() {
            tokio::spawn(speaker.close());
        }
        self.speaker_device = None;
        self.speaker_restart_at = None;
        self.speaker_restarts = 0;
        self.set_speaker_state(SpeakerState::Off);
        self.start_speaker_with(login);
    }

    fn start_speaker_with(&mut self, login: Option<String>) {
        if !self.config.speaker || self.speaker.is_some() {
            return;
        }
        if *self.speaker_state.borrow() == SpeakerState::Unusable {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.speaker_generation += 1;
        let generation = self.speaker_generation;
        let tx = self.internal_tx.clone();
        self.speaker = Speaker::start(
            &self.config,
            api,
            login,
            self.snapshot.track_uri.clone(),
            move |event| {
                let _ = tx.send(Internal::Speaker { generation, event });
            },
        );
        if self.speaker.is_some() {
            log::info!("speaker: starting");
            self.set_speaker_state(SpeakerState::Starting);
        } else {
            log::info!("speaker: not built in (built with --no-default-features)");
        }
    }

    /// Stop the speaker and forget everything about it (signing out).
    fn stop_speaker(&mut self) {
        self.speaker_generation += 1;
        if let Some(speaker) = self.speaker.take() {
            tokio::spawn(speaker.close());
        }
        self.speaker_device = None;
        self.speaker_restart_at = None;
        self.speaker_restarts = 0;
        self.set_speaker_state(SpeakerState::Off);
    }

    fn on_speaker(&mut self, event: SpeakerEvent) {
        log::info!("speaker: {event:?}");
        let was_active = self.speaker_active();
        match event {
            SpeakerEvent::Ready => {
                self.speaker_restarts = 0;
                self.set_speaker_state(SpeakerState::Ready);
                // Learn its id in Spotify's list.
                self.next_devices = Some(Instant::now());
            }
            SpeakerEvent::Unusable(why) => {
                if let Some(speaker) = self.speaker.take() {
                    tokio::spawn(speaker.close());
                }
                self.speaker_device = None;
                self.notice(&why.user_message());
                if why.may_recover() {
                    self.set_speaker_state(SpeakerState::Off);
                    self.speaker_restart_at = Some(Instant::now() + SPEAKER_DEVICE_RETRY);
                } else {
                    self.set_speaker_state(SpeakerState::Unusable);
                }
                if was_active {
                    self.perform(Action::ToApp);
                }
            }
            SpeakerEvent::NeedsSignIn => {
                self.speaker = None;
                self.speaker_device = None;
                self.set_speaker_state(SpeakerState::NeedsSignIn);
                self.notice(NEEDS_SIGN_IN);
            }
            SpeakerEvent::Lost => {
                // The task has ended already.
                self.speaker = None;
                self.speaker_device = None;
                if self.speaker_restarts < SPEAKER_MAX_RESTARTS {
                    // Still on its way: a play pressed now waits for it
                    // rather than opening the Spotify app.
                    self.set_speaker_state(SpeakerState::Starting);
                    let delay = backoff(self.speaker_restarts);
                    self.speaker_restarts += 1;
                    self.speaker_restart_at = Some(Instant::now() + delay);
                    if was_active {
                        self.notice("Ember's player lost its connection. Reconnecting…");
                    }
                } else {
                    self.set_speaker_state(SpeakerState::Off);
                    self.notice(
                        "Ember's player keeps losing its connection, so Ember plays through \
                         the Spotify app for now.",
                    );
                }
            }
        }
    }

    /// Sign Ember's player in with librespot's client ID, in the browser.
    fn start_player_sign_in(&mut self) {
        if !self.config.speaker || !Speaker::AVAILABLE {
            self.notice("Ember's own player is off (started with --app or EMBER_SPEAKER=off).");
            return;
        }
        if self.api.is_none() {
            return;
        }
        self.player_sign_in_attempt += 1;
        let attempt = self.player_sign_in_attempt;
        abort(&mut self.player_sign_in);
        let settings = OAuthSettings {
            client_id: DEFAULT_CLIENT_ID.to_owned(),
            redirect_port: self.config.redirect_port,
        };
        let http = self.http.clone();
        let tx = self.internal_tx.clone();
        self.player_sign_in = Some(tokio::spawn(async move {
            let pending = match PendingSignIn::start(settings).await {
                Ok(pending) => pending,
                Err(e) => {
                    let _ = tx.send(Internal::PlayerSignInDone {
                        attempt,
                        result: Err(e),
                    });
                    return;
                }
            };
            let url = pending.url().to_string();
            let open_url = url.clone();
            let opened = tokio::task::spawn_blocking(move || open::that_detached(open_url))
                .await
                .map(|r| r.is_ok())
                .unwrap_or(false);
            let _ = tx.send(Internal::PlayerSignInUrl {
                attempt,
                url,
                opened,
            });
            let result = pending.finish(&http).await.map(|grant| grant.access_token);
            let _ = tx.send(Internal::PlayerSignInDone { attempt, result });
        }));
    }

    fn set_speaker_state(&self, state: SpeakerState) {
        self.speaker_state.send_replace(state);
    }

    fn speaker_ready(&self) -> bool {
        *self.speaker_state.borrow() == SpeakerState::Ready
    }

    /// Whether Ember's own speaker is the device playing.
    fn speaker_active(&self) -> bool {
        self.speaker_ready()
            && self.speaker_device.is_some()
            && self.speaker_device == self.snapshot.device_id
    }

    // ---- helpers -------------------------------------------------------

    fn emit_state(&self, state: ConnectionState) {
        self.emit(Event::Connection(state));
    }

    fn notice(&self, text: &str) {
        self.emit(Event::Notice(text.to_owned()));
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

/// Perform an action; if nothing is active, pick a device (Ember's own
/// speaker when it can play, else the Spotify app) and try again there.
async fn perform_with_device(
    api: &Api,
    action: &Action,
    events: &UnboundedSender<Event>,
    route: &Route,
) -> Result<(), ApiError> {
    if let Action::ToApp = action {
        let _ = events.send(Event::Notice("Moving playback to the Spotify app…".into()));
        let devices = api.devices().await?;
        let id = find_or_open_app(api, events, devices, &route.speaker_name).await?;
        return api.transfer(&id, true).await;
    }
    match action.perform(api, None).await {
        Err(ApiError::NoActiveDevice) if action.starts_playback() => {
            let device = find_or_open_device(api, events, route).await?;
            action.perform(api, Some(&device)).await
        }
        other => other,
    }
}

/// The id of a device to play on: Ember's speaker when it can play, then
/// another device, then the Spotify app, opened if necessary.
async fn find_or_open_device(
    api: &Api,
    events: &UnboundedSender<Event>,
    route: &Route,
) -> Result<String, ApiError> {
    let mut speaker = route.speaker.clone();
    if *speaker.borrow() == SpeakerState::Starting {
        let _ = events.send(Event::Notice("Starting Ember's player…".into()));
        let _ = tokio::time::timeout(
            SPEAKER_WAIT,
            speaker.wait_for(|s| *s != SpeakerState::Starting),
        )
        .await;
    }
    let state = *speaker.borrow();
    let ready = state == SpeakerState::Ready;
    if state == SpeakerState::Starting {
        log::info!("Ember's speaker still isn't ready; using another device");
        let _ = events.send(Event::Notice(
            "Ember's player is still connecting, so this plays through the Spotify app.".into(),
        ));
    }

    let mut devices = api.devices().await?;
    if ready {
        // Spotify can take a moment to list a device that just registered.
        let deadline = Instant::now() + SPEAKER_LISTING_WAIT;
        loop {
            if let Some(id) = speaker_id(&devices, &route.speaker_name) {
                return Ok(id);
            }
            if Instant::now() >= deadline {
                log::info!("Ember's speaker isn't listed; using another device");
                break;
            }
            sleep(Duration::from_secs(1)).await;
            devices = api.devices().await?;
        }
    }
    if state == SpeakerState::NeedsSignIn {
        let _ = events.send(Event::Notice(NEEDS_SIGN_IN.into()));
    }
    find_or_open_app(api, events, devices, &route.speaker_name).await
}

/// A device other than Ember's speaker, opening the Spotify app when there
/// is none.
async fn find_or_open_app(
    api: &Api,
    events: &UnboundedSender<Event>,
    devices: Vec<Device>,
    speaker_name: &str,
) -> Result<String, ApiError> {
    let others = |devices: Vec<Device>| -> Vec<Device> {
        devices
            .into_iter()
            .filter(|d| d.name != speaker_name)
            .collect()
    };
    if let Some(id) = pick_device(&others(devices)).and_then(|d| d.id.clone()) {
        return Ok(id);
    }

    log::info!("no Spotify device available; opening the Spotify app");
    let _ = events.send(Event::Notice("Opening Spotify…".into()));
    let opened = tokio::task::spawn_blocking(open_spotify_app)
        .await
        .unwrap_or(false);
    if !opened {
        return Err(ApiError::NoDevice);
    }

    // The app takes a few seconds to start: look after 1, 3, 6, 10 and 15 s
    // rather than every second, to go easy on the rate limit.
    let deadline = Instant::now() + DEVICE_WAIT;
    let mut pause = Duration::from_secs(1);
    while Instant::now() < deadline {
        sleep(pause).await;
        pause += Duration::from_secs(1);
        let devices = others(api.devices().await?);
        if let Some(id) = pick_device(&devices).and_then(|d| d.id.clone()) {
            let _ = events.send(Event::Notice("Playing through the Spotify app.".into()));
            return Ok(id);
        }
    }
    Err(ApiError::NoDevice)
}

/// Start the Spotify app. On macOS it starts hidden in the background and
/// on Windows minimized, so it doesn't take over the screen.
fn open_spotify_app() -> bool {
    #[cfg(windows)]
    if open_spotify_minimized() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        let hidden = std::process::Command::new("open")
            .args(["-g", "-j", "-a", "Spotify"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if hidden {
            return true;
        }
    }
    open::that_detached("spotify:").is_ok()
}

/// Windows: start `Spotify.exe --minimized` (the flag Spotify's own
/// start-up entry uses), from the classic installer's folder or the
/// Microsoft Store app's command alias. The app is detached from Ember's
/// console, so it keeps playing after Ember quits.
#[cfg(windows)]
fn open_spotify_minimized() -> bool {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let candidates = [
        std::env::var_os("APPDATA")
            .map(|d| std::path::PathBuf::from(d).join(r"Spotify\Spotify.exe")),
        std::env::var_os("LOCALAPPDATA")
            .map(|d| std::path::PathBuf::from(d).join(r"Microsoft\WindowsApps\Spotify.exe")),
    ];
    candidates
        .into_iter()
        .flatten()
        .filter(|p| p.exists())
        .any(|exe| {
            let started = std::process::Command::new(&exe)
                .arg("--minimized")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                .spawn()
                .is_ok();
            if started {
                log::info!("started {} --minimized", exe.display());
            }
            started
        })
}

/// Ember's own speaker in Spotify's device list.
fn speaker_id(devices: &[Device], name: &str) -> Option<String> {
    devices
        .iter()
        .find(|d| d.name == name && !d.is_restricted)
        .and_then(|d| d.id.clone())
}

/// Connection errors that retrying won't fix, with what to do instead.
fn connect_failure(error: &ApiError, custom_client_id: bool) -> Option<String> {
    match error {
        // The shared client ID is rate-limited for everyone using it; waiting
        // rarely helps.
        ApiError::RateLimited(_) if !custom_client_id => Some(
            "Spotify is limiting the shared client ID that Ember signs in with, so it can't \
             connect right now. Set up your own free client ID (press i): it takes about two \
             minutes and fixes this for good."
                .into(),
        ),
        ApiError::Restricted(_) | ApiError::Http { status: 403, .. } => Some(
            "Spotify refused this account for your client ID. In the Spotify developer \
             dashboard, open your app, go to User Management and add the email of your \
             Spotify account. Then press r."
                .into(),
        ),
        ApiError::PremiumRequired => Some(ApiError::PremiumRequired.user_message()),
        ApiError::Http { status, .. } if (400..500).contains(status) => Some(format!(
            "Spotify rejected Ember's sign-in (HTTP {status}). Press x to sign out and sign in \
             again. If it keeps happening, check your client ID (press i)."
        )),
        _ => None,
    }
}

/// Tracks and episodes play on their own; anything else is a context.
fn play_target(uri: &str) -> PlayTarget {
    if uri.starts_with("spotify:track:") || uri.starts_with("spotify:episode:") {
        PlayTarget::Tracks(vec![uri.to_owned()])
    } else {
        PlayTarget::Context(uri.to_owned())
    }
}

/// Milliseconds left in the current item, when Spotify said.
fn remaining_ms(state: &PlayerState) -> Option<u64> {
    let item = state.item.as_ref()?;
    let progress = state.progress_ms?;
    Some(u64::from(item.duration_ms).saturating_sub(progress))
}

/// Retry delays: 2s, 4s, 8s, 16s, then every 30s.
fn backoff(failures: u32) -> Duration {
    Duration::from_secs((2u64 << failures.min(4)).min(30))
}

fn abort(task: &mut Option<JoinHandle<()>>) {
    if let Some(task) = task.take() {
        task.abort();
    }
}

async fn sleep_opt(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn skip_lands_on_a_new_track_or_a_restart() {
        let state = |uri: &str, progress: u64| -> PlayerState {
            serde_json::from_value(serde_json::json!({
                "is_playing": true,
                "progress_ms": progress,
                "item": {"uri": uri, "name": "x", "duration_ms": 200000, "artists": []}
            }))
            .unwrap()
        };
        let skip = SkipWait {
            from_uri: Some("spotify:track:a".into()),
            from_progress: 90_000,
            until: Instant::now(),
        };
        assert!(!skip.landed(Some(&state("spotify:track:a", 92_000))));
        assert!(skip.landed(Some(&state("spotify:track:b", 0))));
        assert!(skip.landed(Some(&state("spotify:track:a", 300))));
        assert!(skip.landed(None));
    }

    use super::*;

    #[test]
    fn connect_failures_that_need_the_user() {
        let limited = ApiError::RateLimited(Duration::from_secs(30));
        assert!(
            connect_failure(&limited, false)
                .unwrap()
                .contains("press i")
        );
        assert_eq!(connect_failure(&limited, true), None, "own ID: just retry");
        let refused = ApiError::Http {
            status: 403,
            message: "user not registered".into(),
        };
        assert!(
            connect_failure(&refused, true)
                .unwrap()
                .contains("User Management")
        );
        assert_eq!(connect_failure(&ApiError::Network("x".into()), false), None);
    }

    #[test]
    fn throttle_sends_the_first_and_last_of_a_burst() {
        let t0 = Instant::now();
        let mut t = Throttle::default();
        assert_eq!(t.offer(1, t0), Some(1), "the first goes out at once");
        assert_eq!(t.offer(2, t0 + Duration::from_millis(20)), None);
        assert_eq!(t.offer(3, t0 + Duration::from_millis(40)), None);
        assert!(t.is_pending());
        assert_eq!(t.send_at, Some(t0 + THROTTLE));
        assert_eq!(t.due(t0 + THROTTLE), Some(3), "only the latest is sent");
        assert_eq!(t.due(t0 + THROTTLE), None);
        // After a quiet spell, the next change is immediate again.
        assert_eq!(t.offer(4, t0 + THROTTLE * 3), Some(4));
    }

    /// A Web API that lists these devices and accepts everything else.
    async fn devices_api(devices: serde_json::Value) -> Api {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let body = serde_json::json!({ "devices": devices }).to_string();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let body = body.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf).await;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                         content-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                });
            }
        });
        let tokens = TokenSet {
            client_id: DEFAULT_CLIENT_ID.into(),
            access_token: "token".into(),
            refresh_token: "refresh".into(),
            expires_at: now_secs() + 3600,
        };
        Api::new(
            reqwest::Client::new(),
            Endpoints {
                api_base: base.clone(),
                token_url: format!("{base}/api/token"),
            },
            tokens,
            None,
        )
    }

    fn device(id: &str, name: &str, kind: &str) -> serde_json::Value {
        serde_json::json!({"id": id, "name": name, "type": kind, "is_active": false,
                           "is_restricted": false})
    }

    fn route(state: SpeakerState) -> (watch::Sender<SpeakerState>, Route) {
        let (tx, rx) = watch::channel(state);
        let route = Route {
            speaker: rx,
            speaker_name: "Ember".into(),
        };
        (tx, route)
    }

    #[tokio::test]
    async fn ember_plays_itself_when_its_speaker_is_ready() {
        let api = devices_api(serde_json::json!([
            device("phone", "Phone", "Smartphone"),
            device("app", "MacBook", "Computer"),
            device("ember", "Ember", "Computer"),
        ]))
        .await;
        let (events, _rx) = mpsc::unbounded_channel();
        let (_keep, ready) = route(SpeakerState::Ready);
        assert_eq!(
            find_or_open_device(&api, &events, &ready).await.unwrap(),
            "ember"
        );
    }

    #[tokio::test]
    async fn the_app_plays_when_ember_cannot() {
        let api = devices_api(serde_json::json!([
            device("ember", "Ember", "Computer"),
            device("phone", "Phone", "Smartphone"),
            device("app", "MacBook", "Computer"),
        ]))
        .await;
        let (events, _rx) = mpsc::unbounded_channel();
        let (_keep, refused) = route(SpeakerState::Unusable);
        assert_eq!(
            find_or_open_device(&api, &events, &refused).await.unwrap(),
            "app"
        );
    }

    #[tokio::test]
    async fn a_play_waits_for_the_speaker_to_start() {
        let api = devices_api(serde_json::json!([
            device("app", "MacBook", "Computer"),
            device("ember", "Ember", "Computer"),
        ]))
        .await;
        let (events, _rx) = mpsc::unbounded_channel();
        let (state, starting) = route(SpeakerState::Starting);
        tokio::spawn(async move {
            sleep(Duration::from_millis(100)).await;
            state.send_replace(SpeakerState::Ready);
            // Keep the sender alive while the request waits.
            sleep(Duration::from_secs(2)).await;
        });
        assert_eq!(
            find_or_open_device(&api, &events, &starting).await.unwrap(),
            "ember"
        );
    }

    #[test]
    fn backoff_grows_then_caps() {
        let secs: Vec<u64> = (0..7).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(secs, vec![2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn links_become_play_targets() {
        assert_eq!(
            play_target("spotify:track:4uLU6hMCjMI75M1A2tKUQC"),
            PlayTarget::Tracks(vec!["spotify:track:4uLU6hMCjMI75M1A2tKUQC".into()])
        );
        assert_eq!(
            play_target("spotify:album:4uLU6hMCjMI75M1A2tKUQC"),
            PlayTarget::Context("spotify:album:4uLU6hMCjMI75M1A2tKUQC".into())
        );
        assert_eq!(
            play_target("spotify:user:me:collection"),
            PlayTarget::Context("spotify:user:me:collection".into())
        );
    }
}
