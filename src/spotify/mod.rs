//! Spotify concepts that don't depend on librespot, so they stay easy to test.

mod link;

pub use link::{LinkError, LinkKind, SpotifyLink};
