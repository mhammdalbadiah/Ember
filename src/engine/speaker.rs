//! Ember's own speaker: a Spotify Connect device inside Ember, so music can
//! play without the Spotify app.
//!
//! The Web API engine stays in charge of everything (search, library, what's
//! playing). The speaker is just one more device it can play on, built with
//! librespot. Ember prefers it when nothing else is playing, and talks to it
//! directly for play, pause, skip, volume and seek, so those are instant.
//!
//! Spotify refuses to hand librespot the keys to decrypt songs for many
//! newer accounts (librespot issue #1649), and no client-side change fixes
//! that. So right after signing in, the speaker asks Spotify for the key of a
//! few songs. If Spotify says no, the speaker reports [`Unusable`] and Ember
//! keeps using the Spotify app, as before. Nothing is cached: if Spotify lifts
//! the block, the speaker works on the next start.
//!
//! Built only with the `librespot-backend` feature (on by default). Without
//! it, [`Speaker::start`] returns `None` and Ember uses the Spotify app.

use crate::{config::AppConfig, engine::web::api::Api};

/// What the speaker tells the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeakerEvent {
    /// Signed in, keys work, and the device is registered with Spotify.
    Ready,
    /// Ember can't play here; use the Spotify app instead.
    Unusable(Unusable),
    /// The connection dropped. Worth starting again later.
    Lost,
    /// Ember's player needs a sign-in of its own (see [`Speaker::start`]).
    NeedsSignIn,
}

/// Why Ember can't play music itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// Spotify won't give this account the keys to decrypt songs.
    KeysRefused,
    /// Spotify didn't accept the sign-in for playback.
    SignInRefused,
    PremiumRequired,
    NoAudioDevice,
    Other(String),
}

impl Unusable {
    /// One sentence on why, for a notice that ends with the fallback.
    pub fn user_message(&self) -> String {
        let why = match self {
            Self::KeysRefused => "Spotify won't let Ember play songs itself on this account \
                                  (a block on many newer accounts)"
                .to_owned(),
            Self::SignInRefused => {
                "Spotify turned down Ember's own player when it signed in".to_owned()
            }
            Self::PremiumRequired => "Built-in playback needs Spotify Premium".to_owned(),
            Self::NoAudioDevice => "Ember couldn't open your speakers or headphones".to_owned(),
            Self::Other(detail) => format!("Ember's built-in player couldn't start ({detail})"),
        };
        format!("{why}, so Ember plays through the Spotify app.")
    }

    /// Whether trying again later could help.
    pub fn may_recover(&self) -> bool {
        matches!(self, Self::NoAudioDevice)
    }
}

/// Direct controls, used while the speaker is the active device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerCommand {
    Play,
    Pause,
    Next,
    Previous,
    /// librespot's range, `0..=u16::MAX`.
    Volume(u16),
    Seek(u32),
}

/// A running speaker. Dropping it without [`Speaker::close`] still stops it,
/// just less politely.
pub struct Speaker {
    #[cfg(feature = "librespot-backend")]
    inner: imp::Handle,
}

impl Speaker {
    /// Whether this build can play music itself.
    pub const AVAILABLE: bool = cfg!(feature = "librespot-backend");

    /// Start signing in and checking keys in the background. Progress
    /// arrives through `emit`. `hint` is a track URI worth checking first
    /// (what the user last played). `None` when built without librespot.
    ///
    /// Spotify lets a player like this one sign in only with a token made
    /// for librespot's own client ID ([`crate::config::DEFAULT_CLIENT_ID`]).
    /// Once signed in, it is remembered (`credentials.json`), so this is
    /// needed only once. The sign-in comes from, in order: what was
    /// remembered, `login` (a token from a sign-in made for the player), or
    /// Ember's own sign-in when that uses librespot's client ID. With none of
    /// these, the speaker reports [`SpeakerEvent::NeedsSignIn`].
    #[allow(unused_variables)]
    pub fn start(
        config: &AppConfig,
        api: Api,
        login: Option<String>,
        hint: Option<String>,
        emit: impl Fn(SpeakerEvent) + Send + Sync + 'static,
    ) -> Option<Self> {
        #[cfg(feature = "librespot-backend")]
        {
            Some(Self {
                inner: imp::Handle::start(config.clone(), api, login, hint, emit),
            })
        }
        #[cfg(not(feature = "librespot-backend"))]
        {
            None
        }
    }

