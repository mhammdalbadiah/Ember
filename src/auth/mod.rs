//! Spotify sign-in: the OAuth 2.0 authorization code flow with PKCE.
//!
//! The flow opens the user's browser on Spotify's consent page and receives
//! the redirect on a short-lived local HTTP listener. No client secret is
//! involved, so nothing sensitive ships inside the app.

mod error;
mod oauth;
mod pkce;

pub use error::AuthError;
pub use oauth::{
    OAuthSettings, PendingSignIn, SCOPES, TOKEN_URL, TokenGrant, parse_callback, refresh_token,
};
pub use pkce::{Pkce, random_state};
