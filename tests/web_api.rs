//! The Web API client against a scripted local server: token refresh on 401,
//! empty responses, and error mapping.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use ember::engine::web::{
    api::{Api, ApiError, Endpoints, PlayTarget},
    token::{TokenSet, now_secs},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// One request as the fake server saw it.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    auth: Option<String>,
    body: String,
}

type Handler = Arc<dyn Fn(&Seen) -> (u16, Vec<(&'static str, String)>, String) + Send + Sync>;

async fn serve(handler: Handler) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let handler = handler.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read headers, then Content-Length bytes of body.
                let (head, mut body) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&buf[..pos]).into_owned(),
                            buf[pos + 4..].to_vec(),
                        );
                    }
                };
                let header = |name: &str| {
                    head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
                    })
                };
                let len: usize = header("content-length")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while body.len() < len {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                let seen = Seen {
                    line: head.lines().next().unwrap_or_default().to_owned(),
                    auth: header("authorization"),
                    body: String::from_utf8_lossy(&body).into_owned(),
                };
                log.lock().unwrap().push(seen.clone());
                let (status, headers, body) = handler(&seen);
                let mut response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in headers {
                    response.push_str(&format!("{k}: {v}\r\n"));
                }
                response.push_str("\r\n");
                response.push_str(&body);
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (base, seen)
}

fn api(base: &str, access: &str, expires_in: u64) -> Api {
    let tokens = TokenSet {
        client_id: "client".into(),
        access_token: access.into(),
        refresh_token: "refresh-1".into(),
        expires_at: now_secs() + expires_in,
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .unwrap();
    Api::new(
        http,
        Endpoints {
            api_base: format!("{base}/v1"),
            token_url: format!("{base}/token"),
        },
        tokens,
        None,
    )
}

const PLAYER: &str = r#"{"is_playing": true, "device": {"id": "d", "name": "Mac", "type": "Computer",
    "is_active": true, "volume_percent": 30},
    "item": {"uri": "spotify:track:t", "name": "Song", "artists": [{"name": "A"}], "duration_ms": 1}}"#;

#[tokio::test]
async fn refreshes_on_401_and_retries() {
    let (base, seen) = serve(Arc::new(|req: &Seen| {
        if req.line.starts_with("POST /token") {
            assert!(req.body.contains("grant_type=refresh_token"));
            assert!(req.body.contains("refresh_token=refresh-1"));
            assert!(req.body.contains("client_id=client"));
            return (
                200,
                vec![],
                r#"{"access_token":"fresh","expires_in":3600}"#.into(),
            );
        }
        match req.auth.as_deref() {
            Some("Bearer fresh") => (200, vec![], PLAYER.into()),
            _ => (
                401,
                vec![],
                r#"{"error":{"status":401,"message":"expired"}}"#.into(),
            ),
        }
    }))
    .await;

    let state = api(&base, "stale", 3600).player().await.unwrap().unwrap();
    assert!(state.is_playing);
    assert_eq!(state.item.unwrap().track_info().title, "Song");
    let lines: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.line.clone())
        .collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
}

