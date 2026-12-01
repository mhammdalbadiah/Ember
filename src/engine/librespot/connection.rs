//! Build a live Spotify connection: session, audio player and Connect device.

use std::{sync::Arc, time::Duration};

use librespot_connect::{ConnectConfig, Spirc};
use librespot_core::{
    authentication::Credentials,
    cache::Cache,
    config::{DeviceType, SessionConfig},
    session::Session,
};
use librespot_playback::{
    audio_backend,
    config::{AudioFormat, Bitrate, PlayerConfig},
    mixer::{self, MixerConfig},
    player::{Player, PlayerEventChannel},
};
use tokio::task::JoinHandle;

use super::ConnectFailure;
use crate::config::AppConfig;

/// Connecting includes DNS, the access point handshake and the Connect
/// registration. Past this, the network is almost certainly the problem.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A signed-in session that can play audio.
pub struct Connection {
    pub session: Session,
    pub spirc: Spirc,
    pub spirc_task: JoinHandle<()>,
    pub player: Arc<Player>,
    pub player_events: PlayerEventChannel,
    pub username: String,
    pub initial_volume: u16,
}

impl Connection {
    pub async fn open(
        config: &AppConfig,
        cache: Option<Cache>,
        credentials: Credentials,
    ) -> Result<Self, ConnectFailure> {
        ensure_audio_device().await?;

        let initial_volume = cache
            .as_ref()
            .and_then(Cache::volume)
            .unwrap_or(u16::MAX / 2);

        let session_config = SessionConfig {
            client_id: config.client_id.clone(),
            ..SessionConfig::default()
        };
        let session = Session::new(session_config, cache);

        let mixer = mixer::find(None)
            .ok_or_else(|| ConnectFailure::Other("no software mixer compiled in".into()))?(
            MixerConfig::default(),
        )
        .map_err(|e| ConnectFailure::Other(e.to_string()))?;

        let sink_builder = audio_backend::find(None)
            .ok_or_else(|| ConnectFailure::Other("no audio backend compiled in".into()))?;

        let player_config = PlayerConfig {
            bitrate: Bitrate::Bitrate320,
            normalisation: true,
            ..PlayerConfig::default()
        };
        let player = Player::new(
            player_config,
            session.clone(),
            mixer.get_soft_volume(),
            move || sink_builder(None, AudioFormat::default()),
        );
        let player_events = player.get_player_event_channel();

        let connect_config = ConnectConfig {
            name: config.device_name.clone(),
            device_type: DeviceType::Computer,
            initial_volume,
            ..ConnectConfig::default()
        };

        let spirc = tokio::time::timeout(
            CONNECT_TIMEOUT,
            Spirc::new(
                connect_config,
                session.clone(),
                credentials,
                player.clone(),
                mixer,
            ),
        )
        .await;

        let (spirc, spirc_future) = match spirc {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                log::warn!("connecting to Spotify failed: {e}");
                session.shutdown();
                return Err(ConnectFailure::from_error(&e));
            }
            Err(_) => {
                log::warn!("connecting to Spotify timed out");
                session.shutdown();
                return Err(ConnectFailure::Offline);
            }
        };

        let spirc_task = tokio::spawn(spirc_future);
        let username = session.username();
        log::info!("connected to Spotify as {username}");

        Ok(Self {
            session,
            spirc,
            spirc_task,
            player,
            player_events,
            username,
            initial_volume,
        })
    }

    /// Whether the account can stream. `None` while Spotify hasn't said yet.
    pub fn is_premium(&self) -> Option<bool> {
        self.session
            .get_user_attribute("type")
            .map(|t| t == "premium")
    }

    /// Pause, leave Spotify Connect and close the session.
    pub async fn close(mut self) {
        if let Err(e) = self.spirc.shutdown() {
            log::debug!("spirc shutdown: {e}");
        }
        if !self.spirc_task.is_finished()
            && tokio::time::timeout(Duration::from_millis(1500), &mut self.spirc_task)
                .await
                .is_err()
        {
            self.spirc_task.abort();
        }
        if !self.session.is_invalid() {
            self.session.shutdown();
        }
    }
}

/// Check for an output device first: the audio backend panics without one.
async fn ensure_audio_device() -> Result<(), ConnectFailure> {
    let found = tokio::task::spawn_blocking(|| {
        use cpal::traits::HostTrait;
        cpal::default_host().default_output_device().is_some()
    })
    .await
    .unwrap_or(false);
    if found {
        Ok(())
    } else {
        Err(ConnectFailure::NoAudioDevice)
    }
}