    /// Send a control. Returns false when the speaker has stopped.
    #[allow(unused_variables)]
    pub fn send(&self, command: SpeakerCommand) -> bool {
        #[cfg(feature = "librespot-backend")]
        {
            self.inner.send(command)
        }
        #[cfg(not(feature = "librespot-backend"))]
        {
            false
        }
    }

    /// Pause, leave Spotify Connect and sign out of the session.
    pub async fn close(self) {
        #[cfg(feature = "librespot-backend")]
        self.inner.close().await;
    }
}

#[cfg(feature = "librespot-backend")]
mod imp {
    use std::{sync::Arc, time::Duration};

    use librespot_core::{
        Error, SpotifyUri, authentication::Credentials, cache::Cache, config::SessionConfig,
        error::ErrorKind, session::Session,
    };
    use librespot_metadata::{Metadata, Track, audio::AudioFiles};
    use librespot_playback::player::PlayerEvent;
    use tokio::{
        sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
        task::JoinHandle,
        time::timeout,
    };

    use super::{SpeakerCommand, SpeakerEvent, Unusable};
    use crate::{
        config::AppConfig,
        engine::{
            librespot::{ConnectFailure, connection::Connection, open_cache},
            web::api::Api,
        },
    };

    /// Well-known songs that play almost everywhere, to check keys with.
    const PROBE_TRACKS: [&str; 3] = [
        "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
        "spotify:track:7qiZfU4dY1lWllzX7mPBI3",
        "spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
    ];
    /// Songs to ask keys for before giving a verdict.
    const PROBE_LIMIT: usize = 3;
    const METADATA_TIMEOUT: Duration = Duration::from_secs(6);
    /// How long `close` waits before giving up on a polite goodbye.
    const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
    /// How often to check that the audio output is still alive.
    const HEALTH_CHECK: Duration = Duration::from_secs(2);

    enum Control {
        Command(SpeakerCommand),
        Shutdown,
    }

    pub struct Handle {
        control: UnboundedSender<Control>,
        task: JoinHandle<()>,
    }

    impl Handle {
        pub fn start(
            config: AppConfig,
            api: Api,
            login: Option<String>,
            hint: Option<String>,
            emit: impl Fn(SpeakerEvent) + Send + Sync + 'static,
        ) -> Self {
            let (control, control_rx) = mpsc::unbounded_channel();
            let task = tokio::spawn(run(config, api, login, hint, Arc::new(emit), control_rx));
            Self { control, task }
        }

        pub fn send(&self, command: SpeakerCommand) -> bool {
            !self.task.is_finished() && self.control.send(Control::Command(command)).is_ok()
        }

        pub async fn close(mut self) {
            let _ = self.control.send(Control::Shutdown);
            if timeout(CLOSE_TIMEOUT, &mut self.task).await.is_err() {
                log::debug!("speaker didn't stop in time");
                self.task.abort();
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // `close` already finished the task; otherwise don't leave a
            // device playing with nobody to control it.
            let _ = self.control.send(Control::Shutdown);
        }
    }

