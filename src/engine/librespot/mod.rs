//! librespot pieces (feature `librespot-backend`, on by default).
//!
//! [`connection`] builds the Spotify Connect device that Ember's own speaker
//! (`engine::speaker`) plays through. The rest is an older, standalone engine
//! that does everything through librespot, opt-in with
//! `EMBER_BACKEND=librespot`. It is off by default because Spotify refuses
//! audio keys to librespot for many accounts (librespot issue #1649), and
//! without the Web API it has no fallback.

pub(crate) mod connection;
mod convert;
mod error;
mod runner;

pub(crate) use crate::engine::{Command, ConnectionState, Event, PlaybackUpdate, TrackInfo};
pub use error::ConnectFailure;
pub(crate) use runner::{Engine, open_cache};
