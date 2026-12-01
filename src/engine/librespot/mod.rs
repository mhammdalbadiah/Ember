//! Built-in playback through librespot (optional, `librespot-backend` feature).
//!
//! Ember plays through librespot only when built with
//! `--features librespot-backend` and started with `EMBER_BACKEND=librespot`.
//! It's off by default because Spotify refuses audio keys to librespot for
//! many accounts (librespot issue #1649), which leaves tracks undecryptable.

mod connection;
mod convert;
mod error;
mod runner;

pub(crate) use crate::engine::{Command, ConnectionState, Event, PlaybackUpdate, TrackInfo};
pub use error::ConnectFailure;
pub(crate) use runner::Engine;
