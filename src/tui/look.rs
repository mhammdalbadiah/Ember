//! Player themes: how the now-playing screen looks. The colours always
//! follow the album art; a theme decides the layout and what's drawn.

use std::path::Path;

use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Look {
    /// The cover between the last song's and the next one's.
    Flow,
    /// The cover on a record that turns slowly while the song plays.
    Vinyl,
    /// A glow from the bottom and bars that move with the music.
    Wave,
    /// Frosted panels over a blur of the album art.
    Glass,
    /// A cassette whose reels wind the tape from one side to the other.
    Cassette,
    /// Northern lights in the album's colours, drifting while it plays.
    Aurora,
    /// Just the words: big, calm lyrics and the song along the bottom.
    Focus,
    /// A striped sun in the album's colours setting over a neon grid that
    /// rolls towards you while the song plays.
    Horizon,
    /// A valley of cliffs under the moon, drawn in characters, that you fly
    /// through while the song plays.
    #[default]
    Valley,
}

impl Look {
    pub const ALL: [Look; 9] = [
        Look::Flow,
        Look::Vinyl,
        Look::Wave,
        Look::Glass,
        Look::Cassette,
        Look::Aurora,
        Look::Focus,
        Look::Horizon,
        Look::Valley,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Look::Flow => "Flow",
            Look::Vinyl => "Vinyl",
            Look::Wave => "Wave",
            Look::Glass => "Glass",
            Look::Cassette => "Cassette",
            Look::Aurora => "Aurora",
            Look::Focus => "Focus",
            Look::Horizon => "Horizon",
            Look::Valley => "Valley",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Look::Flow => "The cover between the songs before and after",
            Look::Vinyl => "Your album on a record turning slowly",
            Look::Wave => "A warm glow and bars that move to the beat",
            Look::Glass => "Frosted panels on a blur of the album art",
            Look::Cassette => "A tape winding from reel to reel as it plays",
            Look::Aurora => "Northern lights in the colours of the album",
            Look::Focus => "Big, calm lyrics and nothing else",
            Look::Horizon => "A sunset over a neon grid that rolls along",
            Look::Valley => "Fly through moonlit cliffs drawn in characters",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Look::Flow => "flow",
            Look::Vinyl => "vinyl",
            Look::Wave => "wave",
            Look::Glass => "glass",
            Look::Cassette => "cassette",
            Look::Aurora => "aurora",
            Look::Focus => "focus",
            Look::Horizon => "horizon",
            Look::Valley => "valley",
        }
    }

    pub fn parse(text: &str) -> Option<Look> {
        let text = text.trim();
        Look::ALL
            .into_iter()
            .find(|l| l.key().eq_ignore_ascii_case(text))
    }

    /// The saved theme, or the default when there's none (or it's unreadable).
    pub fn load(path: &Path) -> Look {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| Look::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(self, path: &Path) {
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, format!("{}\n", self.key())));
        if let Err(e) = result {
            log::warn!("could not save the theme: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_theme_round_trips() {
        let dir = std::env::temp_dir().join(format!("ember-look-{}", std::process::id()));
        let path = dir.join("theme");
        assert_eq!(Look::load(&path), Look::Valley);
        Look::Vinyl.save(&path);
        assert_eq!(Look::load(&path), Look::Vinyl);
        std::fs::write(&path, "nonsense").unwrap();
        assert_eq!(Look::load(&path), Look::Valley);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_parse_back() {
        for look in Look::ALL {
            assert_eq!(Look::parse(look.key()), Some(look));
            assert_eq!(Look::parse(&look.name().to_uppercase()), Some(look));
        }
    }
}
