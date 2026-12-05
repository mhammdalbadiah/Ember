//! Ember: a Spotify client for the terminal.
//!
//! Layout:
//! - [`auth`]: browser sign-in (OAuth 2.0 + PKCE)
//! - [`engine`]: background playback engine (Spotify Web API, or librespot)
//! - [`spotify`]: Spotify helpers with no librespot dependency
//! - [`tui`]: the terminal player
//! - [`presence`]: the song on the Discord profile
//! - [`cli`]: one-shot commands such as `ember next`
//! - [`config`], [`logging`]: defaults, paths and log files

pub mod auth;
pub mod cli;
pub mod config;
pub mod engine;
pub mod logging;
pub mod presence;
pub mod spotify;
pub mod tui;
