//! Map librespot player events and metadata to Ember's own types.

use librespot_metadata::audio::{AudioItem, UniqueFields};
use librespot_playback::player::PlayerEvent;

use super::{PlaybackUpdate, TrackInfo};

/// What a librespot player event means for Ember.
#[derive(Debug, PartialEq)]
pub enum Mapped {
    Update(PlaybackUpdate),
    /// The requested track can't be played (region lock, removed, ...).
    Unavailable,
    /// Something Ember doesn't use (yet).
    Ignore,
}

pub fn map_player_event(event: PlayerEvent) -> Mapped {
    use PlayerEvent as E;
    match event {
        E::TrackChanged { audio_item } => {
            Mapped::Update(PlaybackUpdate::Track(track_info(&audio_item)))
        }
        E::Loading { .. } => Mapped::Update(PlaybackUpdate::Loading),
        E::Playing { .. } => Mapped::Update(PlaybackUpdate::Playing),
        E::Paused { .. } => Mapped::Update(PlaybackUpdate::Paused),
        E::Stopped { .. } => Mapped::Update(PlaybackUpdate::Stopped),
        E::VolumeChanged { volume } => Mapped::Update(PlaybackUpdate::Volume(volume)),
        E::Unavailable { .. } => Mapped::Unavailable,
        _ => Mapped::Ignore,
    }
}

pub fn track_info(item: &AudioItem) -> TrackInfo {
    let (artists, album) = match &item.unique_fields {
        UniqueFields::Track { artists, album, .. } => (
            artists.iter().map(|a| a.name.clone()).collect(),
            Some(album.clone()),
        ),
        UniqueFields::Episode { show_name, .. } => (vec![show_name.clone()], None),
        UniqueFields::Local { artists, album, .. } => {
            (artists.iter().cloned().collect(), album.clone())
        }
    };
    TrackInfo {
        uri: item.uri.clone(),
        title: item.name.clone(),
        artists,
        album: album.filter(|a| !a.is_empty()),
        duration_ms: item.duration_ms,
        ..TrackInfo::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librespot_core::SpotifyUri;

    fn uri() -> SpotifyUri {
        SpotifyUri::from_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQC").unwrap()
    }

    #[test]
    fn maps_transport_events() {
        let id = 1;
        assert_eq!(
            map_player_event(PlayerEvent::Playing {
                play_request_id: id,
                track_id: uri(),
                position_ms: 0
            }),
            Mapped::Update(PlaybackUpdate::Playing)
        );
        assert_eq!(
            map_player_event(PlayerEvent::Paused {
                play_request_id: id,
                track_id: uri(),
                position_ms: 5
            }),
            Mapped::Update(PlaybackUpdate::Paused)
        );
        assert_eq!(
            map_player_event(PlayerEvent::Stopped {
                play_request_id: id,
                track_id: uri()
            }),
            Mapped::Update(PlaybackUpdate::Stopped)
        );
        assert_eq!(
            map_player_event(PlayerEvent::VolumeChanged { volume: 42 }),
            Mapped::Update(PlaybackUpdate::Volume(42))
        );
        assert_eq!(
            map_player_event(PlayerEvent::Unavailable {
                play_request_id: id,
                track_id: uri()
            }),
            Mapped::Unavailable
        );
        assert_eq!(
            map_player_event(PlayerEvent::Preloading { track_id: uri() }),
            Mapped::Ignore
        );
    }
}
