//! Parse Spotify links (`https://open.spotify.com/...`) and URIs (`spotify:...`).

use thiserror::Error;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Track,
    Album,
    Playlist,
    Artist,
}

impl LinkKind {
    fn from_segment(s: &str) -> Option<Self> {
        match s {
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            "playlist" => Some(Self::Playlist),
            "artist" => Some(Self::Artist),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Playlist => "playlist",
            Self::Artist => "artist",
        }
    }
}

/// Something playable that the user pasted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyLink {
    pub kind: LinkKind,
    pub id: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LinkError {
    #[error("Paste a Spotify link to a song, album, playlist or artist.")]
    Unrecognised,
    #[error("That Spotify link type isn't supported yet.")]
    UnsupportedKind,
    #[error("That Spotify link looks incomplete.")]
    InvalidId,
}

impl SpotifyLink {
    pub fn parse(input: &str) -> Result<Self, LinkError> {
        let input = input.trim();
        let (kind, id): (Option<String>, Option<String>) =
            if let Some(rest) = input.strip_prefix("spotify:") {
                let mut parts = rest.split(':').map(str::to_owned);
                (parts.next(), parts.next())
            } else {
                let url = Url::parse(input).map_err(|_| LinkError::Unrecognised)?;
                if url.host_str() != Some("open.spotify.com") {
                    return Err(LinkError::Unrecognised);
                }
                let mut segments = url
                    .path_segments()
                    .ok_or(LinkError::Unrecognised)?
                    .filter(|s| !s.is_empty())
                    // Localised links look like /intl-de/track/<id>.
                    .skip_while(|s| s.starts_with("intl-"))
                    .map(str::to_owned);
                (segments.next(), segments.next())
            };

        let kind = kind.ok_or(LinkError::Unrecognised)?;
        let kind = LinkKind::from_segment(&kind).ok_or(LinkError::UnsupportedKind)?;
        let id = id.ok_or(LinkError::InvalidId)?;
        if !is_base62_id(&id) {
            return Err(LinkError::InvalidId);
        }
        Ok(Self { kind, id })
    }

    pub fn uri(&self) -> String {
        format!("spotify:{}:{}", self.kind.as_str(), self.id)
    }

    pub fn is_track(&self) -> bool {
        self.kind == LinkKind::Track
    }
}

/// Spotify IDs are 22 base62 characters.
fn is_base62_id(id: &str) -> bool {
    id.len() == 22 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";

    #[test]
    fn parses_uris() {
        let link = SpotifyLink::parse(&format!("spotify:track:{ID}")).unwrap();
        assert_eq!(link.kind, LinkKind::Track);
        assert_eq!(link.uri(), format!("spotify:track:{ID}"));
        assert!(link.is_track());
    }

    #[test]
    fn parses_web_links_with_tracking_and_locale() {
        for (input, kind) in [
            (
                format!("https://open.spotify.com/album/{ID}?si=abc123"),
                LinkKind::Album,
            ),
            (
                format!("https://open.spotify.com/intl-de/playlist/{ID}"),
                LinkKind::Playlist,
            ),
            (
                format!("  https://open.spotify.com/artist/{ID}/  "),
                LinkKind::Artist,
            ),
        ] {
            let link = SpotifyLink::parse(&input).unwrap();
            assert_eq!(link.kind, kind, "{input}");
            assert_eq!(link.id, ID);
        }
    }

    #[test]
    fn rejects_other_hosts_and_garbage() {
        assert_eq!(
            SpotifyLink::parse(&format!("https://example.com/track/{ID}")),
            Err(LinkError::Unrecognised)
        );
        assert_eq!(SpotifyLink::parse("hello"), Err(LinkError::Unrecognised));
        assert_eq!(SpotifyLink::parse(""), Err(LinkError::Unrecognised));
    }

    #[test]
    fn rejects_unsupported_kinds_and_bad_ids() {
        assert_eq!(
            SpotifyLink::parse(&format!("spotify:episode:{ID}")),
            Err(LinkError::UnsupportedKind)
        );
        assert_eq!(
            SpotifyLink::parse("spotify:track:short"),
            Err(LinkError::InvalidId)
        );
        assert_eq!(
            SpotifyLink::parse("spotify:track"),
            Err(LinkError::InvalidId)
        );
    }
}
