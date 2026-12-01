//! Browser based sign-in with a local redirect listener.

use std::time::Duration;

use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::timeout,
};
use url::Url;

use super::{AuthError, Pkce, random_state};

const AUTHORIZE_URL: &str = "https://accounts.spotify.com/authorize";
pub const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const CALLBACK_PATH: &str = "/login";

/// How long Ember waits for the user to approve in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long a single browser connection may take to send its request.
/// Browsers open speculative connections that never send anything.
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 16 * 1024;

/// Scopes requested at sign-in. `streaming` is what playback needs; the rest
/// cover later phases (library, playlists, now playing) so users won't have to
/// sign in again when those land.
pub const SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "user-read-recently-played",
    "user-top-read",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthSettings {
    pub client_id: String,
    pub redirect_port: u16,
}

impl OAuthSettings {
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.redirect_port)
    }

    /// The Spotify consent page URL for this sign-in attempt.
    pub fn authorize_url(&self, pkce: &Pkce, state: &str) -> Url {
        let mut url = Url::parse(AUTHORIZE_URL).expect("static URL is valid");
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &self.redirect_uri())
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &pkce.challenge)
            .append_pair("state", state)
            .append_pair("scope", &SCOPES.join(" "));
        url
    }
}

/// A sign-in in progress: the listener is bound and the URL is ready to open.
///
/// Dropping it (for example when the user presses Cancel) closes the listener
/// and frees the port immediately.
pub struct PendingSignIn {
    settings: OAuthSettings,
    listener: TcpListener,
    pkce: Pkce,
    state: String,
    url: Url,
}

impl PendingSignIn {
    /// Bind the redirect listener and prepare a fresh PKCE/state pair.
    pub async fn start(settings: OAuthSettings) -> Result<Self, AuthError> {
        let listener = TcpListener::bind(("127.0.0.1", settings.redirect_port))
            .await
            .map_err(|source| AuthError::PortInUse {
                port: settings.redirect_port,
                source,
            })?;
        let pkce = Pkce::generate();
        let state = random_state();
        let url = settings.authorize_url(&pkce, &state);
        Ok(Self {
            settings,
            listener,
            pkce,
            state,
            url,
        })
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Wait for the browser redirect, then exchange the code for tokens.
    pub async fn finish(self, http: &reqwest::Client) -> Result<TokenGrant, AuthError> {
        let code = timeout(SIGN_IN_TIMEOUT, wait_for_code(&self.listener, &self.state))
            .await
            .map_err(|_| AuthError::TimedOut)??;
        drop(self.listener);
        exchange_code(http, &self.settings, &self.pkce, &code).await
    }
}

/// Accept browser connections until one carries our redirect.
async fn wait_for_code(listener: &TcpListener, expected_state: &str) -> Result<String, AuthError> {
    // Each connection is handled in its own task, so an idle speculative
    // connection can't hold up the real redirect.
    let (tx, mut rx) = mpsc::channel::<Result<String, AuthError>>(4);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let tx = tx.clone();
                let expected = expected_state.to_owned();
                tokio::spawn(async move {
                    if let Some(result) = handle_connection(stream, &expected).await {
                        let _ = tx.send(result).await;
                    }
                });
            }
            Some(result) = rx.recv() => return result,
        }
    }
}

/// Serve one browser request. Returns `None` for requests that aren't the redirect.
async fn handle_connection(
    mut stream: TcpStream,
    expected_state: &str,
) -> Option<Result<String, AuthError>> {
    let target = match timeout(REQUEST_READ_TIMEOUT, read_request_target(&mut stream)).await {
        Ok(Some(target)) => target,
        _ => return None,
    };

    let outcome = parse_callback(&target, expected_state);
    let (status, page) = match &outcome {
        None => (
            "404 Not Found",
            page_html("Not found", "Nothing to see here."),
        ),
        Some(Ok(_)) => (
            "200 OK",
            page_html(
                "You're signed in",
                "Ember is connecting to Spotify. You can close this tab and go back to Ember.",
            ),
        ),
        Some(Err(err)) => (
            "400 Bad Request",
            page_html("Sign-in failed", &err.user_message()),
        ),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
    outcome
}

/// Read the request line of an HTTP request and return its target (path + query).
async fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(2).any(|w| w == b"\r\n") || buf.len() >= MAX_REQUEST_BYTES {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().next()?;
    let mut parts = line.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some("GET"), Some(target)) => Some(target.to_owned()),
        _ => None,
    }
}

/// Interpret a request target such as `/login?code=...&state=...`.
///
/// Returns `None` when the request is not for the callback path (favicons,
/// probes), so the listener keeps waiting.
pub fn parse_callback(target: &str, expected_state: &str) -> Option<Result<String, AuthError>> {
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    if url.path() != CALLBACK_PATH {
        return None;
    }

    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }

    if state.as_deref() != Some(expected_state) {
        return Some(Err(AuthError::StateMismatch));
    }
    if let Some(error) = error {
        return Some(Err(AuthError::Denied(error)));
    }
    Some(code.filter(|c| !c.is_empty()).ok_or(AuthError::MissingCode))
}

/// Tokens returned by Spotify's token endpoint.
#[derive(Clone, Deserialize)]
pub struct TokenGrant {
    pub access_token: String,
    /// Present on sign-in; a refresh may or may not rotate it.
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Lifetime of the access token in seconds.
    #[serde(default = "default_expires_in")]
    pub expires_in: u64,
}

