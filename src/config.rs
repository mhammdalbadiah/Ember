//! Application configuration.
//!
//! Ember needs no config file: everything has a sensible default. A custom
//! Spotify client ID can be entered on the sign-in screen (saved to
//! `client_id` in the data folder) or set with the `EMBER_SPOTIFY_CLIENT_ID`
//! environment variable, which wins. The optional `config.toml` (theme,
//! keys, media controls, Last.fm) is read by [`crate::settings`].

use std::path::PathBuf;

use directories::ProjectDirs;

use crate::settings::{self, Settings};

/// The client ID Ember signs in with when none is configured.
///
/// This is the public desktop client ID that librespot itself uses. It is the
/// one Spotify accepts for streaming audio through librespot, and it means a
/// new user can sign in without creating a developer app first.
pub const DEFAULT_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";

/// Environment variable that overrides [`DEFAULT_CLIENT_ID`].
pub const CLIENT_ID_ENV: &str = "EMBER_SPOTIFY_CLIENT_ID";

/// Local port that receives the browser redirect after sign-in.
///
/// The redirect URI is `http://127.0.0.1:5588/login`. A custom client ID must
/// have exactly this URI registered in the Spotify developer dashboard.
pub const REDIRECT_PORT: u16 = 5588;

/// Where to create a Spotify app for a client ID of one's own.
pub const DASHBOARD_URL: &str = "https://developer.spotify.com/dashboard";

/// The redirect URI a custom client ID must have registered.
pub fn redirect_uri() -> String {
    format!("http://127.0.0.1:{REDIRECT_PORT}/login")
}

/// Environment variable that turns Ember's own speaker off (`off`, `0`, `false`, `no`).
pub const SPEAKER_ENV: &str = "EMBER_SPEAKER";

fn is_off(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "no"
    )
}

/// Discord status: `off`, or an application ID to show Ember with.
/// Wins over the setting saved by `ember discord`.
pub const DISCORD_ENV: &str = "EMBER_DISCORD";

/// Ember's own Discord application ("Ember", with its logo), so the status
/// works with no setup. `ember discord <id>` picks a different one; an
/// empty string would turn the status off unless one is set.
pub const DEFAULT_DISCORD_APP_ID: &str = "1578874156311646389";

/// Where to create a Discord application for the status.
pub const DISCORD_PORTAL_URL: &str = "https://discord.com/developers/applications";

/// Discord application IDs are snowflakes: 17 to 20 digits.
pub fn is_valid_discord_app_id(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())
}

/// What a Discord setting (saved or from the environment) says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordSetting {
    Off,
    App(String),
}

impl DiscordSetting {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if is_off(value) {
            Some(Self::Off)
        } else if is_valid_discord_app_id(value) {
            Some(Self::App(value.to_owned()))
        } else {
            None
        }
    }
}

/// Name shown for Ember in the "Connect to a device" list of other Spotify apps.
pub const DEVICE_NAME: &str = "Ember";

/// Upper bound for the on-disk audio cache.
pub const AUDIO_CACHE_LIMIT_BYTES: u64 = 1024 * 1024 * 1024;

/// Where Ember keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// Credentials and small state (volume). Survives cache clears.
    pub data_dir: PathBuf,
    /// Re-creatable data such as the audio cache.
    pub cache_dir: PathBuf,
    /// Log files, so problems can be diagnosed without a terminal.
    pub log_dir: PathBuf,
}

impl AppPaths {
    /// Resolve the platform directories, e.g. `~/Library/Application Support/Ember`
    /// on macOS or `~/.local/share/ember` on Linux.
    pub fn resolve() -> Self {
        match ProjectDirs::from("app", "Ember", "Ember") {
            Some(dirs) => Self {
                data_dir: dirs.data_local_dir().to_path_buf(),
                cache_dir: dirs.cache_dir().to_path_buf(),
                log_dir: dirs.data_local_dir().join("logs"),
            },
            // No home directory (rare, e.g. some containers): fall back to temp.
            None => {
                let base = std::env::temp_dir().join("ember");
                Self {
                    data_dir: base.join("data"),
                    cache_dir: base.join("cache"),
                    log_dir: base.join("logs"),
                }
            }
        }
    }

