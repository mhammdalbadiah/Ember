//! The engine's event loop: one task that owns all Spotify state.

use std::{future::pending, time::Duration};

use librespot_connect::{LoadRequest, LoadRequestOptions};
use librespot_core::{authentication::Credentials, cache::Cache};
use librespot_playback::player::PlayerEvent;
use tokio::{
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::{Instant, sleep_until},
};

use super::{
    Command, ConnectFailure, ConnectionState, Event, PlaybackUpdate,
    connection::Connection,
    convert::{Mapped, map_player_event},
};
use crate::{
    auth::{AuthError, OAuthSettings, PendingSignIn},
    config::AppConfig,
    spotify::SpotifyLink,
};

/// If playback hasn't started this long after a play request, tell the user.
const LOAD_WATCHDOG: Duration = Duration::from_secs(10);
/// When to check whether the account is Premium after connecting.
const PREMIUM_CHECK_DELAYS: [Duration; 2] = [Duration::from_secs(4), Duration::from_secs(10)];
/// A connection that stayed up this long resets the reconnect backoff.
const STABLE_CONNECTION: Duration = Duration::from_secs(60);
/// How often to check that the audio thread is still alive.
const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Results from background tasks, tagged with the attempt they belong to so
/// results from cancelled attempts are ignored.
enum Internal {
    SignInUrl {
        attempt: u64,
        url: String,
        opened: bool,
    },
    SignInDone {
        attempt: u64,
        result: Result<String, AuthError>,
    },
    Connected {
        attempt: u64,
        result: Result<Connection, ConnectFailure>,
        saved: bool,
    },
}

/// What happened on the live connection.
enum Activity {
    Player(PlayerEvent),
    /// Spotify Connect stopped, usually because the session dropped.
    Lost,
}

pub struct Engine {
    config: AppConfig,
    commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
    internal_tx: UnboundedSender<Internal>,
    internal_rx: UnboundedReceiver<Internal>,
    http: reqwest::Client,
    cache: Option<Cache>,

    conn: Option<Connection>,
    connected_at: Option<Instant>,
    attempt: u64,
    sign_in_task: Option<JoinHandle<()>>,
    connect_task: Option<JoinHandle<()>>,
    /// Credentials to use for automatic reconnects.
    retry_credentials: Option<Credentials>,
    retry_failures: u32,
    retry_at: Option<Instant>,

    has_track: bool,
    load_deadline: Option<Instant>,
    premium_checks: usize,
    premium_check_at: Option<Instant>,
    next_health_check: Instant,
}

impl Engine {
    pub fn new(
        config: AppConfig,
        commands: UnboundedReceiver<Command>,
        events: UnboundedSender<Event>,
    ) -> Self {
        let (internal_tx, internal_rx) = mpsc::unbounded_channel();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        let cache = open_cache(&config);
        Self {
            config,
            commands,
            events,
            internal_tx,
            internal_rx,
            http,
            cache,
            conn: None,
            connected_at: None,
            attempt: 0,
            sign_in_task: None,
            connect_task: None,
            retry_credentials: None,
            retry_failures: 0,
            retry_at: None,
            has_track: false,
            load_deadline: None,
            premium_checks: 0,
            premium_check_at: None,
            next_health_check: Instant::now() + HEALTH_CHECK_INTERVAL,
        }
    }

    pub async fn run(mut self) {
        self.emit_state(ConnectionState::Starting);
        match self.saved_credentials() {
            Some(credentials) => self.connect(credentials, true),
            None => self.emit_state(ConnectionState::SignedOut { message: None }),
        }

        loop {
            let health_check_at = self.conn.as_ref().map(|_| self.next_health_check);
            tokio::select! {
                command = self.commands.recv() => match command {
                    Some(Command::Shutdown) | None => break,
                    Some(command) => self.handle_command(command),
                },
                Some(internal) = self.internal_rx.recv() => self.handle_internal(internal).await,
                activity = next_activity(&mut self.conn) => self.handle_activity(activity).await,
                _ = sleep_opt(self.retry_at) => {
                    self.retry_at = None;
                    self.reconnect();
                }
                _ = sleep_opt(self.load_deadline) => {
                    self.load_deadline = None;
                    self.on_playback_stalled();
                }
                _ = sleep_opt(self.premium_check_at) => {
                    self.premium_check_at = None;
                    self.check_premium().await;
                }
                _ = sleep_opt(health_check_at) => {
                    self.next_health_check = Instant::now() + HEALTH_CHECK_INTERVAL;
                    self.check_health().await;
                }
            }
        }

        self.shutdown().await;
    }

    // ---- commands ------------------------------------------------------

