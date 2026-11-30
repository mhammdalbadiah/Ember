//! Ember: a desktop Spotify client.
//!
//! Layout:
//! - [`auth`]: browser sign-in (OAuth 2.0 + PKCE)
//! - [`engine`]: background playback engine (librespot, Spotify Connect)
//! - [`spotify`]: Spotify helpers with no librespot dependency
//! - [`ui`]: the Iced window
//! - [`config`], [`logging`]: defaults, paths and log files

pub mod auth;
pub mod config;
pub mod engine;
pub mod logging;
pub mod spotify;
pub mod ui;
