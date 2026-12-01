//! Saved Web API tokens, so Ember stays signed in between launches.

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::auth::TokenGrant;

/// Refresh this many seconds before Spotify's expiry, to absorb clock skew
/// and request time.
const REFRESH_MARGIN_SECS: u64 = 60;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenSet {
    /// The client ID the tokens belong to. Tokens of another ID are ignored.
    pub client_id: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix time (seconds) when the access token expires.
    pub expires_at: u64,
}

impl std::fmt::Debug for TokenSet {
    // Never write tokens to logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet")
            .field("client_id", &self.client_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl TokenSet {
    /// Tokens from a fresh sign-in. `None` if Spotify sent no refresh token.
    pub fn from_grant(client_id: &str, grant: TokenGrant, now: u64) -> Option<Self> {
        Some(Self {
            client_id: client_id.to_owned(),
            access_token: grant.access_token,
            refresh_token: grant.refresh_token.filter(|t| !t.is_empty())?,
            expires_at: now + grant.expires_in,
        })
    }

    /// Apply a refresh. Spotify may or may not rotate the refresh token.
    pub fn apply_refresh(&mut self, grant: TokenGrant, now: u64) {
        self.access_token = grant.access_token;
        if let Some(refresh) = grant.refresh_token.filter(|t| !t.is_empty()) {
            self.refresh_token = refresh;
        }
        self.expires_at = now + grant.expires_in;
    }

    pub fn needs_refresh(&self, now: u64) -> bool {
        now + REFRESH_MARGIN_SECS >= self.expires_at
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Load saved tokens if they exist and belong to `client_id`.
pub async fn load(path: &Path, client_id: &str) -> Option<TokenSet> {
    let text = tokio::fs::read_to_string(path).await.ok()?;
    match serde_json::from_str::<TokenSet>(&text) {
        Ok(tokens) if tokens.client_id == client_id => Some(tokens),
        Ok(_) => {
            log::info!("saved sign-in belongs to another client ID; ignoring it");
            None
        }
        Err(e) => {
            log::warn!("ignoring unreadable {}: {e}", path.display());
            None
        }
    }
}

/// Save tokens atomically, readable only by the current user.
pub async fn save(path: &Path, tokens: &TokenSet) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let json = serde_json::to_vec_pretty(tokens).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    tokio::fs::write(&tmp, json).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await?;
    }
    tokio::fs::rename(&tmp, path).await
}

pub async fn delete(path: &Path) {
    match tokio::fs::remove_file(path).await {
        Ok(()) => log::info!("removed saved sign-in"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not remove {}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(access: &str, refresh: Option<&str>) -> TokenGrant {
        serde_json::from_value(serde_json::json!({
            "access_token": access,
            "refresh_token": refresh,
            "expires_in": 3600,
        }))
        .unwrap()
    }

    #[test]
    fn grant_without_refresh_token_is_rejected() {
        assert!(TokenSet::from_grant("c", grant("a", None), 0).is_none());
        assert!(TokenSet::from_grant("c", grant("a", Some("")), 0).is_none());
    }

    #[test]
    fn refresh_timing() {
        let t = TokenSet::from_grant("c", grant("a", Some("r")), 1000).unwrap();
        assert_eq!(t.expires_at, 4600);
        assert!(!t.needs_refresh(1000));
        assert!(!t.needs_refresh(4539));
        assert!(t.needs_refresh(4540));
    }

    #[test]
    fn refresh_keeps_old_refresh_token_unless_rotated() {
        let mut t = TokenSet::from_grant("c", grant("a", Some("r1")), 0).unwrap();
        t.apply_refresh(grant("a2", None), 10);
        assert_eq!(
            (t.access_token.as_str(), t.refresh_token.as_str()),
            ("a2", "r1")
        );
        t.apply_refresh(grant("a3", Some("r2")), 20);
        assert_eq!(t.refresh_token, "r2");
        assert_eq!(t.expires_at, 3620);
    }

    #[test]
    fn debug_hides_tokens() {
        let t = TokenSet::from_grant("c", grant("secret-a", Some("secret-r")), 0).unwrap();
        let s = format!("{t:?}");
        assert!(!s.contains("secret"));
    }

    #[tokio::test]
    async fn save_load_round_trip_checks_client_id() {
        let dir = std::env::temp_dir().join(format!("ember-token-test-{}", std::process::id()));
        let path = dir.join("token.json");
        let t = TokenSet::from_grant("client-a", grant("a", Some("r")), 0).unwrap();
        save(&path, &t).await.unwrap();
        assert_eq!(load(&path, "client-a").await, Some(t));
        assert_eq!(load(&path, "client-b").await, None);
        delete(&path).await;
        assert_eq!(load(&path, "client-a").await, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
