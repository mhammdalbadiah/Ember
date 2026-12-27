//! The optional config file, `config.toml`.
//!
//! Ember works without one. The file sets the theme Ember starts with, the
//! player's keys, the system media controls and Last.fm scrobbling. A
//! mistake in it never stops Ember: the bad line is left out, the rest is
//! used, and the player and `ember doctor` say what was wrong.
//!
//! Where it lives:
//! - Linux and macOS: `~/.config/ember/config.toml` (or `$XDG_CONFIG_HOME`)
//! - Windows: `%APPDATA%\Ember\config.toml`
//! - anywhere, with `EMBER_CONFIG=/path/to/config.toml`

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;

/// Environment variable that points at a different config file.
pub const CONFIG_ENV: &str = "EMBER_CONFIG";

/// Everything the file can say. Missing entries keep Ember's defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The theme Ember starts with. Without it, Ember starts with the theme
    /// last picked with `t`.
    pub theme: Option<String>,
    /// Show the song in the system's media controls (MPRIS on Linux, Now
    /// Playing on macOS) and follow the media keys. On unless `false`.
    pub media_controls: Option<bool>,
    /// Keep what was listened to, on this computer, for the "Your listening"
    /// page. On unless `false`.
    pub history: Option<bool>,
    /// Player keys: an action's name and the key (or keys) that do it.
    pub keys: BTreeMap<String, Keys>,
    pub lastfm: LastfmSettings,
}

/// One key (`"j"`) or several (`["j", "down"]`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Keys {
    One(String),
    Many(Vec<String>),
}

impl Keys {
    pub fn list(&self) -> Vec<&str> {
        match self {
            Keys::One(key) => vec![key.as_str()],
            Keys::Many(keys) => keys.iter().map(String::as_str).collect(),
        }
    }
}

/// `[lastfm]`: scrobbling with the user's own Last.fm API account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LastfmSettings {
    /// `false` pauses scrobbling without signing out.
    pub enabled: Option<bool>,
    pub api_key: Option<String>,
    pub api_secret: Option<String>,
}

impl LastfmSettings {
    /// The API key and secret, when both are filled in.
    pub fn credentials(&self) -> Option<(String, String)> {
        let clean = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        Some((clean(&self.api_key)?, clean(&self.api_secret)?))
    }

    pub fn paused(&self) -> bool {
        self.enabled == Some(false)
    }
}

impl Settings {
    pub fn media_controls(&self) -> bool {
        self.media_controls != Some(false)
    }

    pub fn history(&self) -> bool {
        self.history != Some(false)
    }

    /// Read the file at `path`. A missing file is fine (all defaults). A
    /// file that can't be read as a whole gives the defaults and the
    /// reason, which names the line.
    pub fn load(path: &Path) -> (Settings, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Settings::parse(&text) {
                Ok(settings) => (settings, None),
                Err(problem) => (Settings::default(), Some(problem)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), None),
            Err(e) => (Settings::default(), Some(format!("can't read it: {e}"))),
        }
    }

    pub fn parse(text: &str) -> Result<Settings, String> {
        toml::from_str(text).map_err(|e| {
            let what = e.message().trim_end_matches('\n').to_owned();
            match e.span() {
                Some(span) => {
                    let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
                    format!("line {line}: {what}")
                }
                None => what,
            }
        })
    }
}

/// Where the config file is, from `EMBER_CONFIG` or the platform's place.
pub fn config_file(env: Option<String>) -> PathBuf {
    if let Some(path) = env.filter(|p| !p.trim().is_empty()) {
        return PathBuf::from(path);
    }
    config_dir().join("config.toml")
}

fn config_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(dirs) = directories::BaseDirs::new() {
            return dirs.config_dir().join("Ember");
        }
    } else {
        // macOS too: terminal people look in ~/.config, not ~/Library.
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("ember");
        }
        if let Some(dirs) = directories::BaseDirs::new() {
            return dirs.home_dir().join(".config").join("ember");
        }
    }
    std::env::temp_dir().join("ember")
}