    async fn run(
        config: AppConfig,
        api: Api,
        login: Option<String>,
        hint: Option<String>,
        emit: Arc<dyn Fn(SpeakerEvent) + Send + Sync>,
        mut control: UnboundedReceiver<Control>,
    ) {
        let cache = open_cache(&config);
        let remembered = cache.as_ref().and_then(Cache::credentials);
        let from_memory = remembered.is_some();
        let credentials = if let Some(credentials) = remembered {
            credentials
        } else if let Some(token) = login {
            Credentials::with_access_token(token)
        } else if !config.uses_custom_client_id() {
            match api.access_token().await {
                Ok(token) => Credentials::with_access_token(token),
                Err(e) => {
                    log::info!("speaker: no access token: {e}");
                    emit(SpeakerEvent::Lost);
                    return;
                }
            }
        } else {
            // A token for the user's own client ID gets the device in, but
            // librespot's next step (login5) then fails: BAD_REQUEST with
            // that client ID, INVALID_CREDENTIALS with librespot's.
            log::info!("speaker: needs its own sign-in");
            emit(SpeakerEvent::NeedsSignIn);
            return;
        };

        log::info!(
            "speaker: connecting ({})",
            if from_memory {
                "remembered sign-in"
            } else {
                "new sign-in"
            }
        );
        let mut config = config;
        config.client_id = SessionConfig::default().client_id;
        let mut conn = match Connection::open(&config, cache.clone(), credentials).await {
            Ok(conn) => conn,
            Err(failure) => {
                log::warn!("speaker: couldn't connect: {failure:?}");
                let denied = match &failure {
                    ConnectFailure::CredentialsRejected => true,
                    ConnectFailure::Other(detail) => is_login_denied(detail),
                    _ => false,
                };
                if denied && from_memory {
                    // Revoked or expired: forget it and ask again.
                    let _ = std::fs::remove_file(config.paths.credentials_file());
                    emit(SpeakerEvent::NeedsSignIn);
                    return;
                }
                emit(match failure {
                    _ if denied => SpeakerEvent::Unusable(Unusable::SignInRefused),
                    ConnectFailure::Offline => SpeakerEvent::Lost,
                    ConnectFailure::CredentialsRejected => {
                        SpeakerEvent::Unusable(Unusable::SignInRefused)
                    }
                    ConnectFailure::PremiumRequired => {
                        SpeakerEvent::Unusable(Unusable::PremiumRequired)
                    }
                    ConnectFailure::NoAudioDevice => {
                        SpeakerEvent::Unusable(Unusable::NoAudioDevice)
                    }
                    ConnectFailure::Other(detail) => {
                        SpeakerEvent::Unusable(Unusable::Other(detail))
                    }
                });
                return;
            }
        };

        if conn.is_premium() == Some(false) {
            emit(SpeakerEvent::Unusable(Unusable::PremiumRequired));
            conn.close().await;
            return;
        }

        // The audio thread stops at once if the sound output won't open.
        if conn.player.is_invalid() {
            log::warn!("speaker: the audio output didn't open");
            emit(SpeakerEvent::Unusable(Unusable::NoAudioDevice));
            conn.close().await;
            return;
        }

        let verdict = probe(&conn.session, hint.as_deref()).await;
        log::info!("speaker: key check: {verdict:?}");
        if verdict == Probe::Refused {
            emit(SpeakerEvent::Unusable(Unusable::KeysRefused));
            conn.close().await;
            return;
        }
        emit(SpeakerEvent::Ready);

        let mut health = tokio::time::interval(HEALTH_CHECK);
        loop {
            tokio::select! {
                _ = health.tick() => if conn.player.is_invalid() {
                    log::warn!("speaker: the audio output stopped");
                    emit(SpeakerEvent::Unusable(Unusable::NoAudioDevice));
                    break;
                },
                message = control.recv() => match message {
                    Some(Control::Command(command)) => apply(&conn, command),
                    Some(Control::Shutdown) | None => break,
                },
                event = conn.player_events.recv() => match event {
                    // A song that won't load may be region-locked, or the
                    // keys may have stopped coming. Ask again to tell which.
                    Some(PlayerEvent::Unavailable { track_id, .. }) => {
                        let uri = track_id.to_uri().ok();
                        if probe(&conn.session, uri.as_deref()).await == Probe::Refused {
                            emit(SpeakerEvent::Unusable(Unusable::KeysRefused));
                            break;
                        }
                    }
                    Some(_) => {}
                    None => {
                        emit(SpeakerEvent::Lost);
                        break;
                    }
                },
                _ = &mut conn.spirc_task => {
                    log::info!("speaker: Spotify Connect stopped");
                    emit(SpeakerEvent::Lost);
                    break;
                }
            }
        }
        conn.close().await;
        log::info!("speaker: stopped");
    }

    /// Spotify turned down the device's sign-in (login5).
    fn is_login_denied(detail: &str) -> bool {
        detail.contains("Login request was denied")
            || detail.contains("Couldn't successfully authenticate")
    }