    pub fn audio_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("audio")
    }

    /// Playlists and albums opened before, so they open at once.
    pub fn lists_dir(&self) -> PathBuf {
        self.cache_dir.join("lists")
    }

    /// Lyrics found before, so they work offline.
    pub fn lyrics_dir(&self) -> PathBuf {
        self.cache_dir.join("lyrics")
    }

    /// Song videos shown lately.
    pub fn videos_dir(&self) -> PathBuf {
        self.cache_dir.join("videos")
    }

    /// Whether song videos are switched off.
    pub fn videos_off_file(&self) -> PathBuf {
        self.data_dir.join("videos_off")
    }

    /// What was listened to, one song a line.
    pub fn history_file(&self) -> PathBuf {
        self.data_dir.join("history.jsonl")
    }

    /// The lists last played from Ember, for the home screen.
    pub fn recents_file(&self) -> PathBuf {
        self.data_dir.join("recents.json")
    }

    /// Saved Web API tokens.
    pub fn token_file(&self) -> PathBuf {
        self.data_dir.join("token.json")
    }

    /// Client ID entered in the app.
    pub fn client_id_file(&self) -> PathBuf {
        self.data_dir.join("client_id")
    }

    /// The chosen player theme.
    pub fn theme_file(&self) -> PathBuf {
        self.data_dir.join("theme")
    }

    /// The Discord status setting from `ember discord`.
    /// The version whose "what's new" was last shown.
    pub fn welcomed_file(&self) -> PathBuf {
        self.data_dir.join("welcomed")
    }

    /// The Last.fm sign-in from `ember lastfm login`.
    pub fn lastfm_file(&self) -> PathBuf {
        self.data_dir.join("lastfm.json")
    }

    /// Scrobbles that couldn't be sent yet.
    pub fn lastfm_queue_file(&self) -> PathBuf {
        self.data_dir.join("lastfm-queue.json")
    }

    pub fn discord_file(&self) -> PathBuf {
        self.data_dir.join("discord")
    }

    pub fn credentials_file(&self) -> PathBuf {
        // librespot's cache writes `credentials.json` inside the data dir.
        self.data_dir.join("credentials.json")
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub client_id: String,
    pub redirect_port: u16,
    pub device_name: String,
    pub audio_cache_limit: u64,
    pub paths: AppPaths,
    /// Play through Ember's own speaker when Spotify allows it. Off with
    /// `--app` or `EMBER_SPEAKER=off`: then only the Spotify app plays.
    pub speaker: bool,
    /// The Discord application to show the playing song with, if any. Off
    /// with `--no-discord`, `EMBER_DISCORD=off` or `ember discord off`.
    pub discord_app_id: Option<String>,
    /// Where `config.toml` is (it may not exist).
    pub settings_file: PathBuf,
    /// What `config.toml` says.
    pub settings: Settings,
    /// Why `config.toml` couldn't be used, if it couldn't.
    pub settings_problem: Option<String>,
}

impl AppConfig {
    /// Build the configuration from the environment and platform defaults.
    pub fn load() -> Self {
        let paths = AppPaths::resolve();
        let saved = std::fs::read_to_string(paths.client_id_file()).ok();
        let saved_discord = std::fs::read_to_string(paths.discord_file()).ok();
        let mut config = Self::from_lookup(
            |key| {
                let env = std::env::var(key).ok().filter(|v| !v.trim().is_empty());
                match key {
                    CLIENT_ID_ENV => env.or_else(|| saved.clone()),
                    DISCORD_ENV => env.or_else(|| saved_discord.clone()),
                    _ => env,
                }
            },
            paths,
        );
        let (settings, problem) = Settings::load(&config.settings_file);
        config.settings = settings;
        config.settings_problem = problem;
        config
    }

    /// Build the configuration from any key lookup. Used by `load` and by tests.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>, paths: AppPaths) -> Self {
        let client_id = match lookup(CLIENT_ID_ENV).map(|v| v.trim().to_owned()) {
            Some(id) if is_valid_client_id(&id) => id,
            Some(id) if !id.is_empty() => {
                log::warn!("Ignoring {CLIENT_ID_ENV}: '{id}' is not a 32 character hex client ID");
                DEFAULT_CLIENT_ID.to_owned()
            }
            _ => DEFAULT_CLIENT_ID.to_owned(),
        };