    fn handle_command(&mut self, command: Command) {
        log::debug!("command: {command:?}");
        match command {
            Command::SignIn => self.start_sign_in(),
            Command::CancelSignIn => {
                self.attempt += 1;
                abort(&mut self.sign_in_task);
                self.emit_state(ConnectionState::SignedOut { message: None });
            }
            Command::SignOut => {
                // Close asynchronously so the loop stays responsive.
                self.attempt += 1;
                abort(&mut self.sign_in_task);
                abort(&mut self.connect_task);
                self.retry_at = None;
                self.retry_credentials = None;
                if let Some(conn) = self.conn.take() {
                    tokio::spawn(conn.close());
                }
                self.forget_credentials();
                self.reset_playback();
                self.emit_state(ConnectionState::SignedOut { message: None });
            }
            Command::Retry => self.reconnect(),
            Command::PlayPause => {
                if self.has_track {
                    self.with_spirc(|s| s.play_pause());
                } else {
                    self.play_liked_songs();
                }
            }
            Command::Pause => self.with_spirc(|s| s.pause()),
            Command::Next => self.with_spirc(|s| s.next()),
            Command::Previous => self.with_spirc(|s| s.prev()),
            Command::SetVolume(volume) => self.with_spirc(|s| s.set_volume(volume)),
            Command::PlayLikedSongs => self.play_liked_songs(),
            Command::PlayLink(link) => self.play_link(&link),
            Command::TransferTo(_)
            | Command::SetClientId(_)
            | Command::SignInPlayer
            | Command::Seek(_)
            | Command::SetShuffle(_)
            | Command::SetRepeat(_)
            | Command::PlayUri(_)
            | Command::PlayFromStart
            | Command::PlayFrom { .. }
            | Command::OpenList { .. }
            | Command::LoadRecent
            | Command::LoadVideo(_)
            | Command::AddToQueue(_)
            | Command::Search(_)
            | Command::LoadPlaylists
            | Command::LoadQueue
            | Command::SetLiked { .. }
            | Command::CheckLiked(_) => {
                self.notice("That isn't available with the built-in player.")
            }
            Command::Shutdown => unreachable!("handled in run"),
        }
    }

    fn with_spirc(
        &self,
        f: impl FnOnce(&librespot_connect::Spirc) -> Result<(), librespot_core::Error>,
    ) {
        if let Some(conn) = &self.conn
            && let Err(e) = f(&conn.spirc)
        {
            log::warn!("Spotify Connect command failed: {e}");
        }
    }

    fn play_liked_songs(&mut self) {
        let Some(conn) = &self.conn else { return };
        let uri = format!("spotify:user:{}:collection", conn.username);
        self.load(LoadRequest::from_context_uri(uri, play_now()));
    }

    fn play_link(&mut self, link: &SpotifyLink) {
        let request = if link.is_track() {
            LoadRequest::from_tracks(vec![link.uri()], play_now())
        } else {
            LoadRequest::from_context_uri(link.uri(), play_now())
        };
        self.load(request);
    }

    fn load(&mut self, request: LoadRequest) {
        if self.conn.is_none() {
            return;
        }
        // Commands are ignored unless Ember is the active device, so claim it first.
        self.with_spirc(|s| s.activate());
        self.with_spirc(|s| s.load(request));
        self.emit(Event::Playback(PlaybackUpdate::Loading));
        self.load_deadline = Some(Instant::now() + LOAD_WATCHDOG);
    }

    // ---- sign-in -------------------------------------------------------