#[tokio::test]
async fn refreshes_before_expiry() {
    let (base, seen) = serve(Arc::new(|req: &Seen| {
        if req.line.starts_with("POST /token") {
            return (
                200,
                vec![],
                r#"{"access_token":"fresh","expires_in":3600}"#.into(),
            );
        }
        assert_eq!(req.auth.as_deref(), Some("Bearer fresh"));
        (204, vec![], String::new())
    }))
    .await;

    // Expires in 10 s: inside the refresh margin, so it refreshes first.
    assert!(api(&base, "old", 10).player().await.unwrap().is_none());
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn rejected_refresh_means_sign_in_again() {
    let (base, _) = serve(Arc::new(|req: &Seen| {
        if req.line.starts_with("POST /token") {
            return (400, vec![], r#"{"error":"invalid_grant"}"#.into());
        }
        (401, vec![], String::new())
    }))
    .await;
    assert_eq!(
        api(&base, "x", 3600).devices().await,
        Err(ApiError::SignInRequired)
    );
}

/// A fresh client, as after the rate-limit wait is over.
fn api_after_wait(base: &str) -> Api {
    api(base, "a", 3600)
}

#[tokio::test]
async fn plays_a_list_from_its_first_song() {
    // Artists don't take a starting place: those play without one.
    let (base, seen) = serve(Arc::new(|req: &Seen| {
        if req.body.contains("artist") && req.body.contains("offset") {
            let error = r#"{"error":{"status":400,"message":"Can't have offset for context type: ARTIST"}}"#;
            (400, vec![], error.into())
        } else {
            (204, vec![], String::new())
        }
    }))
    .await;
    let api = api(&base, "a", 3600);
    for uri in ["spotify:playlist:p", "spotify:artist:x"] {
        let target = PlayTarget::ContextStart(uri.into());
        assert_eq!(api.play(&target, None).await, Ok(()));
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[0].body.contains(r#""offset":{"position":0}"#));
    assert!(
        seen[0]
            .body
            .contains(r#""context_uri":"spotify:playlist:p""#)
    );
    assert!(!seen[2].body.contains("offset"));
}

#[tokio::test]
async fn plays_a_list_from_a_chosen_song() {
    // An artist can't start in the middle: the songs themselves play then.
    let (base, seen) = serve(Arc::new(|_: &Seen| (204, vec![], String::new()))).await;
    let api = api(&base, "a", 3600);
    for context in ["spotify:playlist:p", "spotify:artist:x"] {
        let target = PlayTarget::From {
            context: context.into(),
            track: "spotify:track:2".into(),
            rest: vec!["spotify:track:2".into(), "spotify:track:3".into()],
        };
        assert_eq!(api.play(&target, None).await, Ok(()));
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    let list: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(list["context_uri"], "spotify:playlist:p");
    assert_eq!(list["offset"]["uri"], "spotify:track:2");
    let songs: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(songs["uris"][1], "spotify:track:3");
    assert!(songs.get("context_uri").is_none());
}

#[tokio::test]
async fn maps_player_errors() {
    let (base, seen) = serve(Arc::new(|req: &Seen| {
        if req.line.starts_with("PUT /v1/me/player/play") {
            (404, vec![], r#"{"error":{"status":404,"message":"Player command failed: No active device found","reason":"NO_ACTIVE_DEVICE"}}"#.into())
        } else if req.line.starts_with("POST /v1/me/player/next") {
            (429, vec![("Retry-After", "7".into())], String::new())
        } else {
            (204, vec![], String::new())
        }
    }))
    .await;
    let api = api(&base, "a", 3600);

    assert_eq!(
        api.play(&PlayTarget::Context("spotify:album:x".into()), None)
            .await,
        Err(ApiError::NoActiveDevice)
    );
    assert_eq!(
        api.next(None).await,
        Err(ApiError::RateLimited(Duration::from_secs(7)))
    );
    // While Spotify says wait, nothing else goes out.
    assert!(matches!(
        api.set_volume(150, Some("dev 1")).await,
        Err(ApiError::RateLimited(_))
    ));
    assert_eq!(seen.lock().unwrap().len(), 2, "held back during the wait");

    let api = api_after_wait(&base);
    assert_eq!(api.set_volume(150, Some("dev 1")).await, Ok(()));
    api.play(
        &PlayTarget::Tracks(vec!["spotify:track:t".into()]),
        Some("d"),
    )
    .await
    .unwrap_err();

    let seen = seen.lock().unwrap();
    assert!(seen[0].body.contains(r#""context_uri":"spotify:album:x""#));
    assert!(seen[2].line.contains("volume_percent=100&device_id=dev+1"));
    assert!(seen[3].line.contains("/me/player/play?device_id=d"));
    assert!(seen[3].body.contains(r#""uris":["spotify:track:t"]"#));
}