impl std::fmt::Debug for TokenGrant {
    // Never write tokens to logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenGrant")
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

fn default_expires_in() -> u64 {
    3600
}

/// Swap a refresh token for a new access token (PKCE clients need no secret).
pub async fn refresh_token(
    http: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenGrant, AuthError> {
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", client_id),
    ];
    post_token(http, token_url, &form).await
}

async fn post_token(
    http: &reqwest::Client,
    token_url: &str,
    form: &[(&str, &str)],
) -> Result<TokenGrant, AuthError> {
    let response = http.post(token_url).form(form).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(AuthError::Rejected {
            status: status.as_u16(),
            body: body.chars().take(300).collect(),
        });
    }
    Ok(response.json().await?)
}

async fn exchange_code(
    http: &reqwest::Client,
    settings: &OAuthSettings,
    pkce: &Pkce,
    code: &str,
) -> Result<TokenGrant, AuthError> {
    let redirect_uri = settings.redirect_uri();
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", settings.client_id.as_str()),
        ("code_verifier", pkce.verifier.as_str()),
    ];
    post_token(http, &token_url(), &form).await
}

/// Spotify's token endpoint. Debug builds can point it at a local mock
/// (with `EMBER_DEV_API_BASE`, like the Web API) to test sign-in end to end.
fn token_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("EMBER_DEV_API_BASE") {
        return format!("{base}/api/token");
    }
    TOKEN_URL.to_owned()
}

fn page_html(title: &str, message: &str) -> String {
    let title = html_escape(title);
    let message = html_escape(message);
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Ember · {title}</title>\
         <style>body{{background:#121212;color:#f2f2f2;font-family:system-ui,sans-serif;\
         display:flex;align-items:center;justify-content:center;height:100vh;margin:0}}\
         main{{text-align:center;max-width:28rem;padding:2rem}}h1{{color:#ff7a3d}}</style>\
         </head><body><main><h1>{title}</h1><p>{message}</p></main></body></html>"
    )
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> OAuthSettings {
        OAuthSettings {
            client_id: "0123456789abcdef0123456789abcdef".into(),
            redirect_port: 5588,
        }
    }

    #[test]
    fn authorize_url_has_required_parameters() {
        let pkce = Pkce::from_verifier("v".repeat(43));
        let url = settings().authorize_url(&pkce, "xyz");
        assert_eq!(url.host_str(), Some("accounts.spotify.com"));
        let get = |k: &str| {
            url.query_pairs()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.into_owned())
        };
        assert_eq!(
            get("client_id").as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(get("response_type").as_deref(), Some("code"));
        assert_eq!(
            get("redirect_uri").as_deref(),
            Some("http://127.0.0.1:5588/login")
        );
        assert_eq!(get("code_challenge_method").as_deref(), Some("S256"));
        assert_eq!(get("code_challenge"), Some(pkce.challenge));
        assert_eq!(get("state").as_deref(), Some("xyz"));
        assert!(get("scope").unwrap().split(' ').any(|s| s == "streaming"));
    }

    #[test]
    fn callback_with_code() {
        let result = parse_callback("/login?code=abc&state=s1", "s1").unwrap();
        assert_eq!(result.unwrap(), "abc");
    }

    #[test]
    fn callback_ignores_other_paths() {
        assert!(parse_callback("/favicon.ico", "s1").is_none());
        assert!(parse_callback("/", "s1").is_none());
    }

    #[test]
    fn callback_rejects_wrong_state() {
        let result = parse_callback("/login?code=abc&state=evil", "s1").unwrap();
        assert!(matches!(result, Err(AuthError::StateMismatch)));
        let result = parse_callback("/login?code=abc", "s1").unwrap();
        assert!(matches!(result, Err(AuthError::StateMismatch)));
    }

    #[test]
    fn callback_reports_denial() {
        let result = parse_callback("/login?error=access_denied&state=s1", "s1").unwrap();
        let err = result.unwrap_err();
        assert!(matches!(err, AuthError::Denied(_)));
        assert!(err.user_message().contains("cancelled"));
    }

    #[test]
    fn callback_without_code() {
        let result = parse_callback("/login?state=s1", "s1").unwrap();
        assert!(matches!(result, Err(AuthError::MissingCode)));
    }

    #[tokio::test]
    async fn listener_serves_redirect_and_ignores_noise() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let client = tokio::spawn(async move {
            // An idle speculative connection that never sends anything.
            let _idle = TcpStream::connect(addr).await.unwrap();
            // A favicon request that must be ignored.
            let mut favicon = TcpStream::connect(addr).await.unwrap();
            favicon
                .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut sink = Vec::new();
            favicon.read_to_end(&mut sink).await.unwrap();
            assert!(String::from_utf8_lossy(&sink).starts_with("HTTP/1.1 404"));
            // The real redirect.
            let mut real = TcpStream::connect(addr).await.unwrap();
            real.write_all(b"GET /login?code=the-code&state=st HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut body = Vec::new();
            real.read_to_end(&mut body).await.unwrap();
            String::from_utf8_lossy(&body).into_owned()
        });

        let code = timeout(Duration::from_secs(5), wait_for_code(&listener, "st"))
            .await
            .expect("did not time out")
            .expect("got a code");
        assert_eq!(code, "the-code");
        let body = client.await.unwrap();
        assert!(body.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("You're signed in"));
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(html_escape("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
    }
}
