//! End-to-end check of the engine's sign-in flow, without touching the network:
//! start sign-in, receive the URL, then play the browser's part.

use std::time::Duration;

use ember::{
    config::{AppConfig, AppPaths},
    engine::{self, Command, ConnectionState, Event},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc::UnboundedReceiver,
    time::timeout,
};

fn test_config() -> AppConfig {
    let base = std::env::temp_dir().join(format!("ember-test-{}", std::process::id()));
    let paths = AppPaths {
        data_dir: base.join("data"),
        cache_dir: base.join("cache"),
        log_dir: base.join("logs"),
    };
    let mut config = AppConfig::from_lookup(|_| None, paths);
    config.redirect_port = free_port();
    // Stay off Spotify's servers.
    config.speaker = false;
    config
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn next_state(events: &mut UnboundedReceiver<Event>) -> ConnectionState {
    loop {
        let event = timeout(Duration::from_secs(10), events.recv())
            .await
            .expect("engine responded in time")
            .expect("engine is running");
        if let Event::Connection(state) = event {
            return state;
        }
    }
}

async fn browser_get(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn sign_in_can_be_declined_and_cancelled() {
    let config = test_config();
    let port = config.redirect_port;
    let (engine, mut events) = engine::spawn(config);

    assert_eq!(next_state(&mut events).await, ConnectionState::Starting);
    assert_eq!(
        next_state(&mut events).await,
        ConnectionState::SignedOut { message: None }
    );

    // Start sign-in. There is no browser in CI, so the URL is reported instead.
    engine.send(Command::SignIn);
    let ConnectionState::WaitingForBrowser { url, .. } = next_state(&mut events).await else {
        panic!("expected to wait for the browser");
    };
    let url = url::Url::parse(&url).unwrap();
    let state = url
        .query_pairs()
        .find(|(k, _)| k == "state")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert!(
        url.query_pairs()
            .any(|(k, v)| k == "redirect_uri" && v == format!("http://127.0.0.1:{port}/login"))
    );

    // The user presses "Cancel" on Spotify's page.
    let page = browser_get(port, &format!("/login?error=access_denied&state={state}")).await;
    assert!(page.starts_with("HTTP/1.1 400"));
    let ConnectionState::SignedOut {
        message: Some(message),
    } = next_state(&mut events).await
    else {
        panic!("expected a sign-in error");
    };
    assert!(message.contains("cancelled"), "{message}");

    // Start again and cancel from Ember: the port must be released.
    engine.send(Command::SignIn);
    assert!(matches!(
        next_state(&mut events).await,
        ConnectionState::WaitingForBrowser { .. }
    ));
    engine.send(Command::CancelSignIn);
    assert_eq!(
        next_state(&mut events).await,
        ConnectionState::SignedOut { message: None }
    );
    let mut freed = false;
    for _ in 0..20 {
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            freed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(freed, "sign-in port was not released");

    // Shutting down reports Stopped.
    engine.send(Command::Shutdown);
    loop {
        match timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
        {
            Some(Event::Stopped) | None => break,
            Some(_) => {}
        }
    }
}
