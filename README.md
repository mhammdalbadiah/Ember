# Ember

A fast, friendly desktop Spotify client written in Rust, with an
[Iced](https://iced.rs) interface.

**Status: Phase 1.** Sign in with Spotify, play music, and control it
(play/pause, previous/next, volume, choose the device). The window is
intentionally plain; album art, themes and lyrics arrive in later phases.

### How Ember plays music

Ember is the player window; the **official Spotify app produces the sound**.
Ember controls it through the Spotify Web API, the same way Spotify Connect
works between your phone and a speaker. If the Spotify app isn't running when
you press Play, Ember opens it for you. You can keep Spotify minimised, or play
on your phone or a speaker instead with the device picker.

Why not play audio inside Ember? Since late 2025 Spotify refuses to send the
decryption keys librespot needs to many accounts (in the log you see
`error audio key 0 1`, [librespot #1649](https://github.com/librespot-org/librespot/issues/1649)),
so built-in playback only works for some older accounts. The librespot player
is still in the code, off by default; see [Built-in player](#built-in-player-optional).

| Phase | Scope | State |
|---|---|---|
| 1 | Spotify sign-in, audio playback, basic controls | **done** |
| 2 | Album art, song info, progress bar, seeking | next |
| 3 | Flow theme: carousel, gradient background, colour extraction | |
| 4 | Synced lyrics (LRCLIB, Genius fallback) | |
| 5 | Wave theme: Canvas video, FFT visualiser | |
| 6 | Glass theme, vinyl mode, settings, packaging (.dmg, .rpm, AppImage, Docker) | |

## Requirements

- **Spotify Premium.** Spotify only allows playback control for Premium accounts.
- **The Spotify app** on this computer (or on any device signed in to your account).
  - macOS: <https://www.spotify.com/download/>
  - Fedora: `flatpak install flathub com.spotify.Client`
- **Recommended: your own Spotify client ID.** Ember works without one, but
  then it shares a client ID with other apps and Spotify may slow it down.
  It takes two minutes, see [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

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
sudo dnf install gcc pkgconf-pkg-config libxkbcommon-x11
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

1. Optional but recommended: click **Use my own client ID** and paste yours
   (see [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md)).
2. Click **Sign in with Spotify**. Your browser opens on Spotify's page.
3. Approve Ember. The browser says you're signed in; switch back to Ember.
4. Press **Play** (or the space bar) to resume what you last played, or
   **Liked Songs** to start those. It plays in the Spotify app, which Ember
   opens if needed. Paste a Spotify link to play a song, album, playlist or
   artist. Use **Playing on**
   to move playback to another device.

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
| Needs Spotify Premium | Spotify only allows playback control for Premium accounts. |
| Couldn't find the Spotify app | Install or open Spotify (and sign in to it), then press Play again. |
| Spotify asked Ember to slow down | The shared client ID is busy. Add your own client ID. |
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
  engine/            background engine (own Tokio runtime/thread)
    mod.rs           Command/Event API between UI and engine; picks a backend
    volume.rs        volume <-> percent
    web/             default backend: control the Spotify app via the Web API
      runner.rs      event loop: sign-in, polling, device choice, commands
      api.rs         typed Web API client, token refresh, error mapping
      model.rs       response types, device choice
      token.rs       saved tokens (token.json) and refresh timing
    librespot/       optional built-in player (feature `librespot-backend`)
  spotify/link.rs    parse Spotify links and URIs
  ui/                Iced app
    mod.rs           App state, messages, update, subscriptions
    state.rs         playback state reducer (optimistic play/pause)
    view.rs          Phase 1 layout
tests/               sign-in flow end to end; Web API client against a fake server
assets/              logos (used for the window icon)
mockups/             design reference for later phases
```

### How it stays responsive

The UI thread never does network, audio or disk work. The engine runs on its
own Tokio runtime in a background thread. The UI sends it commands over a
non-blocking channel and receives events as a stream, so `update` and `view`
only touch in-memory state. Every Web API request runs in its own task, so a
slow request never delays the next button press. Play/pause and volume change
on the same frame you press them and are reconciled when Spotify confirms;
player state is polled every second while playing.

## Built-in player (optional)

To try playing audio inside Ember with librespot (works only for accounts
Spotify still serves keys to; needs `alsa-lib-devel` on Fedora):

```sh
EMBER_BACKEND=librespot cargo run --release --features librespot-backend
```

## Development

```sh
cargo test          # unit tests + engine sign-in integration test
cargo clippy --all-targets
cargo fmt
```

Dependencies are always built optimised (see `Cargo.toml`).