    fn start_sign_in(&mut self) {
        self.attempt += 1;
        let attempt = self.attempt;
        abort(&mut self.sign_in_task);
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
            let _ = tx.send(Internal::SignInUrl {
                attempt,
                url,
                opened,
            });
            let result = pending.finish(&http).await.map(|grant| grant.access_token);
            let _ = tx.send(Internal::SignInDone { attempt, result });
        }));
    }

    // ---- connecting ----------------------------------------------------

    fn saved_credentials(&self) -> Option<Credentials> {
        self.cache.as_ref().and_then(Cache::credentials)
    }

    fn connect(&mut self, credentials: Credentials, saved: bool) {
        self.attempt += 1;
        let attempt = self.attempt;
        abort(&mut self.connect_task);
        self.retry_at = None;
        self.retry_credentials = Some(credentials.clone());
        self.emit_state(ConnectionState::Connecting);

        let config = self.config.clone();
        let cache = self.cache.clone();
        let tx = self.internal_tx.clone();
        self.connect_task = Some(tokio::spawn(async move {
            let result = Connection::open(&config, cache, credentials).await;
            if let Err(mpsc::error::SendError(Internal::Connected {
                result: Ok(conn), ..
            })) = tx.send(Internal::Connected {
                attempt,
                result,
                saved,
            }) {
                // The engine is gone; don't leave a session running.
                conn.close().await;
            }
        }));
    }

    /// Connect again with the best credentials available.
    fn reconnect(&mut self) {
        if self.conn.is_some() || self.sign_in_task.is_some() {
            return;
        }
        // Prefer the long-lived saved credentials over a one-off access token.
        if let Some(credentials) = self.saved_credentials() {
            self.connect(credentials, true);
        } else if let Some(credentials) = self.retry_credentials.clone() {
            self.connect(credentials, false);
        } else {
            self.emit_state(ConnectionState::SignedOut { message: None });
        }
    }

    fn schedule_retry(&mut self, failure: &ConnectFailure) {
        let delay = backoff(self.retry_failures);
        self.retry_failures = self.retry_failures.saturating_add(1);
        self.retry_at = Some(Instant::now() + delay);
        self.emit_state(ConnectionState::Reconnecting {
            message: failure.user_message(),
            retry_in_secs: delay.as_secs(),
        });
    }

    async fn handle_internal(&mut self, internal: Internal) {
        match internal {
            Internal::SignInUrl {
                attempt,
                url,
                opened,
            } if attempt == self.attempt => {
                self.emit_state(ConnectionState::WaitingForBrowser {
                    url,
                    browser_opened: opened,
                });
            }
            Internal::SignInDone { attempt, result } if attempt == self.attempt => {
                self.sign_in_task = None;
                match result {
                    Ok(token) => self.connect(Credentials::with_access_token(token), false),
                    Err(e) => {
                        log::warn!("sign-in failed: {e}");
                        self.emit_state(ConnectionState::SignedOut {
                            message: Some(e.user_message()),
                        });
                    }
                }
            }
            Internal::Connected {
                attempt,
                result,
                saved,
            } if attempt == self.attempt => {
                self.connect_task = None;
                self.on_connected(result, saved);
            }
            Internal::Connected {
                result: Ok(conn), ..
            } => {
                // A cancelled attempt finished anyway.
                conn.close().await;
            }
            _ => {}
        }
    }

    fn on_connected(&mut self, result: Result<Connection, ConnectFailure>, saved: bool) {
        match result {
            Ok(conn) => {
                self.emit_state(ConnectionState::Connected {
                    username: conn.username.clone(),
                });
                self.emit(Event::Playback(PlaybackUpdate::Volume(conn.initial_volume)));
                self.conn = Some(conn);
                self.connected_at = Some(Instant::now());
                self.premium_checks = 0;
                self.premium_check_at = Some(Instant::now() + PREMIUM_CHECK_DELAYS[0]);
                self.next_health_check = Instant::now() + HEALTH_CHECK_INTERVAL;
            }
            Err(failure) => {
                log::warn!("connection failed: {failure:?}");
                match failure {
                    ConnectFailure::CredentialsRejected => {
                        self.retry_credentials = None;
                        if saved {
                            self.forget_credentials();
                        }
                        let message = if saved {
                            failure.user_message()
                        } else {
                            "Spotify didn't accept the sign-in. Please try again.".into()
                        };
                        self.emit_state(ConnectionState::SignedOut {
                            message: Some(message),
                        });
                    }
                    ConnectFailure::PremiumRequired | ConnectFailure::NoAudioDevice => {
                        self.emit_state(ConnectionState::Failed {
                            message: failure.user_message(),
                        });
                    }
                    ConnectFailure::Offline | ConnectFailure::Other(_) => {
                        self.schedule_retry(&failure)
                    }
                }
            }
        }
    }

    // ---- live connection -----------------------------------------------

    async fn handle_activity(&mut self, activity: Activity) {
        match activity {
            Activity::Player(event) => match map_player_event(event) {
                Mapped::Update(update) => {
                    match &update {
                        // A track being announced doesn't mean it plays: only
                        // Playing/Paused/Stopped end the wait.
                        PlaybackUpdate::Track(_) => self.has_track = true,
                        PlaybackUpdate::Playing | PlaybackUpdate::Paused => {
                            self.has_track = true;
                            self.load_deadline = None;
                        }
                        PlaybackUpdate::Stopped => {
                            self.has_track = false;
                            self.load_deadline = None;
                        }
                        PlaybackUpdate::Loading => {
                            self.load_deadline
                                .get_or_insert(Instant::now() + LOAD_WATCHDOG);
                        }
                        PlaybackUpdate::Volume(_)
                        | PlaybackUpdate::Position(_)
                        | PlaybackUpdate::Modes { .. } => {}
                    }
                    self.emit(Event::Playback(update));
                }
                Mapped::Unavailable => {
                    self.notice("That song isn't available on Spotify right now. Skipping it.")
                }
                Mapped::Ignore => {}
            },
            Activity::Lost => {
                log::warn!("Spotify connection lost");
                self.drop_connection().await;
                let stable = self
                    .connected_at
                    .is_some_and(|t| t.elapsed() >= STABLE_CONNECTION);
                if stable {
                    self.retry_failures = 0;
                }
                if self.saved_credentials().is_some() || self.retry_credentials.is_some() {
                    self.schedule_retry(&ConnectFailure::Offline);
                } else {
                    self.emit_state(ConnectionState::SignedOut { message: None });
                }
            }
        }
    }

    /// Playback was requested but audio never started.
    fn on_playback_stalled(&mut self) {
        if self.has_track {
            // Tracks load but never play. The usual cause is Spotify refusing
            // the audio decryption key (librespot logs "audio key error").
            log::warn!("playback stalled: a track loaded but audio never started");
            self.emit(Event::Playback(PlaybackUpdate::Paused));
            self.notice(
                "Spotify isn't sending playable audio to Ember. Some accounts are blocked \
                 from third-party players (look for \"audio key\" in the log).",
            );
        } else {
            self.notice(
                "Spotify didn't start playing. If your Liked Songs are empty, \
                 try pasting a playlist link instead.",
            );
        }
    }

    async fn check_premium(&mut self) {
        let Some(conn) = &self.conn else { return };
        match conn.is_premium() {
            Some(true) => {}
            Some(false) => {
                self.drop_connection().await;
                self.emit_state(ConnectionState::Failed {
                    message: ConnectFailure::PremiumRequired.user_message(),
                });
            }
            None => {
                self.premium_checks += 1;
                if let Some(delay) = PREMIUM_CHECK_DELAYS.get(self.premium_checks) {
                    self.premium_check_at = Some(Instant::now() + *delay);
                }
            }
        }
    }

    async fn check_health(&mut self) {
        let Some(conn) = &self.conn else { return };
        if conn.player.is_invalid() {
            log::error!("audio player stopped unexpectedly");
            self.drop_connection().await;
            self.emit_state(ConnectionState::Failed {
                message: "Audio output stopped working (was a device unplugged?). \
                          Press Retry to start it again."
                    .into(),
            });
        }
    }

    async fn drop_connection(&mut self) {
        if let Some(conn) = self.conn.take() {
            conn.close().await;
        }
        self.premium_check_at = None;
        self.reset_playback();
    }

    fn reset_playback(&mut self) {
        self.has_track = false;
        self.load_deadline = None;
        self.emit(Event::Playback(PlaybackUpdate::Stopped));
    }

    async fn shutdown(&mut self) {
        abort(&mut self.sign_in_task);
        abort(&mut self.connect_task);
        if let Some(conn) = self.conn.take() {
            conn.close().await;
        }
        self.emit(Event::Stopped);
    }

    // ---- helpers -------------------------------------------------------

    fn forget_credentials(&self) {
        let path = self.config.paths.credentials_file();
        match std::fs::remove_file(&path) {
            Ok(()) => log::info!("removed saved credentials"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("could not remove {}: {e}", path.display()),
        }
    }

    fn emit_state(&self, state: ConnectionState) {
        self.emit(Event::Connection(state));
    }

    fn notice(&self, text: &str) {
        self.emit(Event::Notice(text.to_owned()));
    }

    fn emit(&self, event: Event) {
        // The UI may already be gone while quitting; that's fine.
        let _ = self.events.send(event);
    }
}

