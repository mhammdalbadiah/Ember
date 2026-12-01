//! Turn librespot errors into something a person can act on.

use librespot_core::error::{Error, ErrorKind};

/// Why connecting to Spotify failed, grouped by what Ember should do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectFailure {
    /// Network trouble. Retry automatically.
    Offline,
    /// Saved credentials no longer work. Ask the user to sign in again.
    CredentialsRejected,
    /// The account can't stream through librespot.
    PremiumRequired,
    /// No speakers or headphones found.
    NoAudioDevice,
    /// Anything else. Retry automatically, but show the detail.
    Other(String),
}

impl ConnectFailure {
    pub fn from_error(error: &Error) -> Self {
        classify(error.kind, &error.to_string())
    }

    pub fn user_message(&self) -> String {
        match self {
            Self::Offline => "Can't reach Spotify. Check your internet connection.".into(),
            Self::CredentialsRejected => {
                "Your Spotify session has expired. Please sign in again.".into()
            }
            Self::PremiumRequired => "Ember needs a Spotify Premium account to play music. \
                 Upgrade at spotify.com/premium, then sign in again."
                .into(),
            Self::NoAudioDevice => "No speakers or headphones were found. \
                 Connect an audio device, then press Retry."
                .into(),
            Self::Other(detail) => format!("Couldn't connect to Spotify ({detail})."),
        }
    }

    /// Whether Ember should keep retrying on its own.
    pub fn retries_automatically(&self) -> bool {
        matches!(self, Self::Offline | Self::Other(_))
    }
}

/// Classify by error kind first, then by librespot's login failure text.
pub fn classify(kind: ErrorKind, message: &str) -> ConnectFailure {
    let lower = message.to_ascii_lowercase();
    if lower.contains("premium account required") {
        return ConnectFailure::PremiumRequired;
    }
    match kind {
        ErrorKind::PermissionDenied | ErrorKind::Unauthenticated => {
            ConnectFailure::CredentialsRejected
        }
        ErrorKind::Unavailable | ErrorKind::DeadlineExceeded | ErrorKind::Aborted => {
            ConnectFailure::Offline
        }
        _ if lower.contains("dns")
            || lower.contains("connection refused")
            || lower.contains("timed out")
            || lower.contains("network") =>
        {
            ConnectFailure::Offline
        }
        _ => ConnectFailure::Other(message.chars().take(120).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premium_is_detected_from_login_failure() {
        let f = classify(
            ErrorKind::PermissionDenied,
            "Login failed with reason: Premium account required",
        );
        assert_eq!(f, ConnectFailure::PremiumRequired);
        assert!(!f.retries_automatically());
    }

    #[test]
    fn bad_credentials_need_sign_in() {
        let f = classify(
            ErrorKind::PermissionDenied,
            "Login failed with reason: Bad credentials",
        );
        assert_eq!(f, ConnectFailure::CredentialsRejected);
        assert!(!f.retries_automatically());
    }

    #[test]
    fn network_problems_retry() {
        assert_eq!(
            classify(ErrorKind::Unavailable, "x"),
            ConnectFailure::Offline
        );
        assert_eq!(
            classify(ErrorKind::Unknown, "failed to lookup address: dns error"),
            ConnectFailure::Offline
        );
        assert!(ConnectFailure::Offline.retries_automatically());
    }

    #[test]
    fn everything_else_keeps_detail() {
        let f = classify(ErrorKind::Internal, "something odd");
        assert_eq!(f, ConnectFailure::Other("something odd".into()));
        assert!(f.user_message().contains("something odd"));
    }

    #[test]
    fn real_librespot_errors_classify() {
        let e = Error::unavailable("socket closed");
        assert_eq!(ConnectFailure::from_error(&e), ConnectFailure::Offline);
    }
}
