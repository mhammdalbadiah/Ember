//! What the player shows, kept apart from drawing so it can be tested.
//!
//! The Web API reports the position about once a second; in between, the
//! position is extrapolated from the clock so the progress bar moves
//! smoothly. Small corrections from the server are ignored to avoid jitter.

use std::time::{Duration, Instant};

use crate::engine::{PlaybackUpdate, Repeat, TrackInfo, volume};

/// Reported positions closer than this to the extrapolated one are ignored.
const DRIFT_TOLERANCE_MS: i64 = 1200;
/// A jump in position (a seek, or Spotify correcting us) glides the
/// progress bar to the new spot over this long instead of teleporting.
pub const SEEK_GLIDE: Duration = Duration::from_millis(260);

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
    /// `0..=100`.
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    position_ms: u32,
    position_at: Instant,
    /// Where the bar was shown when the position last jumped, and when.
    glide: Option<(f64, Instant)>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            track: None,
            status: PlayStatus::Idle,
            volume: 50,
            shuffle: false,
            repeat: Repeat::Off,
            position_ms: 0,
            position_at: Instant::now(),
            glide: None,
        }
    }
}

impl Playback {
    /// Apply an engine update. Returns true when the track changed.
    pub fn apply(&mut self, update: PlaybackUpdate, now: Instant) -> bool {
        match update {
            PlaybackUpdate::Track(track) => {
                let changed = self.track.as_ref().map(|t| &t.uri) != Some(&track.uri);
                if changed {
                    self.glide = None;
                    self.anchor(0, now);
                }
                self.track = Some(track);
                return changed;
            }
            PlaybackUpdate::Loading => self.status = PlayStatus::Loading,
            PlaybackUpdate::Playing => self.set_status(PlayStatus::Playing, now),
            PlaybackUpdate::Paused => self.set_status(PlayStatus::Paused, now),
            PlaybackUpdate::Stopped => {
                self.status = PlayStatus::Idle;
                let changed = self.track.take().is_some();
                self.anchor(0, now);
                return changed;
            }
            PlaybackUpdate::Volume(v) => self.volume = volume::to_percent(v),
            PlaybackUpdate::Position(ms) => {
                let drift = i64::from(ms) - i64::from(self.position(now));
                if !self.is_playing() || drift.abs() > DRIFT_TOLERANCE_MS {
                    self.jump(ms, now);
                }
            }
            PlaybackUpdate::Modes { shuffle, repeat } => {
                self.shuffle = shuffle;
                self.repeat = repeat;
            }
        }
        false
    }

    /// The position right now, in milliseconds.
    pub fn position(&self, now: Instant) -> u32 {
        let mut ms = self.position_ms;
        if self.is_playing() {
            let elapsed = now.saturating_duration_since(self.position_at).as_millis();
            ms = ms.saturating_add(u32::try_from(elapsed).unwrap_or(u32::MAX));
        }
        match &self.track {
            Some(t) if t.duration_ms > 0 => ms.min(t.duration_ms),
            _ => ms,
        }
    }

    /// Progress through the track, `0.0..=1.0`.
    pub fn progress(&self, now: Instant) -> f64 {
        match &self.track {
            Some(t) if t.duration_ms > 0 => {
                f64::from(self.position(now)) / f64::from(t.duration_ms)
            }
            _ => 0.0,
        }
    }

    /// Progress as the bar shows it: like [`Self::progress`], but easing
    /// to a new spot after a jump instead of teleporting there.
    pub fn shown_progress(&self, now: Instant) -> f64 {
        let target = self.progress(now);
        match self.glide {
            Some((from, at)) => {
                let t = now.saturating_duration_since(at).as_secs_f64() / SEEK_GLIDE.as_secs_f64();
                if t >= 1.0 {
                    target
                } else {
                    // Ease out (quintic): quick to leave, soft to land.
                    let eased = 1.0 - (1.0 - t).powi(5);
                    from + (target - from) * eased
                }
            }
            None => target,
        }
    }

    /// Whether the bar is gliding after a jump.
    pub fn is_gliding(&self, now: Instant) -> bool {
        self.glide
            .is_some_and(|(_, at)| now.saturating_duration_since(at) < SEEK_GLIDE)
    }

    /// Move to `ms` straight away, before Spotify confirms. Returns the
    /// clamped position. The bar glides there.
    pub fn seek(&mut self, ms: i64, now: Instant) -> u32 {
        let target = self.clamp_seek(ms);
        self.jump(target, now);
        target
    }

    /// Like [`Self::seek`], but the bar snaps (dragging it follows the
    /// pointer exactly).
    pub fn seek_snap(&mut self, ms: i64, now: Instant) -> u32 {
        let target = self.clamp_seek(ms);
        self.glide = None;
        self.anchor(target, now);
        target
    }

    fn clamp_seek(&self, ms: i64) -> u32 {
        let max = self
            .track
            .as_ref()
            .map_or(0, |t| t.duration_ms.saturating_sub(500));
        u32::try_from(ms.clamp(0, i64::from(max))).unwrap_or(0)
    }