/// The file `ember config` writes when there's none: every setting,
/// explained and commented out, so it changes nothing until edited.
pub const TEMPLATE: &str = r##"# Ember's settings. Every line starting with # is off; remove the # to use it.
# Check this file with `ember doctor`. Changes apply the next time Ember opens.

# The theme Ember starts with: valley, flow, vinyl, wave, glass, cassette,
# aurora, focus or horizon. Without it, Ember opens with the theme you last picked (t).
# theme = "vinyl"

# Show the song in your system's media controls and follow the media keys
# (MPRIS on Linux, Now Playing on macOS).
# media_controls = true

# Keep what you listen to for the "Your listening" page (h). It never leaves
# this computer. false stops counting.
# history = true

# Player keys. Give an action one key or a list. A key moved here stops
# doing its old job, unless another action takes it.
# Keys: a letter ("j", "J"), space, tab, enter, esc, backspace, left, right,
# up, down, home, end, pageup, pagedown, f1 to f12, and ctrl+, alt+ or
# shift+ in front ("ctrl+n", "shift+right").
[keys]
# play_pause   = "space"
# next         = "n"
# previous     = "p"
# first_song   = "g"
# seek_forward = "right"
# seek_back    = "left"
# volume_up    = "+"
# volume_down  = "-"
# mute         = "m"
# shuffle      = "s"
# repeat       = "r"
# sleep_timer  = "z"
# search       = "/"
# library      = "l"
# liked_songs  = "L"
# like         = "f"
# open_link    = "o"
# lyrics_queue = "tab"
# devices      = "d"
# themes       = "t"
# listening    = "h"
# album        = "a"
# artist       = "A"
# next_line    = "]"
# previous_line = "["
# videos       = "v"
# palette      = ":"
# help         = "?"
# speaker      = "E"
# sign_out     = "X"
# quit         = "q"

# Scrobble what you play to Last.fm. Off until you add your own API account
# (https://www.last.fm/api/account/create) and run `ember lastfm login`.
[lastfm]
# api_key    = ""
# api_secret = ""
# enabled    = true
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_to_defaults() {
        assert_eq!(Settings::parse(TEMPLATE), Ok(Settings::default()));
    }

    #[test]
    fn reads_every_setting() {
        let settings = Settings::parse(
            r#"
            theme = "vinyl"
            media_controls = false
            [keys]
            next = "j"
            previous = ["k", "shift+left"]
            [lastfm]
            api_key = " abc "
            api_secret = "def"
            "#,
        )
        .unwrap();
        assert_eq!(settings.theme.as_deref(), Some("vinyl"));
        assert!(!settings.media_controls());
        assert_eq!(settings.keys["next"].list(), ["j"]);
        assert_eq!(settings.keys["previous"].list(), ["k", "shift+left"]);
        assert_eq!(
            settings.lastfm.credentials(),
            Some(("abc".into(), "def".into()))
        );
        assert!(!settings.lastfm.paused());
    }

    #[test]
    fn mistakes_name_the_line() {
        let err = Settings::parse("theme = \"flow\"\nvolume = 3\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
        assert!(err.contains("volume"), "{err}");
        let err = Settings::parse("[lastfm]\napi_key = 5\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
    }

    #[test]
    fn missing_file_is_fine() {
        let (settings, problem) = Settings::load(Path::new("/nonexistent/ember/config.toml"));
        assert_eq!(settings, Settings::default());
        assert_eq!(problem, None);
    }

    #[test]
    fn half_filled_lastfm_is_off() {
        let lastfm = LastfmSettings {
            api_key: Some("abc".into()),
            api_secret: Some("  ".into()),
            enabled: None,
        };
        assert_eq!(lastfm.credentials(), None);
    }

    #[test]
    fn env_overrides_path() {
        assert_eq!(
            config_file(Some("/tmp/x.toml".into())),
            PathBuf::from("/tmp/x.toml")
        );
        assert!(config_file(None).ends_with("config.toml"));
    }
}
