# Ember

A fast, friendly desktop Spotify client written in Rust, with an
[Iced](https://iced.rs) interface and [librespot](https://github.com/librespot-org/librespot)
for playback.

**Status: Phase 1.** Sign in with Spotify, play music, and control it
(play/pause, previous/next, volume). The window is intentionally plain;
album art, themes and lyrics arrive in later phases.

| Phase | Scope | State |
|---|---|---|
| 1 | Spotify sign-in, audio playback, basic controls | **done** |
| 2 | Album art, song info, progress bar, seeking | next |
| 3 | Flow theme: carousel, gradient background, colour extraction | |
| 4 | Synced lyrics (LRCLIB, Genius fallback) | |
| 5 | Wave theme: Canvas video, FFT visualiser | |
| 6 | Glass theme, vinyl mode, settings, packaging (.dmg, .rpm, AppImage, Docker) | |

## Requirements

- **Spotify Premium.** librespot can only stream with a Premium account.
- **No developer account needed.** Ember works out of the box. A custom
  client ID is optional, see [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

## Run it (Phase 1)

Until the installers land in Phase 6, Ember is built from source once.

### 1. Install Rust and build tools

**macOS**

```sh
xcode-select --install                                 # compiler and linker
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

**Fedora**

```sh
sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel libxkbcommon-x11
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Open a new terminal afterwards so `cargo` is on your `PATH`. Rust 1.88 or newer is required (`rustup update` if you already have it).

### 2. Build and start

```sh
git clone https://github.com/mhammdalbadiah/Ember.git
cd Ember
cargo run --release
```

The first build downloads and compiles dependencies, which takes a few
minutes. Later starts are instant. The finished app is also at
`target/release/ember`, so you can launch it without cargo.

### 3. Listen

1. Click **Sign in with Spotify**. Your browser opens on Spotify's page.
2. Approve Ember. The browser says you're signed in; switch back to Ember.
3. Press **Play** (or the space bar) to start your Liked Songs, paste a
   Spotify link to a song, album, playlist or artist, or pick **Ember** as the
   device in the Spotify app on your phone.

You stay signed in between launches. **Sign out** forgets the saved login.

Shortcuts: `Space` or the media key toggles play/pause, the media keys or
`Cmd/Ctrl + Left/Right` skip.

## When something goes wrong

Ember shows a message instead of crashing, and retries on its own where it
can (for example when the internet drops). For details, see the log file:

| OS | Log file |
|---|---|
| macOS | `~/Library/Application Support/app.Ember.Ember/logs/ember.log` |
| Linux | `~/.local/share/ember/logs/ember.log` |

Run with `RUST_LOG=ember=debug,librespot=debug cargo run --release` for more detail.

| Message | What to do |
|---|---|
| Port 5588 is in use | Another app is using the sign-in port. Close it and sign in again. |
| Needs Spotify Premium | librespot only streams for Premium accounts. |
| No speakers or headphones | Connect an output device, then press **Retry**. |
| Can't reach Spotify | Check your connection. Ember reconnects automatically. |

## Project layout

```
src/
  main.rs            entry point: logging, panic hook, open the window
  lib.rs             module overview
  config.rs          defaults and platform paths (no config file needed)
  logging.rs         log file + panic logging
  auth/              browser sign-in: OAuth 2.0 authorization code + PKCE
    pkce.rs          verifier/challenge (RFC 7636)
    oauth.rs         consent URL, local redirect listener, token exchange
    error.rs         sign-in errors with friendly messages
  engine/            background playback engine (own Tokio runtime/thread)
    mod.rs           Command/Event API between UI and engine
    runner.rs        event loop: sign-in, connect, reconnect, playback commands
    connection.rs    librespot session + player + Spotify Connect device
    convert.rs       librespot events/metadata -> Ember types
    error.rs         classify connection failures (offline, premium, ...)
    volume.rs        volume <-> percent
  spotify/link.rs    parse Spotify links and URIs
  ui/                Iced app
    mod.rs           App state, messages, update, subscriptions
    state.rs         playback state reducer (optimistic play/pause)
    view.rs          Phase 1 layout
tests/               engine sign-in flow end to end (no network)
assets/              logos (used for the window icon)
mockups/             design reference for later phases
```

### How it stays responsive

The UI thread never does network, audio or disk work. The engine runs on its
own Tokio runtime in a background thread. The UI sends it commands over a
non-blocking channel and receives events as a stream, so `update` and `view`
only touch in-memory state. Play/pause flips on the same frame you press it
and is reconciled when Spotify confirms.

## Development

```sh
cargo test          # unit tests + engine sign-in integration test
cargo clippy --all-targets
cargo fmt
```

Dependencies are always built optimised (see `Cargo.toml`), so `cargo run`
without `--release` plays without stutter too.