    /// Move the position, letting the bar glide from where it's shown.
    fn jump(&mut self, ms: u32, now: Instant) {
        let from = self.shown_progress(now);
        self.anchor(ms, now);
        // Too small to see: no glide, and no frames spent on one.
        let visible = (from - self.progress(now)).abs() > 0.002;
        self.glide = visible.then_some((from, now));
    }

    /// Flip play/pause straight away, before the engine confirms.
    pub fn toggle_optimistic(&mut self, now: Instant) {
        let next = match self.status {
            PlayStatus::Playing => PlayStatus::Paused,
            PlayStatus::Paused => PlayStatus::Playing,
            PlayStatus::Idle | PlayStatus::Loading => PlayStatus::Loading,
        };
        self.set_status(next, now);
    }

    pub fn is_playing(&self) -> bool {
        self.status == PlayStatus::Playing
    }

    /// Whether moving visuals (Wave's bars) should move: playing, or a song
    /// is on its way and nobody paused it.
    pub fn is_moving(&self) -> bool {
        self.track.is_some() && matches!(self.status, PlayStatus::Playing | PlayStatus::Loading)
    }

    fn set_status(&mut self, status: PlayStatus, now: Instant) {
        // Freeze or restart the clock at the current position.
        let position = self.position(now);
        self.status = status;
        self.anchor(position, now);
    }

    fn anchor(&mut self, ms: u32, now: Instant) {
        self.position_ms = ms;
        self.position_at = now;
    }
}

/// `m:ss`, or `h:mm:ss` for long episodes.
pub fn format_time(ms: u32) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn track(duration_ms: u32) -> TrackInfo {
        TrackInfo {
            uri: "spotify:track:x".into(),
            title: "Song".into(),
            artists: vec!["A".into()],
            duration_ms,
            ..TrackInfo::default()
        }
    }

    #[test]
    fn position_runs_only_while_playing() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        assert!(p.apply(PlaybackUpdate::Track(track(10_000)), t0));
        p.apply(PlaybackUpdate::Position(1000), t0);
        assert_eq!(p.position(t0 + Duration::from_secs(1)), 1000);
        p.apply(PlaybackUpdate::Playing, t0);
        assert_eq!(p.position(t0 + Duration::from_millis(500)), 1500);
        p.apply(PlaybackUpdate::Paused, t0 + Duration::from_secs(2));
        assert_eq!(p.position(t0 + Duration::from_secs(5)), 3000);
        // Clamped to the track length.
        p.apply(PlaybackUpdate::Playing, t0 + Duration::from_secs(5));
        assert_eq!(p.position(t0 + Duration::from_secs(60)), 10_000);
    }

    #[test]
    fn small_drift_is_smoothed_and_large_jumps_are_followed() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.apply(PlaybackUpdate::Track(track(100_000)), t0);
        p.apply(PlaybackUpdate::Playing, t0);
        let t1 = t0 + Duration::from_secs(2);
        p.apply(PlaybackUpdate::Position(1700), t1);
        assert_eq!(p.position(t1), 2000);
        p.apply(PlaybackUpdate::Position(30_000), t1);
        assert_eq!(p.position(t1), 30_000);
    }

    #[test]
    fn same_track_is_not_a_change() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        assert!(p.apply(PlaybackUpdate::Track(track(1)), t0));
        assert!(!p.apply(PlaybackUpdate::Track(track(1)), t0));
        assert!(p.apply(PlaybackUpdate::Stopped, t0));
        assert!(p.track.is_none());
    }

    #[test]
    fn seek_is_clamped() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.apply(PlaybackUpdate::Track(track(10_000)), t0);
        assert_eq!(p.seek(-5, t0), 0);
        assert_eq!(p.seek(4000, t0), 4000);
        assert_eq!(p.seek(99_000, t0), 9500);
    }

    #[test]
    fn optimistic_toggle() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.toggle_optimistic(t0);
        assert_eq!(p.status, PlayStatus::Loading);
        p.apply(PlaybackUpdate::Playing, t0);
        p.toggle_optimistic(t0);
        assert_eq!(p.status, PlayStatus::Paused);
    }

    #[test]
    fn seeking_glides_the_bar_and_dragging_snaps() {
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.apply(PlaybackUpdate::Track(track(100_000)), t0);
        p.seek(50_000, t0);
        assert!(p.is_gliding(t0));
        assert!(p.shown_progress(t0) < 0.01);
        let mid = p.shown_progress(t0 + SEEK_GLIDE / 2);
        assert!(mid > 0.3 && mid < 0.5, "{mid}");
        assert!((p.shown_progress(t0 + SEEK_GLIDE) - 0.5).abs() < 1e-9);
        assert!(!p.is_gliding(t0 + SEEK_GLIDE));
        p.seek_snap(10_000, t0 + SEEK_GLIDE);
        assert!((p.shown_progress(t0 + SEEK_GLIDE) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn times() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(61_999), "1:01");
        assert_eq!(format_time(3_723_000), "1:02:03");
    }
}
