//! Default backend: control the official Spotify app through the Web API.
//!
//! The Spotify app (desktop, phone or speaker) produces the sound; Ember is
//! the remote. This works for every Premium account, unlike
//! librespot, which Spotify blocks for many accounts.

pub mod api;
mod browse;
pub mod model;
mod runner;
pub mod token;

pub use runner::Engine;
