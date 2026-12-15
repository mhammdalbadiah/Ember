# Changelog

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