fn play_now() -> LoadRequestOptions {
    LoadRequestOptions {
        start_playing: true,
        ..LoadRequestOptions::default()
    }
}

/// Retry delays: 2s, 4s, 8s, 16s, then every 30s.
pub fn backoff(failures: u32) -> Duration {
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

async fn next_activity(conn: &mut Option<Connection>) -> Activity {
    let Some(conn) = conn else {
        return pending().await;
    };
    tokio::select! {
        event = conn.player_events.recv() => match event {
            Some(event) => Activity::Player(event),
            None => Activity::Lost,
        },
        _ = &mut conn.spirc_task => Activity::Lost,
    }
}

pub(crate) fn open_cache(config: &AppConfig) -> Option<Cache> {
    let paths = &config.paths;
    let data = Some(paths.data_dir.as_path());
    match Cache::new(
        data,
        data,
        Some(paths.audio_cache_dir().as_path()),
        Some(config.audio_cache_limit),
    ) {
        Ok(cache) => Some(cache),
        Err(e) => {
            log::warn!("audio cache unavailable ({e}); continuing without it");
            Cache::new(data, data, None, None)
                .inspect_err(|e| log::error!("credential storage unavailable: {e}"))
                .ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_then_caps() {
        let secs: Vec<u64> = (0..7).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(secs, vec![2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(backoff(u32::MAX).as_secs(), 30);
    }
}
