# Changelog

## 3.1.0 — 2026-12-30

### Changed

- **Focus is only the lyrics.** The song, the progress bar, the buttons, the
  top and bottom bars and the landscape are gone: just the words on a plain
  background, in a window of any size. All the keys still work, and messages
  (the volume, an error) still show for a moment.

## 3.0.0 — 2026-12-27

### New

- **Songs that move.** The short looping video Spotify has for many songs
  (its "Canvas") plays where the cover was, and stops when you pause. In
  Valley it's as tall as the window. Needs Ghostty, kitty or half blocks, and
  Ember's own Spotify sign-in (`E`, once). `v` turns it off. Spotify doesn't
  offer these videos to other apps officially, so it may stop working one
  day; covers stay then.
- **Playlists, albums and artists open.** `l` is a full-screen library with
  the cover of the chosen list, and `enter` opens it: every song with its
  artist, album and length. Type to filter, play from any song, queue one
  with `tab`, shuffle it all with `ctrl+s`. `a` opens the album of the song
  that's on and `A` its artist. Opened playlists and albums are kept on disk,
  so opening them again needs no request to Spotify.
- **Your listening.** `h` shows your minutes, top songs, top artists and days
  in a row over a week, a month, a year or all time, with a mountain ridge
  that has a peak for every day. It's counted on your computer and stays
  there; `history = false` in `config.toml` turns it off.
- **A home screen that knows you.** The lists you played last are there with a
  number each: `1` plays the first.
- **Jump by the words.** `[` and `]` go from line to line of the lyrics, and
  a click on a line jumps to it.

### Changed

- Search fills the screen, with what you type in huge letters. `enter` on a
  playlist, album or artist opens it now; `tab` plays it.
- Lyrics are kept on disk, so a song you play again has them at once.

## 2.2.0 — 2026-12-25

### New

- **A key for the first song.** `g` (or `home`) in the player goes back to the
  first song of the playlist, album or Liked Songs that's on.
  A song playing on its own starts over. It's in the palette and
  the help too, and `first_song` in `config.toml` gives it another key.
- `home` and `end` jump to the first and last row in every window with a list.
  `ctrl+g` goes to the first one too.

## 2.1.0 — 2026-12-22

### New

- **Lyrics in huge type in Valley.** The line being sung is large enough to
  read across the room, with the line before it above and the next one below,
  and the landscape steps back behind them. Small windows keep the list.
- **Letters that shuffle.** Lines still to come are characters of the
  landscape. As their turn comes their letters change and settle into words,
  in reading order, just before they're sung. After an instrumental break the
  next line appears a few seconds early. Titles do it when the song changes,
  and pop-up headings when they open. It holds still when you pause, and
  Arabic stays joined while it changes.
- **One landscape for every theme.** Flow, Vinyl, Wave, Glass, Cassette,
  Aurora and Focus each have their own still view of the valley, with their
  own sky. Horizon's sun and floor and Wave's bars are drawn in characters
  too, covers hang in a white frame, and the small player for narrow windows
  has the valley behind it.
- **A new Arabic typeface.** Titles and big lyrics are set in Alexandria
  instead of Cairo: rounder, wider open and easier to read.

### Changed

- Words always have clear space around them, so they never run into the
  landscape.
- In every theme the line being sung is white and the lines near it brighter.

## 2.0.0 — 2026-12-21

A new look, in the style of [badiah.dev](https://www.badiah.dev). The colours
still come from the album cover.

### New

- **Valley, the ninth theme and the new default.** Moonlit cliffs drawn in
  text characters, in the album's colours, that you fly through while the
  song plays. If you've picked a theme before, Ember keeps it; press `t` then
  `9` to try Valley. The home and sign-in screens use the same landscape.
- **Huge titles in a real typeface.** Song names, greetings and pop-up
  headings are set in Red Hat Display, and in Cairo for Arabic with joined
  letters. They replace the pixel letters.
- **Lyrics word by word.** The line being sung lights up as it goes. Lyrics
  are timed by line, so the words are spread over it by length. Focus sets
  the current line in huge type.
- **A top bar you can click:** lyrics, up next, search, library, themes,
  help and the device. Clicking the prompt at the bottom opens the command
  palette.

### Changed

- Buttons are dark pills, white when active. Pop-ups have a white frame and a
  prompt line, and lists are ruled with a white selected row.
- Backdrops are richer in the album's colour and text is white. Flow and
  Cassette have a faint texture of characters behind them.
- Round pills and the finest letters are used in terminals that draw those
  shapes themselves (such as Ghostty and kitty); others get square pills and
  slightly coarser letters.
- The home screen's landscape slows to a rest after a minute or two.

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
