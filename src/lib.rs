//! Ember: a Spotify client for the terminal.
//!
//! Layout:
//! - [`auth`]: browser sign-in (OAuth 2.0 + PKCE)
//! - [`engine`]: background playback engine (Spotify Web API, or librespot)
//! - [`spotify`]: Spotify helpers with no librespot dependency
//! - [`tui`]: the terminal player
//! - [`presence`]: the song on the Discord profile
//! - [`media_controls`]: the system's media controls and media keys
//! - [`history`]: what was listened to, for the "Your listening" page
//! - [`lastfm`]: Last.fm scrobbling
//! - [`cli`]: one-shot commands such as `ember next`
//! - [`config`], [`settings`], [`logging`]: defaults, paths, `config.toml`
//!   and log files

pub mod auth;
pub mod cli;
pub mod config;
pub mod engine;
pub mod history;
pub mod lastfm;
pub mod logging;
pub mod media_controls;
pub mod presence;
pub mod settings;
pub mod spotify;
pub mod tui;
