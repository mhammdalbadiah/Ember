//! UI-side playback state. Kept separate from the view so it can be tested.

use crate::engine::{PlaybackUpdate, TrackInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayStatus {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Playback {
    pub track: Option<TrackInfo>,
    pub status: PlayStatus,
    /// librespot volume, `0..=u16::MAX`.
    pub volume: u16,
    /// While the user drags the slider, engine volume echoes are ignored so
    /// the knob doesn't jump around.
    pub dragging_volume: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            track: None,
            status: PlayStatus::Idle,
            volume: u16::MAX / 2,
            dragging_volume: false,
        }
    }
}

impl Playback {
    pub fn apply(&mut self, update: PlaybackUpdate) {
        match update {
            PlaybackUpdate::Track(track) => self.track = Some(track),
            PlaybackUpdate::Loading => self.status = PlayStatus::Loading,
            PlaybackUpdate::Playing => self.status = PlayStatus::Playing,
            PlaybackUpdate::Paused => self.status = PlayStatus::Paused,
            PlaybackUpdate::Stopped => {
                self.status = PlayStatus::Idle;
                self.track = None;
            }
            PlaybackUpdate::Volume(volume) if !self.dragging_volume => self.volume = volume,
            PlaybackUpdate::Volume(_) => {}
        }
    }

    /// Flip play/pause immediately, before the engine confirms, so the
    /// button responds on the same frame.
    pub fn toggle_optimistic(&mut self) {
        self.status = match self.status {
            PlayStatus::Playing => PlayStatus::Paused,
            PlayStatus::Paused => PlayStatus::Playing,
            PlayStatus::Idle | PlayStatus::Loading => PlayStatus::Loading,
        };
    }

    pub fn drag_volume(&mut self, volume: u16) {
        self.dragging_volume = true;
        self.volume = volume;
    }

    pub fn release_volume(&mut self) {
        self.dragging_volume = false;
    }

    pub fn is_playing(&self) -> bool {
        self.status == PlayStatus::Playing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> TrackInfo {
        TrackInfo {
            uri: "spotify:track:x".into(),
            title: "Song".into(),
            artists: vec!["A".into(), "B".into()],
            album: Some("Album".into()),
            duration_ms: 1000,
        }
    }

    #[test]
    fn follows_engine_updates() {
        let mut p = Playback::default();
        p.apply(PlaybackUpdate::Track(track()));
        p.apply(PlaybackUpdate::Playing);
        assert!(p.is_playing());
        assert_eq!(p.track.as_ref().unwrap().artist_line(), "A, B");
        p.apply(PlaybackUpdate::Paused);
        assert_eq!(p.status, PlayStatus::Paused);
        p.apply(PlaybackUpdate::Stopped);
        assert_eq!(p.status, PlayStatus::Idle);
        assert!(p.track.is_none());
    }

    #[test]
    fn optimistic_toggle() {
        let mut p = Playback::default();
        p.toggle_optimistic();
        assert_eq!(p.status, PlayStatus::Loading);
        p.apply(PlaybackUpdate::Playing);
        p.toggle_optimistic();
        assert_eq!(p.status, PlayStatus::Paused);
        p.toggle_optimistic();
        assert_eq!(p.status, PlayStatus::Playing);
    }

    #[test]
    fn volume_echo_ignored_while_dragging() {
        let mut p = Playback::default();
        p.drag_volume(1000);
        p.apply(PlaybackUpdate::Volume(5));
        assert_eq!(p.volume, 1000);
        p.release_volume();
        p.apply(PlaybackUpdate::Volume(5));
        assert_eq!(p.volume, 5);
    }
}