    fn apply(conn: &Connection, command: SpeakerCommand) {
        let spirc = &conn.spirc;
        let result = match command {
            SpeakerCommand::Play => spirc.play(),
            SpeakerCommand::Pause => spirc.pause(),
            SpeakerCommand::Next => spirc.next(),
            SpeakerCommand::Previous => spirc.prev(),
            SpeakerCommand::Volume(v) => spirc.set_volume(v),
            SpeakerCommand::Seek(ms) => spirc.set_position_ms(ms),
        };
        if let Err(e) = result {
            log::debug!("speaker: {command:?} failed: {e}");
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Probe {
        /// Spotify sent a key: songs will play.
        Works,
        /// Spotify refused keys.
        Refused,
        /// Couldn't tell (network trouble, timeouts). Assume it works.
        Unknown,
    }

    /// Ask Spotify for the keys of a few songs.
    async fn probe(session: &Session, hint: Option<&str>) -> Probe {
        let mut answers = Vec::new();
        let candidates = hint
            .filter(|uri| uri.starts_with("spotify:track:"))
            .into_iter()
            .chain(PROBE_TRACKS);
        for uri in candidates {
            if answers.len() >= PROBE_LIMIT {
                break;
            }
            let Ok(SpotifyUri::Track { id }) = SpotifyUri::from_uri(uri) else {
                continue;
            };
            let track = match timeout(
                METADATA_TIMEOUT,
                Track::get(session, &SpotifyUri::Track { id }),
            )
            .await
            {
                Ok(Ok(track)) => track,
                Ok(Err(e)) => {
                    log::debug!("speaker: no metadata for {uri}: {e}");
                    continue;
                }
                Err(_) => continue,
            };
            let Some(file) = pick_file(&track.files) else {
                continue;
            };
            let answer = key_answer(session.audio_key().request(id, file).await);
            log::debug!("speaker: key for {uri}: {answer:?}");
            if answer == Probe::Works {
                return Probe::Works;
            }
            answers.push(answer);
        }
        verdict(&answers)
    }

    fn key_answer<T>(result: Result<T, Error>) -> Probe {
        match result {
            Ok(_) => Probe::Works,
            // librespot reports Spotify's key refusal as "unavailable" and a
            // missing answer as "aborted".
            Err(e) if e.kind == ErrorKind::Unavailable => Probe::Refused,
            Err(_) => Probe::Unknown,
        }
    }

    /// Refused only when every song Spotify answered for was refused, and
    /// at least two were (one song alone may be region-locked), or the only
    /// song that could be checked was.
    pub(super) fn verdict(answers: &[Probe]) -> Probe {
        if answers.contains(&Probe::Works) {
            return Probe::Works;
        }
        let refused = answers.iter().filter(|a| **a == Probe::Refused).count();
        if refused >= 2 || (refused == 1 && answers.len() == 1) {
            Probe::Refused
        } else {
            Probe::Unknown
        }
    }

    /// The file the player would pick: Ogg Vorbis, best quality first.
    fn pick_file(files: &AudioFiles) -> Option<librespot_core::FileId> {
        let mut vorbis: Vec<_> = files
            .iter()
            .filter(|(format, _)| AudioFiles::is_ogg_vorbis(**format))
            .collect();
        vorbis.sort_by_key(|(format, _)| std::cmp::Reverse(**format as i32));
        vorbis
            .first()
            .map(|(_, id)| **id)
            .or_else(|| files.values().next().copied())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn verdicts() {
            use Probe::*;
            assert_eq!(verdict(&[]), Unknown);
            assert_eq!(verdict(&[Refused]), Refused);
            assert_eq!(verdict(&[Refused, Refused]), Refused);
            assert_eq!(verdict(&[Refused, Unknown]), Unknown);
            assert_eq!(verdict(&[Refused, Unknown, Refused]), Refused);
            assert_eq!(verdict(&[Unknown, Unknown]), Unknown);
            assert_eq!(verdict(&[Refused, Works]), Works);
        }

        #[test]
        fn key_errors_are_classified() {
            assert_eq!(key_answer(Ok::<(), Error>(())), Probe::Works);
            assert_eq!(
                key_answer::<()>(Err(Error::unavailable("refused"))),
                Probe::Refused
            );
            assert_eq!(
                key_answer::<()>(Err(Error::aborted("timeout"))),
                Probe::Unknown
            );
        }

        #[test]
        fn denied_logins_are_recognised() {
            assert!(is_login_denied(
                "Invalid state { Login request was denied: BAD_REQUEST }"
            ));
            assert!(!is_login_denied("connection reset"));
        }

        #[test]
        fn probe_tracks_parse() {
            for uri in PROBE_TRACKS {
                assert!(matches!(
                    SpotifyUri::from_uri(uri),
                    Ok(SpotifyUri::Track { .. })
                ));
            }
        }
    }
}