        Self {
            client_id,
            redirect_port: REDIRECT_PORT,
            device_name: DEVICE_NAME.to_owned(),
            audio_cache_limit: AUDIO_CACHE_LIMIT_BYTES,
            paths,
            speaker: !lookup(SPEAKER_ENV).is_some_and(|v| is_off(&v)),
            discord_app_id: discord_app_id(lookup(DISCORD_ENV).as_deref()),
            settings_file: settings::config_file(lookup(settings::CONFIG_ENV)),
            settings: Settings::default(),
            settings_problem: None,
        }
    }

    pub fn uses_custom_client_id(&self) -> bool {
        self.client_id != DEFAULT_CLIENT_ID
    }
}

/// The Discord application to use, from the setting or the default.
fn discord_app_id(setting: Option<&str>) -> Option<String> {
    let default = || Some(DEFAULT_DISCORD_APP_ID.to_owned()).filter(|id| !id.is_empty());
    match setting.map(|v| (v, DiscordSetting::parse(v))) {
        None => default(),
        Some((_, Some(DiscordSetting::Off))) => None,
        Some((_, Some(DiscordSetting::App(id)))) => Some(id),
        Some((value, None)) => {
            log::warn!(
                "Ignoring Discord setting '{}': not an application ID",
                value.trim()
            );
            default()
        }
    }
}

/// Spotify client IDs are 32 lowercase or uppercase hex characters.
pub fn is_valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> AppPaths {
        AppPaths {
            data_dir: "/data".into(),
            cache_dir: "/cache".into(),
            log_dir: "/logs".into(),
        }
    }

    #[test]
    fn defaults_without_environment() {
        let config = AppConfig::from_lookup(|_| None, paths());
        assert_eq!(config.client_id, DEFAULT_CLIENT_ID);
        assert!(!config.uses_custom_client_id());
        assert_eq!(config.redirect_port, 5588);
    }

    #[test]
    fn custom_client_id_is_used_when_valid() {
        let id = "0123456789abcdef0123456789ABCDEF";
        let config = AppConfig::from_lookup(|_| Some(format!("  {id} ")), paths());
        assert_eq!(config.client_id, id);
        assert!(config.uses_custom_client_id());
    }

    #[test]
    fn invalid_client_id_falls_back_to_default() {
        for bad in ["", "abc", "zz23456789abcdef0123456789abcdef"] {
            let config = AppConfig::from_lookup(|_| Some(bad.to_owned()), paths());
            assert_eq!(config.client_id, DEFAULT_CLIENT_ID, "input {bad:?}");
        }
    }

    #[test]
    fn speaker_is_on_unless_turned_off() {
        assert!(AppConfig::from_lookup(|_| None, paths()).speaker);
        for off in ["off", "0", "FALSE", " no "] {
            let config =
                AppConfig::from_lookup(|key| (key == SPEAKER_ENV).then(|| off.to_owned()), paths());
            assert!(!config.speaker, "{off:?}");
        }
        let on = AppConfig::from_lookup(|key| (key == SPEAKER_ENV).then(|| "on".into()), paths());
        assert!(on.speaker);
    }

    #[test]
    fn discord_setting() {
        let with = |v: &'static str| {
            AppConfig::from_lookup(
                move |key| (key == DISCORD_ENV).then(|| v.to_owned()),
                paths(),
            )
            .discord_app_id
        };
        let id = "1312345678901234567";
        assert_eq!(with(id), Some(id.to_owned()));
        assert_eq!(with(" 1312345678901234567\n"), Some(id.to_owned()));
        assert_eq!(with("off"), None);
        let default = Some(DEFAULT_DISCORD_APP_ID.to_owned());
        assert_eq!(with("not-an-id"), default);
        assert_eq!(
            AppConfig::from_lookup(|_| None, paths()).discord_app_id,
            default
        );
        assert_eq!(DiscordSetting::parse("OFF"), Some(DiscordSetting::Off));
        assert_eq!(DiscordSetting::parse("123"), None);
    }

    #[test]
    fn derived_paths() {
        let p = paths();
        assert_eq!(p.audio_cache_dir(), PathBuf::from("/cache/audio"));
        assert_eq!(
            p.credentials_file(),
            PathBuf::from("/data/credentials.json")
        );
    }
}
