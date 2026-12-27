//! Opening lists: the songs of a playlist, an album, an artist or Liked
//! Songs, a page at a time.
//!
//! What has been loaded is kept on disk. Albums don't change, and Spotify
//! marks every version of a playlist, so opening either again needs no
//! request at all. That keeps Ember quick and spares the client ID's quota.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    api::{Api, ApiError, LIST_PAGE},
    model::{self, Page, Played},
};
use crate::{
    engine::{CatalogItem, CatalogKind, Listing},
    history::Listen,
};

/// Load `item`'s songs from `offset` on.
pub async fn load(
    api: &Api,
    item: &CatalogItem,
    offset: u32,
    saved: &Saved,
) -> Result<Listing, ApiError> {
    if offset == 0
        && let Some(listing) = saved.listing(item).await
    {
        log::debug!("{} opened from disk", item.uri);
        return Ok(listing);
    }
    let id = item.uri.rsplit(':').next().unwrap_or_default();
    let page = match item.kind {
        CatalogKind::Playlist => songs(item, offset, api.playlist_items(id, offset).await?),
        CatalogKind::Collection => songs(item, offset, api.liked_songs(offset).await?),
        CatalogKind::Album if offset == 0 => {
            let mut album = api.album(id).await?;
            let tracks = std::mem::take(&mut album.tracks);
            let about = album.catalog_item();
            Listing {
                name: Some(about.name.clone()).filter(|n| !n.is_empty()),
                detail: Some(about.detail.clone()).filter(|d| !d.is_empty()),
                art_url: about.art_url.clone(),
                ..album_songs(item, offset, tracks)
            }
        }
        CatalogKind::Album => album_songs(item, offset, api.album_tracks(id, offset).await?),
        CatalogKind::Artist => artist(api, item, id, offset).await?,
        CatalogKind::Track => Listing {
            uri: item.uri.clone(),
            items: vec![item.clone()],
            ..Listing::default()
        },
    };
    saved.keep(item, offset, &page).await;
    Ok(page)
}

/// Why a list didn't open, for the user.
pub fn problem(error: &ApiError) -> String {
    match error {
        ApiError::Restricted(_)
        | ApiError::Http {
            status: 403 | 404, ..
        } => "Spotify doesn't show this list to apps. You can still play it.".into(),
        other => other.user_message(),
    }
}

/// Where the page after this one starts. `got` counts every entry, also the
/// ones Ember leaves out.
fn next<T>(page: &Page<T>, offset: u32) -> Option<u32> {
    let end = offset + page.items.len() as u32;
    let more = page.next.is_some() || page.total.is_some_and(|total| end < total);
    (more && !page.items.is_empty()).then_some(end)
}

fn songs(item: &CatalogItem, offset: u32, page: Page<model::Saved>) -> Listing {
    Listing {
        uri: item.uri.clone(),
        total: page.total,
        next: next(&page, offset),
        items: page
            .into_items()
            .filter_map(|s| s.item)
            .map(|t| t.catalog_item())
            .collect(),
        ..Listing::default()
    }
}

fn album_songs(item: &CatalogItem, offset: u32, page: Page<model::Item>) -> Listing {
    Listing {
        uri: item.uri.clone(),
        total: page.total,
        next: next(&page, offset),
        items: page.into_items().map(|t| t.catalog_item()).collect(),
        ..Listing::default()
    }
}

/// An artist's best known songs, then their albums.
async fn artist(api: &Api, item: &CatalogItem, id: &str, offset: u32) -> Result<Listing, ApiError> {
    if offset > 0 {
        let albums = api.artist_albums(id, offset).await?;
        return Ok(Listing {
            uri: item.uri.clone(),
            next: next(&albums, offset),
            items: albums.into_items().map(|a| a.catalog_item()).collect(),
            ..Listing::default()
        });
    }
    // Opened from a song there's no picture yet: that takes one request more.
    let about = async {
        match item.art_url {
            Some(_) => Ok(None),
            None => api.artist(id).await,
        }
    };
    let (songs, albums, about) = tokio::join!(
        api.artist_songs(&item.name),
        api.artist_albums(id, 0),
        about
    );
    let (songs, albums) = (songs?, albums?);
    // A missing picture is no reason to show nothing.
    let about = about.ok().flatten().map(|a| a.catalog_item());
    let by_them = |song: &model::Item| {
        song.artists
            .iter()
            .any(|a| a.uri.as_deref().is_none_or(|uri| uri == item.uri))
    };
    Ok(Listing {
        uri: item.uri.clone(),
        total: None,
        next: next(&albums, 0),
        items: songs
            .iter()
            .filter(|s| by_them(s))
            .map(model::Item::catalog_item)
            .chain(albums.into_items().map(|a| a.catalog_item()))
            .collect(),
        name: None,
        art_url: about.as_ref().and_then(|a| a.art_url.clone()),
        detail: about.map(|a| a.detail).filter(|d| !d.is_empty()),
    })
}

/// A song from the account's own history. Spotify doesn't say how much of
/// it was heard, so it counts whole.
pub fn listen(played: &Played) -> Option<Listen> {
    let at = chrono::DateTime::parse_from_rfc3339(&played.played_at).ok()?;
    let track = played.track.track_info();
    Some(Listen::new(
        &track,
        at.timestamp(),
        track.duration_ms.into(),
    ))
}

/// Lists kept on disk.
#[derive(Debug, Clone)]
pub struct Saved {
    dir: PathBuf,
}

