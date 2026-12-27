//! Spotify Web API response types (only the fields Ember uses).

use serde::Deserialize;

use crate::engine::{CatalogItem, CatalogKind, DeviceInfo, Repeat, TrackInfo};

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

/// The playlist, album or other list the current item plays from.
#[derive(Debug, Clone, Deserialize)]
pub struct PlayContext {
    #[serde(default)]
    pub uri: Option<String>,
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
    /// `None` for a song played on its own.
    #[serde(default)]
    pub context: Option<PlayContext>,
    #[serde(default)]
    pub shuffle_state: bool,
    #[serde(default)]
    pub repeat_state: Option<String>,
}

impl PlayerState {
    pub fn repeat(&self) -> Repeat {
        Repeat::parse(self.repeat_state.as_deref().unwrap_or("off"))
    }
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
    #[serde(default)]
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Image {
    pub url: String,
    #[serde(default)]
    pub width: Option<u32>,
}

/// The image that looks sharp in a terminal without being needlessly large:
/// the biggest one up to 640 px, else the smallest.
pub fn best_image(images: &[Image]) -> Option<String> {
    let width = |i: &Image| i.width.unwrap_or(300);
    images
        .iter()
        .filter(|i| width(i) <= 640)
        .max_by_key(|i| width(i))
        .or_else(|| images.iter().min_by_key(|i| width(i)))
        .map(|i| i.url.clone())
}

/// An album, or a podcast show.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Album {
    #[serde(default)]
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub images: Vec<Image>,
    #[serde(default)]
    pub artists: Vec<Named>,
    #[serde(default)]
    pub release_date: Option<String>,
    /// The songs, when the album was asked for by itself.
    #[serde(default)]
    pub tracks: Page<Item>,
}

impl Album {
    /// "Artist · 2024".
    pub fn detail(&self) -> String {
        let artists: Vec<&str> = self.artists.iter().map(|a| a.name.as_str()).collect();
        let artists = artists.join(", ");
        match self.release_date.as_deref().and_then(|d| d.get(..4)) {
            Some(year) if artists.is_empty() => year.to_owned(),
            Some(year) => format!("{artists} · {year}"),
            None => artists,
        }
    }

    pub fn catalog_item(&self) -> CatalogItem {
        CatalogItem {
            kind: CatalogKind::Album,
            uri: self.uri.clone(),
            name: self.name.clone(),
            detail: self.detail(),
            art_url: best_image(&self.images),
            ..CatalogItem::default()
        }
    }
}

/// A track or a podcast episode.
#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub artists: Vec<Named>,
    #[serde(default)]
    pub album: Option<Album>,
    #[serde(default)]
    pub show: Option<Album>,
    /// Episode artwork.
    #[serde(default)]
    pub images: Vec<Image>,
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
        let art = self
            .album
            .as_ref()
            .and_then(|a| best_image(&a.images))
            .or_else(|| best_image(&self.images))
            .or_else(|| self.show.as_ref().and_then(|s| best_image(&s.images)));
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
            art_url: art,
            album_uri: self
                .album
                .as_ref()
                .map(|a| a.uri.clone())
                .filter(|uri| uri.starts_with("spotify:album:")),
            artist_uri: self.artists.first().and_then(|a| a.uri.clone()),
        }
    }

    pub fn catalog_item(&self) -> CatalogItem {
        let track = self.track_info();
        CatalogItem {
            kind: CatalogKind::Track,
            uri: track.uri.clone(),
            detail: track.artist_line(),
            name: track.title,
            duration_ms: Some(track.duration_ms),
            art_url: track.art_url,
            album: track.album,
            version: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Artist {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub images: Vec<Image>,
}

impl Artist {
    pub fn catalog_item(&self) -> CatalogItem {
        CatalogItem {
            kind: CatalogKind::Artist,
            uri: self.uri.clone(),
            name: self.name.clone(),
            detail: self
                .genres
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            art_url: best_image(&self.images),
            ..CatalogItem::default()
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Playlist {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub owner: Option<Owner>,
    #[serde(default)]
    pub tracks: Option<Total>,
    /// Newer responses name the track count `items`.
    #[serde(default)]
    pub items: Option<Total>,
    /// `null` for a playlist without a cover.
    #[serde(default)]
    pub images: Option<Vec<Image>>,
    /// Changes whenever the playlist does.
    #[serde(default)]
    pub snapshot_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Owner {
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Total {
    #[serde(default)]
    pub total: u32,
}

impl Playlist {
    pub fn catalog_item(&self) -> CatalogItem {
        let owner = self
            .owner
            .as_ref()
            .and_then(|o| o.display_name.clone())
            .filter(|n| !n.is_empty());
        let total = self
            .tracks
            .as_ref()
            .or(self.items.as_ref())
            .map(|t| t.total);
        let detail = match (owner, total) {
            (Some(owner), Some(n)) => format!("{owner} · {n} songs"),
            (Some(owner), None) => owner,
            (None, Some(n)) => format!("{n} songs"),
            (None, None) => String::new(),
        };
        CatalogItem {
            kind: CatalogKind::Playlist,
            uri: self.uri.clone(),
            name: self.name.clone(),
            detail,
            art_url: self.images.as_deref().and_then(best_image),
            version: self.snapshot_id.clone(),
            ..CatalogItem::default()
        }
    }
}

/// One page of results. Spotify sometimes returns `null` entries.
#[derive(Debug, Clone, Deserialize)]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub items: Vec<Option<T>>,
    /// How many there are over all pages.
    #[serde(default)]
    pub total: Option<u32>,
    /// The next page's address, when there is one.
    #[serde(default)]
    pub next: Option<String>,
}

/// A song in a playlist or in Liked Songs.
#[derive(Debug, Clone, Deserialize)]
pub struct Saved {
    /// `null` for songs that are gone. Older responses call it `track`.
    #[serde(default, alias = "track")]
    pub item: Option<Item>,
}

/// A song the account played, and when.
#[derive(Debug, Clone, Deserialize)]
pub struct Played {
    pub track: Item,
    /// Like `2026-12-27T18:09:40.123Z`.
    pub played_at: String,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            total: None,
            next: None,
        }
    }
}

impl<T> Page<T> {
    pub fn into_items(self) -> impl Iterator<Item = T> {
        self.items.into_iter().flatten()
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchResponse {
    #[serde(default)]
    pub tracks: Page<Item>,
    #[serde(default)]
    pub albums: Page<Album>,
    #[serde(default)]
    pub artists: Page<Artist>,
    #[serde(default)]
    pub playlists: Page<Playlist>,
}

impl SearchResponse {
    /// Results in the order people usually want them: songs, then the rest.
    pub fn catalog_items(self) -> Vec<CatalogItem> {
        let tracks = self.tracks.into_items().map(|t| t.catalog_item());
        let artists = self.artists.into_items().map(|a| a.catalog_item());
        let albums = self.albums.into_items().map(|a| a.catalog_item());
        let playlists = self.playlists.into_items().map(|p| p.catalog_item());
        tracks
            .chain(artists)
            .chain(albums)
            .chain(playlists)
            .collect()
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct QueueResponse {
    #[serde(default)]
    pub queue: Vec<Option<Item>>,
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
