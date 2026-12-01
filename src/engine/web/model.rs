//! Spotify Web API response types (only the fields Ember uses).

use serde::Deserialize;

use crate::engine::{DeviceInfo, TrackInfo};

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    /// "premium", "free", ... Missing when the token lacks `user-read-private`.
    #[serde(default)]
    pub product: Option<String>,
}

impl User {
    pub fn label(&self) -> String {
        self.display_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.id.clone())
    }

    /// `None` when Spotify didn't say.
    pub fn is_premium(&self) -> Option<bool> {
        self.product.as_deref().map(|p| p == "premium")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerState {
    #[serde(default)]
    pub device: Option<Device>,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub progress_ms: Option<u64>,
    /// `None` during ads, or for content Ember can't describe.
    #[serde(default)]
    pub item: Option<Item>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Device {
    /// `None` for restricted devices that can't be controlled.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_restricted: bool,
    #[serde(default)]
    pub volume_percent: Option<u8>,
}

impl Device {
    pub fn info(&self) -> Option<DeviceInfo> {
        Some(DeviceInfo {
            id: self.id.clone()?,
            name: self.name.clone(),
            kind: self.kind.clone(),
            is_active: self.is_active,
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct DevicesResponse {
    #[serde(default)]
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    pub name: String,
}

/// A track or a podcast episode.
#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub artists: Vec<Named>,
    #[serde(default)]
    pub album: Option<Named>,
    #[serde(default)]
    pub show: Option<Named>,
    #[serde(default)]
    pub duration_ms: u32,
}

impl Item {
    pub fn track_info(&self) -> TrackInfo {
        let artists = if self.artists.is_empty() {
            self.show.iter().map(|s| s.name.clone()).collect()
        } else {
            self.artists.iter().map(|a| a.name.clone()).collect()
        };
        TrackInfo {
            uri: self.uri.clone(),
            title: self.name.clone(),
            artists,
            album: self
                .album
                .as_ref()
                .map(|a| a.name.clone())
                .filter(|a| !a.is_empty()),
            duration_ms: self.duration_ms,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ErrorResponse {
    pub error: ErrorDetail,
}

#[derive(Debug, Deserialize)]
pub struct ErrorDetail {
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Choose where to play when nothing is active: the active device, then a
/// computer (most likely this one), then anything controllable.
pub fn pick_device(devices: &[Device]) -> Option<&Device> {
    let usable = || {
        devices
            .iter()
            .filter(|d| d.id.is_some() && !d.is_restricted)
    };
    usable()
        .find(|d| d.is_active)
        .or_else(|| usable().find(|d| d.kind.eq_ignore_ascii_case("computer")))
        .or_else(|| usable().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: &str = r#"{
        "device": {"id": "dev1", "is_active": true, "is_private_session": false,
                   "is_restricted": false, "name": "Laptop", "type": "Computer",
                   "volume_percent": 64, "supports_volume": true},
        "shuffle_state": false, "repeat_state": "off", "timestamp": 1,
        "progress_ms": 1234, "is_playing": true,
        "item": {"uri": "spotify:track:abc", "name": "Song",
                 "artists": [{"name": "One", "uri": "x"}, {"name": "Two", "uri": "y"}],
                 "album": {"name": "Record", "images": []},
                 "duration_ms": 200000, "type": "track"},
        "currently_playing_type": "track"
    }"#;

    #[test]
    fn parses_player_state() {
        let state: PlayerState = serde_json::from_str(PLAYER).unwrap();
        assert!(state.is_playing);
        let device = state.device.unwrap();
        assert_eq!(device.volume_percent, Some(64));
        assert_eq!(device.info().unwrap().name, "Laptop");
        let track = state.item.unwrap().track_info();
        assert_eq!(track.title, "Song");
        assert_eq!(track.artist_line(), "One, Two");
        assert_eq!(track.album.as_deref(), Some("Record"));
        assert_eq!(track.duration_ms, 200000);
    }

    #[test]
    fn parses_episode_and_ad_states() {
        let episode: PlayerState = serde_json::from_str(
            r#"{"is_playing": false, "item": {"uri": "spotify:episode:e", "name": "Ep",
                "show": {"name": "Podcast"}, "duration_ms": 5}}"#,
        )
        .unwrap();
        assert_eq!(episode.item.unwrap().track_info().artists, vec!["Podcast"]);

        let ad: PlayerState =
            serde_json::from_str(r#"{"is_playing": true, "item": null, "device": null}"#).unwrap();
        assert!(ad.item.is_none());
    }

    #[test]
    fn user_label_and_premium() {
        let user: User =
            serde_json::from_str(r#"{"id": "u1", "display_name": "", "product": "free"}"#).unwrap();
        assert_eq!(user.label(), "u1");
        assert_eq!(user.is_premium(), Some(false));
        let user: User = serde_json::from_str(r#"{"id": "u1"}"#).unwrap();
        assert_eq!(user.is_premium(), None);
    }

    fn device(id: Option<&str>, kind: &str, active: bool, restricted: bool) -> Device {
        Device {
            id: id.map(str::to_owned),
            name: format!("{kind}-{}", id.unwrap_or("none")),
            kind: kind.into(),
            is_active: active,
            is_restricted: restricted,
            volume_percent: None,
        }
    }

    #[test]
    fn device_choice() {
        let phone = device(Some("p"), "Smartphone", false, false);
        let laptop = device(Some("l"), "Computer", false, false);
        let speaker = device(Some("s"), "Speaker", true, false);
        let locked = device(None, "Computer", true, true);

        assert_eq!(
            pick_device(&[phone.clone(), laptop.clone(), speaker.clone()]),
            Some(&speaker)
        );
        assert_eq!(pick_device(&[phone.clone(), laptop.clone()]), Some(&laptop));
        assert_eq!(pick_device(&[locked.clone(), phone.clone()]), Some(&phone));
        assert_eq!(pick_device(&[locked]), None);
        assert_eq!(pick_device(&[]), None);
    }
}