/// A list on disk, with the version it was loaded at.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    version: Option<String>,
    listing: Listing,
}

/// Lists kept before the oldest go.
const KEEP: usize = 300;

impl Saved {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self, uri: &str) -> PathBuf {
        let name: String = uri
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.dir.join(format!("{name}.json"))
    }

    /// Whether a saved copy can be trusted later: albums stay as they are
    /// and playlists carry a version. Liked Songs and artists change unseen.
    fn lasts(item: &CatalogItem) -> bool {
        match item.kind {
            CatalogKind::Album => true,
            CatalogKind::Playlist => item.version.is_some(),
            _ => false,
        }
    }

    async fn read<T: serde::de::DeserializeOwned>(&self, path: PathBuf) -> Option<T> {
        let bytes = tokio::fs::read(path).await.ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    async fn write<T: Serialize>(&self, path: PathBuf, value: &T) {
        let Ok(bytes) = serde_json::to_vec(value) else {
            return;
        };
        // Written beside and moved into place, so a crash never leaves half
        // a file.
        let part = path.with_extension("part");
        let result = async {
            tokio::fs::create_dir_all(&self.dir).await?;
            tokio::fs::write(&part, bytes).await?;
            tokio::fs::rename(&part, &path).await
        };
        if let Err(e) = result.await {
            log::debug!("could not keep {}: {e}", path.display());
        }
    }

    /// The saved copy of `item`, as far as it was loaded, if it's current.
    async fn listing(&self, item: &CatalogItem) -> Option<Listing> {
        if !Self::lasts(item) {
            return None;
        }
        let kept: Kept = self.read(self.file(&item.uri)).await?;
        (kept.version == item.version && kept.listing.uri == item.uri).then_some(kept.listing)
    }

    /// Keep a page that was just loaded, adding it to the ones before.
    async fn keep(&self, item: &CatalogItem, offset: u32, page: &Listing) {
        if !Self::lasts(item) {
            return;
        }
        let listing = if offset == 0 {
            self.make_room().await;
            page.clone()
        } else {
            let Some(mut before) = self.listing(item).await else {
                return;
            };
            if !before.extend(offset, page.clone()) {
                return;
            }
            before
        };
        let kept = Kept {
            version: item.version.clone(),
            listing,
        };
        self.write(self.file(&item.uri), &kept).await;
    }

    /// Start over once there are a lot of lists: they load again when opened.
    async fn make_room(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(&self.dir).await else {
            return;
        };
        let mut count = 0;
        while let Ok(Some(_)) = dir.next_entry().await {
            count += 1;
        }
        if count > KEEP {
            self.clear().await;
        }
    }

    pub async fn playlists(&self) -> Option<Vec<CatalogItem>> {
        self.read(self.dir.join("playlists.json")).await
    }

    pub async fn keep_playlists(&self, items: &Vec<CatalogItem>) {
        self.write(self.dir.join("playlists.json"), items).await;
    }

    /// Forget everything, for signing out.
    pub async fn clear(&self) {
        let _ = tokio::fs::remove_dir_all(&self.dir).await;
    }
}

const _: () = assert!(LIST_PAGE <= 50, "Spotify's limit");

#[cfg(test)]
mod tests {
    use super::*;

    fn page(json: &str) -> Page<model::Saved> {
        serde_json::from_str(json).unwrap()
    }

    fn playlist(version: Option<&str>) -> CatalogItem {
        CatalogItem {
            kind: CatalogKind::Playlist,
            uri: "spotify:playlist:p".into(),
            version: version.map(str::to_owned),
            ..CatalogItem::default()
        }
    }

    #[test]
    fn reads_both_names_for_a_playlists_songs_and_skips_gone_ones() {
        let page = page(
            r#"{"total": 90, "next": "https://more", "items": [
                {"item": {"uri": "spotify:track:a", "name": "A"}},
                {"track": {"uri": "spotify:track:b", "name": "B"}},
                {"item": null}, null]}"#,
        );
        let listing = songs(&playlist(None), 50, page);
        let names: Vec<&str> = listing.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["A", "B"]);
        assert_eq!((listing.total, listing.next), (Some(90), Some(54)));
    }

    #[test]
    fn the_last_page_has_no_next() {
        let last = page(r#"{"total": 1, "items": [{"item": {"uri": "u", "name": "A"}}]}"#);
        assert_eq!(songs(&playlist(None), 0, last).next, None);
        let empty = page(r#"{"total": 10, "items": []}"#);
        assert_eq!(
            songs(&playlist(None), 0, empty).next,
            None,
            "no endless loop"
        );
    }

    #[tokio::test]
    async fn a_saved_playlist_is_used_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("ember-lists-{}", std::process::id()));
        let saved = Saved::new(dir.clone());
        let first = Listing {
            uri: "spotify:playlist:p".into(),
            items: vec![CatalogItem::default(); 50],
            next: Some(50),
            ..Listing::default()
        };
        let second = Listing {
            uri: first.uri.clone(),
            items: vec![CatalogItem::default(); 3],
            ..Listing::default()
        };
        let one = playlist(Some("1"));
        saved.keep(&one, 0, &first).await;
        saved.keep(&one, 50, &second).await;
        let back = saved.listing(&one).await.unwrap();
        assert_eq!((back.items.len(), back.next), (53, None));
        assert_eq!(saved.listing(&playlist(Some("2"))).await, None);
        assert_eq!(saved.listing(&playlist(None)).await, None);
        saved.clear().await;
        assert_eq!(saved.listing(&one).await, None);
    }
}
