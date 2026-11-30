use thiserror::Error;

/// Everything that can go wrong while signing in.
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("could not listen on 127.0.0.1:{port}: {source}")]
    PortInUse {
        port: u16,
        #[source]
        source: std::io::Error,
    },
    #[error("sign-in timed out")]
    TimedOut,
    #[error("sign-in was declined: {0}")]
    Denied(String),
    #[error("the sign-in response did not match the request")]
    StateMismatch,
    #[error("the redirect did not contain an authorization code")]
    MissingCode,
    #[error("network error during sign-in: {0}")]
    Network(#[from] reqwest::Error),
    #[error("Spotify rejected the sign-in ({status}): {body}")]
    Rejected { status: u16, body: String },
}

impl AuthError {
    /// A short, friendly explanation for the UI.
    pub fn user_message(&self) -> String {
        match self {
            Self::PortInUse { port, .. } => format!(
                "Ember couldn't start its sign-in helper because port {port} is in use. \
                 Close any other app using it, then try again."
            ),
            Self::TimedOut => "Sign-in timed out. Press Sign in to try again.".into(),
            Self::Denied(reason) if reason == "access_denied" => {
                "Sign-in was cancelled in the browser.".into()
            }
            Self::Denied(reason) => format!("Spotify didn't allow the sign-in ({reason})."),
            Self::StateMismatch | Self::MissingCode => {
                "The sign-in response looked wrong. Please try again.".into()
            }
            Self::Network(_) => {
                "Couldn't reach Spotify to finish signing in. Check your internet connection."
                    .into()
            }
            Self::Rejected { status, .. } => {
                format!("Spotify rejected the sign-in (HTTP {status}). Please try again.")
            }
        }
    }
}
