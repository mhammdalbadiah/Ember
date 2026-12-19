# Changelog

## 1.1.0 — 2026-12-19

### New

- **Ready-made downloads.** Every release now comes with Ember already
  built for Apple Silicon and Intel Macs, Linux (x86-64 and ARM) and
  Windows, plus a one-line installer for each (`curl … | sh` on macOS and
  Linux, `irm … | iex` in PowerShell). No Rust, no build tools, no 20-minute
  wait. Building from source still works as before.
- **Media keys and the desktop's player widget.** On Linux Ember is an MPRIS
  player: the song, cover and time show in GNOME's and KDE's media widget,
  `playerctl` works, and the keyboard's media keys control Ember in the
  background. Shuffle, repeat, volume and seeking work from the widget too.
  When the Spotify app on the same computer is what plays, Ember leaves the
  widget to it, so the song isn't shown twice. On macOS the song is in
  Control Center's Now Playing and on the lock screen, and the media keys
  (and AirPods) reach Ember.
- **`config.toml`.** An optional settings file for the theme Ember opens
  with, your own keys for every player action (one key or several, with
  ctrl, alt or shift), turning media controls off and Last.fm. `ember
  config` makes a commented one and shows where it is; `--edit` opens it.
  A mistake never stops Ember: the line is skipped and the player and
  `ember doctor` say what's wrong and on which line. The help screen and
  the palette show your keys.
- **Last.fm scrobbling.** With your own Last.fm API account in
  `config.toml` and a one-time `ember lastfm login`, Ember shows the song as
  now playing on your profile and scrobbles it once you've heard half of it
  or four minutes, the way Last.fm counts. Paused time and skipping ahead
  don't count; repeat-one counts each play. Scrobbles made offline wait in a
  file and go out later. Off by default.
- `ember doctor` checks `config.toml`, the media keys and Last.fm too.

## 1.0.2 — 2026-12-15

### Fixed

- Shortcuts work with the Arabic keyboard layout active, with no need to
  switch to English: each key does what it does on a US layout (`م` is `l`,
  `ن` is `k`). Text typed into search and other fields stays as typed.

## 1.0.1 — 2026-12-14

### Fixed

- Ember no longer crashes when Spotify reports nothing playing and an empty
  queue ("removal index (is 0) should be < len (is 0)").
- If Ember ever does crash, the terminal is put back fully (mouse and paste
  modes too) and a short message says where the log with the details is,
  instead of Rust's raw panic text.

## 1.0.0 — 2026-12-09

Ember's first stable release.

### New

- **Command palette.** Press `:` or `ctrl+k` and type a few letters to find
  anything Ember does: every key, every theme, sign-out, the sleep timer.
  It matches the starts of words ("sl" finds the sleep timer, "liked" plays Liked Songs), shows each
  action's key beside it, and `enter` runs it.
- **Horizon theme.** A striped sun in the album's two colours sits on the
  horizon behind the cover, and a neon grid floor rolls towards you on the
  song's clock. The floor is drawn in half rows so the lines stay thin, and
  the grid dims under the song's details so they always read.
- **New help screen.** `?` shows every key on one page, grouped into
  Playback, Music, Look and Ember, in two columns when there's room. It's
  built from the same list as the palette, so the two never disagree.
- **What's new.** After updating, Ember shows what changed once, with a
  light sweeping across "Ember 1.0".
- **`ember doctor`.** Checks the sign-in, Spotify (one request, so it's
  safe while rate-limited), how covers will be drawn, Ember's own speaker,
  Wave's bars and Discord, and says how to fix what's wrong.

### Stability

- New tests draw every theme and every new pop-up at every size from
  160×48 down to 10×3, and drive the palette and the what's-new screen
  from the keyboard.

## Before 1.0

- **0.11** Discord status with Ember's own app and the teal coal logo.
- **0.10** Sharper covers on every OS: sixel in Windows Terminal and
  Konsole, original-size art, Lanczos resizing.
- **0.9** Bold redesign: cover-colour backdrops, big pixel titles, a
  second album tone, pill controls.
- **0.8** Smoothness: frame pacing, seek glide, spin-up and coast-down,
  cross-fading pop-ups.
- **0.7** Windows support with parity: WASAPI loopback bars, Windows
  Terminal covers.
- **0.6** Ember's own Spotify Connect speaker, with the Spotify app as a
  fallback; honest rate-limit waits.
- **0.5** Cassette, Aurora and Focus themes; Vinyl keeps turning between
  songs.
- **0.4** Synchronized frames, like songs, sleep timer, mouse controls,
  compact player, cava-style Wave bars.
- **0.1–0.3** The terminal player: sign-in, playback through the Web API,
  album art, synced and right-to-left lyrics, Flow, Vinyl, Wave and Glass.
