<div align="center">

<img src="assets/logo-teal/png/coal-128.png" width="96" alt="Ember logo: a teal glowing coal">

# Ember

**A fast, beautiful Spotify player for your terminal.**

Songs that move · playlists that fill the screen · lyrics that light up word by word · nine themes · written in Rust

[![CI](https://github.com/mhammdalbadiah/Ember/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mhammdalbadiah/Ember/actions/workflows/ci.yml?query=branch%3Amain)
![Version 3.1.0](https://img.shields.io/badge/version-3.1.0-00CED1)
![Fedora, macOS, Windows](https://img.shields.io/badge/runs%20on-Fedora%20·%20macOS%20·%20Windows-555)
![Rust](https://img.shields.io/badge/made%20with-Rust-B7410E?logo=rust)
![License: MIT](https://img.shields.io/badge/license-MIT-555)

[Install](#install-step-by-step) · [First start](#first-start-connect-ember-to-spotify) · [Keys](#use) · [Themes](#themes) · [Discord](#show-what-you-play-on-discord) · [Troubleshooting](#troubleshooting) · [What's new](CHANGELOG.md)

<br>

<img src="docs/v3/video.webp" alt="Ember 3.0 playing a song: its short looping video in a tall white frame on the right, a sailing boat on blue waves, while the lyrics light up in huge type over a landscape drawn in characters">

<sub><i>The short video Spotify has for a song, looping while it plays. Everything else is drawn in characters, in the album's own colours.</i></sub>

<br><br>

<img src="docs/v2/colours.jpg" alt="The same theme with four songs: blue, orange, purple and gold, each taken from the album cover">

<sub><i>Same theme, four songs. The colours always come from the cover.</i></sub>

</div>

<br>

> [!NOTE]
> **Ember 3.0 is here:** songs play their short looping videos, playlists,
> albums and artists open in full-screen pages, and "Your listening" shows your
> minutes as a mountain ridge. See [what's new](CHANGELOG.md).

## Highlights

| | |
|---|---|
| 🎞️ **Songs that move** | The short looping video Spotify has for many songs plays where the cover was, and stops when you pause. See [Song videos](#song-videos). |
| 📚 **Full-screen pages** | Open any playlist, album or artist, filter it as you type and play from any song in it. The song that's on stays along the bottom. |
| ⛰️ **Your listening** | Press `h`: your minutes, top songs, top artists and days in a row, over a ridge with a peak for every day. Kept on your computer only. See [Your listening](#your-listening). |
| 🖼️ **Album art in the terminal** | Real pixels in kitty, WezTerm, Ghostty, foot, Konsole, iTerm2 and Windows Terminal (kitty, sixel or iTerm2 protocols); crisp half blocks everywhere else. |
| 🎨 **Colours that follow the music** | The accent is taken from the cover (k-means clustering) and glides to the next one over a second and a half while the cover cross-fades. The landscape, the lists and the buttons all follow it. Grey covers keep Ember's teal (`#00CED1`). |
| 🅰️ **Huge titles** | Song names, greetings and pop-up headings are set in a real typeface, drawn with block characters. Arabic too, with joined letters. |
| 🔀 **Letters that shuffle** | Lines still to come are characters of the landscape. Their letters change, then settle into words just before they're sung. Titles do the same when the song changes. Works in Arabic, right to left. |
| 🎤 **Lyrics word by word** | From [LRCLIB](https://lrclib.net). The line being sung lights up as it goes, and the lines around it fade out. (LRCLIB times whole lines; Ember spreads the words across each one, so they're close, not exact.) Plain lyrics scroll with the song. |
| 🌍 **Arabic, Persian and Hebrew** | Lyrics read right to left with joined letters, even in terminals that don't do this themselves (Ghostty, kitty). |
| 🪄 **Nine themes** | Valley, Flow, Vinyl, Wave, Glass, Cassette, Aurora, Focus and Horizon, each with its own layout. Press `t`. See [Themes](#themes). |
| ⌨️ **Command palette** | Press `:` (or `ctrl+k`) and type a few letters: "vin" for Vinyl, "sleep" for the timer, "like", "next". Every action is one search away, with its key beside it. |
| ⚡ **Instant skips** | The next song (and its cover, colour and lyrics) is loaded ahead of time, so `n` and `p` change the screen the moment you press them. |
| 🧈 **Smooth** | Every frame is one synchronized update, so nothing tears. Lyrics glide, toasts fade, and in the still themes nothing is drawn between changes, so Ember uses next to no CPU while a song plays. |
| ♥ **Like, sleep timer, mouse** | `f` adds the song to Liked Songs, `z` pauses after 15 to 90 minutes or at the end of the song, and the top bar, buttons, heart and volume bar are clickable. Drag the progress bar to scrub. |
| 🔎 **Search, queue, devices** | Songs, artists, albums and playlists as you type, all from the keyboard. |
| 🪟 **Fits any pane** | In a small window (a tmux split, a corner of the screen) Ember shows a compact player: the song, the heart and the bar. |
| 🎮 **Discord status** | Your profile shows *Listening to Ember* with the song and cover. See [Discord](#show-what-you-play-on-discord). |
| 🎛️ **Media keys** | The song in GNOME/KDE's media widget (MPRIS) and macOS Now Playing; play/pause, next and previous keys work in the background. See [Media keys](#media-keys-and-your-desktops-player-widget). |
| ⚙️ **Your keys, your theme** | An optional `config.toml` sets the theme Ember opens with and moves any key. See [Settings](#settings-configtoml). |
| 📻 **Last.fm** | Scrobbles what you play with your own API account (off until you set it up). See [Last.fm](#scrobble-to-lastfm). |
| 📦 **Ready-made downloads** | One line installs Ember on macOS, Linux and Windows, no building. See [Quick install](#quick-install-ready-made-download). |
| 🧰 **Scriptable** | `ember next`, `ember play daft punk`, `ember status --json` and friends work without opening the player. |

<details>
<summary><b>More screenshots</b>: a playlist, your listening, library, home, Focus, Vinyl</summary>

<br>

![An opened playlist: its name in huge type, the songs with artist, album and length, and its cover in a white frame](docs/v3/list.jpg)

![Your listening: 24 hours in huge type, top songs and artists, and a ridge with a peak for every day](docs/v3/listening.jpg)

![The library: every playlist, with the cover of the chosen one](docs/v3/library.jpg)

![The home screen: a greeting in huge type, the playlists played last and the ways to start](docs/v3/home.jpg)

![Arabic lyrics in Valley beside the song's video](docs/v3/arabic.jpg)

![Focus: only the lyrics, the line being sung in huge white type](docs/v2/focus.jpg)

![Focus with Arabic lyrics: right to left, with joined letters](docs/v2/arabic.jpg)

![Letters shuffling into place just before the line is sung](docs/v2/shuffle.jpg)

![Vinyl: the album on a turning record](docs/v2/vinyl.jpg)

![The command palette, opened from the prompt at the bottom](docs/v2/palette.jpg)

<sub><i>The songs, lyrics and covers in these pictures are made up.</i></sub>

</details>

## How Ember plays music

> **Short version:** Ember tries to play music itself. Spotify blocks that
> for many newer accounts, and then Ember quietly uses the official Spotify
> app instead. Either way you control everything from Ember.

After you sign in, Ember registers itself as a Spotify Connect device called
*Ember* (built with [librespot](https://github.com/librespot-org/librespot))
and asks Spotify for the keys of a few songs. If Spotify sends them, Ember
plays the music itself, with no Spotify app needed.

If Spotify refuses (since late 2025 it does for many accounts, mostly newer
ones: [librespot #1649](https://github.com/librespot-org/librespot/issues/1649)),
Ember says so once and **falls back to the Spotify app**. It controls the
app through the Spotify Web API and starts it when needed: hidden in the
background on macOS, minimized on Windows. The refusal comes from Spotify's
servers; nothing on your computer can change it. Ember checks again on every
start, so if Spotify lifts the block, built-in playback just starts working.

If you use your own client ID (recommended, see below), Ember's built-in
player needs one extra Spotify sign-in of its own: press `E` in the player
and approve in the browser. It's needed only once.

Press `d` to move playback to your phone, a speaker, the Spotify app or
Ember. To never play through Ember itself, start it with `ember --app` (or
set `EMBER_SPEAKER=off`).

## Quick install (ready-made download)

The fastest way: one line downloads Ember, ready to run, into
`~/.cargo/bin` (on Windows `%USERPROFILE%\.cargo\bin`) and adds it to your
`PATH`. Nothing to build, about 20 MB, under a minute. You still need
**Spotify Premium**.

**macOS and Fedora** (zsh, bash, fish and Nushell alike):

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/mhammdalbadiah/Ember/releases/latest/download/ember-installer.sh | sh
```

**Windows** (PowerShell, in Terminal):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/mhammdalbadiah/Ember/releases/latest/download/ember-installer.ps1 | iex"
```

Then open a new terminal window and run `ember`. Get the Spotify app too
(Step 5 for [Windows](#windows), [macOS](#macos) or [Fedora](#fedora)
below), since Ember uses it to play music on many accounts.

- Builds are made for Apple Silicon and Intel Macs, Linux on x86-64 and
  ARM (glibc 2.35 or newer: Fedora 36+, Ubuntu 22.04+) and 64-bit Windows.
  They're also on the [Releases page](https://github.com/mhammdalbadiah/Ember/releases)
  as plain archives, with checksums.
- Running the same line again updates Ember.
- On Nushell, `~/.cargo/bin` may not be on your `PATH` yet; see the
  Nushell note under [macOS](#macos) or [Fedora](#fedora).
- Prefer to build it yourself, or want the newest code before a release?
  Follow the steps below.

## Install (step by step)

This builds Ember from its code on your computer. New to the terminal? No problem. You'll copy a few lines into a terminal
window and press Enter. It takes about 15 to 30 minutes, mostly waiting
while things download. You only do this once.

**Before you start, you need:**

- **Spotify Premium.** Spotify only lets apps like Ember control music for
  Premium accounts.
- **An internet connection** and about 5 GB of free disk space (the build
  tools are big).
- **Your computer's password**, in case your system asks for it.

**How it works:** a *terminal* is a window where you type commands instead
of clicking. Each grey box below is one step. Click the copy button in the
top-right corner of the box (or select the text and copy it), paste it into
the terminal, and press **Enter**. Then wait until the terminal is ready
for typing again before you do the next step.

| | Paste in the terminal | Stop a command |
|---|---|---|
| Windows | `Ctrl` + `V` (or right-click) | `Ctrl` + `C` |
| macOS | `Cmd` + `V` | `Ctrl` + `C` |
| Fedora | `Ctrl` + `Shift` + `V` | `Ctrl` + `C` |

Pick your system: [Windows](#windows) · [macOS](#macos) · [Fedora](#fedora)

### Windows

For Windows 10 and 11.

**Step 1. Open the terminal.** Click **Start**, type `Terminal`, and click
**Terminal** (on Windows 10 it may be called **Windows PowerShell**). Don't
choose "Run as administrator"; a normal window is what you want.

**Step 2. Install the tools Ember needs.** This installs Microsoft's build
tools (Rust needs them to build programs), Rust (the language Ember is
written in) and the Spotify app. Paste all four lines at once:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
winget install --id Spotify.Spotify -e --accept-source-agreements --accept-package-agreements
winget install --id Microsoft.WindowsTerminal -e --accept-source-agreements --accept-package-agreements
```

- The first line is the slow one: **5 to 20 minutes**, with little to see.
  Let it finish.
- If Windows asks *"Do you want to allow this app to make changes to your
  device?"*, click **Yes**.
- If a line says the app is **already installed**, that's fine.
- If it says `winget` is not recognized, see [Install problems](#install-problems).

**Step 3. Close the terminal and open it again** (as in Step 1). This lets
it find the tools you just installed. If Step 2 installed Windows Terminal
on Windows 10, open **Terminal** from Start from now on.

**Step 4. Build and install Ember.** This downloads Ember's code and builds
it on your computer. It takes **5 to 15 minutes** and prints a lot of
lines; that's normal.

```powershell
rustup default stable
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
```

✅ **It worked** when the last lines say **`Installed package ember`**
(followed by the version). Any red `error:` at the end means it didn't; see
[Install problems](#install-problems).

**Step 5. Open the Spotify app once** from the Start menu and log in. Ember
uses it to play music on many accounts (see [How Ember plays music](#how-ember-plays-music)).

**Step 6. Start Ember:**

```powershell
ember
```

Now go to [First start: connect Ember to Spotify](#first-start-connect-ember-to-spotify).
From now on, open Terminal and type `ember` whenever you want to use it.

### macOS

**Step 1. Open the terminal.** Press `Cmd` + `Space`, type `Terminal`, press
**Enter**.

**Step 2. Install Apple's developer tools.** Rust needs them to build
programs.

```sh
xcode-select --install
```

A window pops up: click **Install**, accept, and wait until it says the
software was installed (**5 to 15 minutes**). If the terminal instead says
*"command line tools are already installed"*, that's fine; go on.

**Step 3. Install Rust** (the language Ember is written in):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

✅ It worked when you see **"Rust is installed now. Great!"**

**Step 4. Build and install Ember.** It takes **5 to 15 minutes** and
prints a lot of lines; that's normal.

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
```

✅ **It worked** when the last lines say **`Installed package ember`**.

**Step 5. Get the Spotify app** from <https://www.spotify.com/download/>,
open it once and log in. Ember uses it to play music on many accounts.

**Step 6. Start Ember:**

```sh
ember
```

Now go to [First start: connect Ember to Spotify](#first-start-connect-ember-to-spotify).
From now on, open Terminal and type `ember` whenever you want to use it.

<details>
<summary>Using Nushell instead of the Mac's normal shell (zsh)?</summary>

Steps 2, 3 (the `curl` line), 4 and 6 work as they are. Instead of the
`source` line, run this once so Nushell finds `cargo` and `ember`:

```nu
"\n$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))\n" | save --append $nu.env-path
$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))
```

</details>

### Fedora

**Step 1. Open the terminal.** Press the `Super` key (the Windows key),
type `Terminal`, press **Enter**.

**Step 2. Install the tools Ember needs.** This installs a C compiler, Git
and the sound library Ember plays music through.

```sh
sudo dnf install -y gcc git pkgconf-pkg-config alsa-lib-devel
```

It asks for **your password**. While you type it, nothing appears on the
screen; that's normal. Type it and press **Enter**.

**Step 3. Install Rust** (the language Ember is written in):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

✅ It worked when you see **"Rust is installed now. Great!"**

**Step 4. Build and install Ember.** It takes **5 to 15 minutes** and
prints a lot of lines; that's normal.

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
```

✅ **It worked** when the last lines say **`Installed package ember`**.

**Step 5. Install the Spotify app**, then open it once from your apps and
log in. Ember uses it to play music on many accounts.

```sh
flatpak install -y flathub com.spotify.Client
```

**Step 6. Start Ember:**

```sh
ember
```

Now go to [First start: connect Ember to Spotify](#first-start-connect-ember-to-spotify).
From now on, open Terminal and type `ember` whenever you want to use it.

<details>
<summary>Using fish or Nushell instead of Fedora's normal shell (bash)?</summary>

Steps 2, 3 (the `curl` line), 4, 5 and 6 work as they are. Instead of the
`source` line, run this once so your shell finds `cargo` and `ember`:

```fish
# fish
fish_add_path ~/.cargo/bin
```

```nu
# Nushell
"\n$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))\n" | save --append $nu.env-path
$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))
```

</details>

### Install problems

| What you see | What to do |
|---|---|
| `ember` or `cargo` *is not recognized* / *command not found* | Close the terminal and open a new one, then try again. On Fedora or macOS, also run `source "$HOME/.cargo/env"`. |
| Windows: `winget` *is not recognized* | Open the **Microsoft Store**, search for **App Installer**, click **Update** (or **Get**), then go back to Step 1. |
| Windows: `linker 'link.exe' not found` | The build tools didn't finish installing. Run the first line of Step 2 again, wait until it's done, open a new terminal, and repeat Step 4. |
| Fedora: an error mentioning `alsa` or `pkg-config` | Run Step 2 again, then Step 4. |
| macOS: `xcrun: error: invalid active developer path` | Run Step 2 again (`xcode-select --install`), then Step 4. |
| `failed to fetch` or `network` errors | Check your internet connection and run the same step again. |
| Something else went wrong in Step 4 | Run Step 4 again; it continues where it stopped. If it still fails, [open an issue](https://github.com/mhammdalbadiah/Ember/issues) and paste the last 20 lines. |

## First start: connect Ember to Spotify

Spotify asks every app to have its own "client ID", a kind of name tag. You
make a free one for yourself, **once**, in about two minutes. Ember shows
these same steps on its first screen.

1. In Ember, press `o`. Your browser opens the Spotify developer dashboard.
   Log in with your normal Spotify account (accept the developer terms if
   asked).
2. Click **Create app** and fill in:
   - **App name:** `Ember`
   - **App description:** `My music player` (anything works)
   - **Redirect URI:** go back to Ember, press `c` to copy it, paste it into
     this box and click **Add**. It must be exactly
     `http://127.0.0.1:5588/login`.
   - Tick **Web API**, tick that you agree to the terms, and click **Save**.
3. On your new app's page, click **Settings** and copy the **Client ID**
   (a long mix of letters and numbers).
4. Go back to Ember, press `i`, paste the Client ID (`Ctrl` + `V` on
   Windows, `Cmd` + `V` on macOS, `Ctrl` + `Shift` + `V` on Fedora) and press
   **Enter**.
5. Press **Enter** to sign in. Your browser opens Spotify's page: click
   **Agree**, then come back to the terminal.

That's it. Ember remembers you, so next time `ember` goes straight to your
music. Press `?` in Ember to see all the keys.

If Ember later says Spotify **refused this account**, open your app on the
dashboard, go to **User Management**, add the email of your Spotify account,
and press `r` in Ember.

There's no client secret and Ember never sees your password. More details:
[docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md). (Advanced: you can also set
the ID with the `EMBER_SPOTIFY_CLIENT_ID` environment variable.)

## Update

Installed with the [quick install](#quick-install-ready-made-download)? Run
that line again. Built it yourself? Run the same command as in Step 4
(works on every system):

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
ember --version
```

The second line shows the version you now have (Ember's welcome screen
shows it in the top-right corner too). Your sign-in, client ID and theme
are kept.

## Good to know on Windows

- **Album covers** are drawn with real pixels (sixel) in Windows Terminal
  1.22 or newer (check in Terminal's Settings, About). If yours is older and
  covers show as garbled text, update Windows Terminal or start Ember with
  `ember --images blocks`. The old console window draws coloured blocks.
- **To play a Spotify link,** press `o` first, then paste it. (Windows sends
  a paste as typed keys, so pasting straight into the player would press
  its shortcuts.)
- **Wave's bars** move with the real music, like on Linux.
- **Signing in** only uses your own computer (`127.0.0.1`), so Windows
  Firewall doesn't ask about it.

## Use

| Key | Does |
|---|---|
| `space` | play / pause |
| `n` / `p` | next / previous |
| `g` or `home` | first song: plays the playlist or album that's on from its first song |
| `←` `→` | seek 5 s (`shift`: 15 s); click the bar to jump |
| `0`–`9` | jump to 0–90 % of the song |
| `+` `-` | volume (or scroll the mouse wheel); `m` mutes |
| `f` | like / unlike the song (♥ next to "now playing") |
| `z` | sleep timer: 15, 30, 45, 60, 90 minutes, end of song, off |
| `s` / `r` | shuffle / repeat (off, all, one) |
| `[` / `]` | lyrics: back to the line before / on to the next one (or click a line) |
| `/` | search; `enter` plays a song or opens a list, `tab` adds a song to the queue |
| `l` / `L` | your library / play Liked Songs |
| `a` / `A` | open the album / the artist of the song that's on |
| `h` | your listening |
| `v` | song videos on / off |
| `o` | open a Spotify link (or just paste one) |
| `d` | choose the device |
| `tab` | switch between lyrics and up next |
| `t` | theme: `↑` `↓` previews, `enter` keeps it, `esc` cancels |
| `home` / `end` | in a window: jump to the first / last row (`ctrl+g` also goes to the first) |
| mouse | click the top bar, buttons, ♥, volume bar or the prompt at the bottom; drag the progress bar |
| on a page | type to filter, `enter` plays from that song, `tab` queues it, `ctrl+s` shuffles the list, `ctrl+r` loads it again, `esc` or `←` goes back |
| `1`–`5` | on the home screen: play one of the last lists |
| `:` or `ctrl+k` | command palette: type to find any action, `enter` runs it |
| `?` | all keys, grouped |
| `q` | quit (the music keeps playing in Spotify) |

Options: `ember --transparent` keeps your terminal's background,
`--no-covers` hides album art, `--no-mouse` keeps normal text selection,
`--theme vinyl` picks a theme for one run, and `--bidi off` leaves
right-to-left text to the terminal (Konsole is detected automatically).

## Song videos

Spotify has a short looping video, a "Canvas", for many songs. Ember plays it
where the cover was: as tall as the window in Valley, and in Flow, Wave,
Glass, Aurora and Horizon too. It follows the song, so it stops when you
pause. `v` turns videos off and on.

- **Where:** Ghostty and kitty show them sharp, and terminals with half
  blocks show them coarser. In WezTerm, iTerm2, foot, Konsole and Windows
  Terminal the cover stays, because those would have to be sent every picture
  again on every turn of the loop.
- **Sign-in:** the videos need Ember's own Spotify sign-in, the same one as its
  built-in player. If you haven't done it, Ember tells you once: press `E`
  and approve in the browser. They work even when Spotify doesn't let
  Ember play the music itself.
- **Not every song has one**, and then the cover stays.
- **Spotify doesn't offer these videos to other apps officially.** Ember asks
  for them the way Spotify's own apps do, so Spotify can close that door at
  any time. If it does, you see covers again and nothing else changes.
- They're the short loops only. Full music videos are copy-protected and only
  play in Spotify's own apps.

The last 40 videos are kept in Ember's cache folder, so a song you play often
doesn't download its video again.

## Your listening

Press `h` for the minutes you listened, your top songs and artists, and how
many days in a row, over the last 7 days, 30 days, year or all time (`←` `→`).
The ridge along the bottom has a peak for every day.

Ember counts a song once you've heard 30 seconds of it (or half, if it's
shorter), whatever device it plays on, while Ember is open. The first time
you open the page it starts with the last songs Spotify remembers.

The history is one plain file on your computer, `history.jsonl`, next to
Ember's sign-in. It's never sent anywhere. Delete the file to start over, or
set `history = false` in `config.toml` to stop counting.

## Themes

![All nine themes with the same song: Valley, Flow, Vinyl, Wave, Glass, Cassette, Aurora, Focus and Horizon](docs/v2/themes.jpg)

Press `t`, move with `↑` `↓` (or `1`–`9`) to preview, `enter` to keep the
theme or `esc` to go back. Ember remembers your choice. The colours always
come from the album art, whichever theme you pick.

<img src="docs/vinyl.png" width="240" align="right" alt="The record in Vinyl, at full resolution">

**Valley** is the theme Ember starts with (your own pick is kept if you
already have one). Cliffs, a moon and stars are drawn in plain text
characters, and you fly slowly through them while the song plays; pause and
it glides to a stop. The cover hangs in a white frame, the title is as big
as fits, and the line being sung is set in huge type on the left, with the
next line under it. The lines after that are still characters; they turn into
words as their turn comes. It redraws the whole window 12
times a second, about 8 % of one CPU core in a 150×46 window here. Flow and Glass
are lighter: the same valley holds still behind them.

**Vinyl** in Ghostty and kitty is drawn at your screen's own resolution
(sharp on Retina), and the label turns at 24 frames a second, one slow turn
every 8 seconds. It follows the song, so it stops when you pause. The record
is sent to the terminal during its first turn (about 25 MB, compressed);
after that each frame is only a few kilobytes. The next song's record is
made ahead of time, and the old one keeps turning until the new one is
ready, so changing songs never drops back to a flat cover.

**Cassette** draws a tape with the song on its label. The reels are fine
braille dots, so they're smooth in every terminal: tape winds from the
left reel to the right one over the song, and the emptier reel turns
faster, as on a real deck.

**Aurora** moves on the song's clock: the curtains drift while it plays
and hold still when you pause.

**Horizon** is a sunset: a sun in the album's two colours
sits on the horizon behind the cover, its lower half cut by drifting
stripes, and a neon grid floor rolls towards you on the song's clock (it
stops when you pause and jumps when you seek). The song sits on the floor
and the lyrics run down the right. All of it is drawn in
characters.

**Focus** is only the lyrics: the line being sung in huge type in the middle
and the lines around it small and dim, on a plain background. No song, no
progress bar, no buttons. Every key still works (`t` for another theme, `?`
for help).

**Wave**'s bars move like [cava](https://github.com/karlstav/cava): they
jump up fast, fall back with gravity, and sink slowly to rest when you
pause. On Linux and Windows Ember listens to what your computer is playing
(on Linux the default output's monitor, through `parec` or `pw-record`,
both part of Fedora's PipeWire; on Windows a WASAPI loopback of the default
output) and the bars show the real spectrum. Nothing is recorded or sent
anywhere. When Ember can't hear the song (macOS, or Spotify playing on
another device) the bars follow a lively pattern on a steady beat instead. `--bars pattern` always uses the pattern.

## Show what you play on Discord

While Ember plays, your Discord profile shows **Listening to Ember** with
the song, the artist, the album cover (Ember's logo sits in its corner) and
a time bar. Friends get a **Play on Spotify** button. It's on by default and
needs no setup: keep the Discord desktop app open and play something.

Ember talks to the Discord app on your computer directly, so this uses no
Spotify requests. When Discord isn't open, Ember simply carries on and
connects once it is (within 20 seconds).

| | |
|---|---|
| `ember discord` | is it on? |
| `ember discord off` | stop showing songs; `ember discord on` brings them back |
| `ember discord <id>` | use your own Discord application (its name and icon) instead of Ember's |
| `ember --no-discord` | don't show songs for this run only |
| `EMBER_DISCORD` | `off` or an application ID; wins over the saved setting |

Good to know, per system:

- **Fedora**: works with the Discord RPM, the Flatpak (`com.discordapp.Discord`)
  and the Snap. Vesktop works once its Rich Presence (arRPC) setting is on.
- **macOS**: works with the Discord app from discord.com.
- **Windows**: works with the Discord app, including Discord PTB and Canary.
- In Discord, **User Settings → Activity Privacy → Share your detected
  activities with others** must be on, or only you see the status.
- If Spotify is also linked to your Discord account (**User Settings →
  Connections → Spotify**, "Display Spotify as your status"), Discord may
  show the song twice: once from Spotify and once from Ember. Turn that
  switch off to see only Ember's.
- Pausing clears the status, like Spotify's own. A web-browser Discord
  can't be reached by any app, so use the desktop app.

## Settings (config.toml)

Ember needs no settings file, but one lets you pick the theme it opens
with and change its keys. Make it with:

```sh
ember config          # makes it (every line commented out) and shows where it is
ember config --edit   # opens it in $VISUAL / $EDITOR
```

It lives in `~/.config/ember/config.toml` on Fedora and macOS and in
`%APPDATA%\Ember\config.toml` on Windows (`EMBER_CONFIG` points elsewhere).
Changes apply the next time Ember opens. For example:

```toml
theme = "vinyl"            # the theme Ember opens with

[keys]
next     = "j"             # one key...
previous = ["k", "left"]   # ...or several
volume_up   = "ctrl+up"
volume_down = "ctrl+down"
```

- Keys: a letter (`"j"`, or `"J"` for shift+j), `space`, `tab`, `enter`,
  `esc`, `backspace`, arrows (`left`, `right`, `up`, `down`), `home`, `end`,
  `pageup`, `pagedown`, `f1` to `f12`, with `ctrl+`, `alt+` or `shift+` in
  front. Every action's name is in the file `ember config` makes.
- A key you move stops doing its old job unless another action takes it.
  The help screen (`?`) and the palette show your keys.
- A mistake never stops Ember: the bad line is skipped, the player shows
  what was wrong, and `ember doctor` lists it with the line number.
- `--theme` on the command line still wins for one run.

## Media keys and your desktop's player widget

While Ember plays, the song shows in your system's media controls, and the
play/pause, next and previous keys (keyboard, headphones, AirPods) work
even when the terminal is in the background.

- **Fedora / Linux**: Ember is an MPRIS player, so the song is in GNOME's
  and KDE's media widget and `playerctl play-pause` controls it. When the
  Spotify app on this computer is what plays, it's already in the widget,
  so Ember stays out of it rather than show the song twice.
- **macOS**: the song, cover and time are in Control Center's Now Playing
  and on the lock screen, and the media keys reach Ember.
- **Windows**: not yet. When the Spotify app plays, it handles the keys.

Turn it off with `media_controls = false` in `config.toml`.

## Scrobble to Last.fm

Ember can add what you play to your Last.fm profile. It's off until you set
it up, and it uses your own Last.fm API account, so nobody else's limits
apply:

1. Make an API account at <https://www.last.fm/api/account/create> (any
   name, such as "Ember"; leave the callback URL empty).
2. Put its key and secret in `config.toml` (`ember config --edit`):

   ```toml
   [lastfm]
   api_key    = "your API key"
   api_secret = "your shared secret"
   ```

3. Run `ember lastfm login` and click **Yes, allow access** in the browser.

From then on Ember shows the song as *now playing* on your profile and
scrobbles it once you've heard half of it (or four minutes, for long
songs), the way Last.fm counts. Songs under 30 seconds don't count.
Scrobbles made offline are kept and sent later. `ember lastfm` says whether
it's on, `ember lastfm logout` signs out, and `enabled = false` under
`[lastfm]` pauses it.

## Terminals

| Terminal | Covers | Notes |
|---|---|---|
| Ghostty, kitty | real pixels (kitty graphics) | best: smooth record, cover fades; right-to-left text handled by Ember |
| WezTerm, iTerm2 | real pixels (iTerm2 images) | the record stays still |
| foot, Konsole | real pixels (sixel) | Konsole lays out right-to-left text itself |
| Windows Terminal | real pixels (sixel, 1.22+) | older versions: `--images blocks` |
| anything else | half blocks | works everywhere with true colour |

Ember recognises Ghostty, kitty, WezTerm, iTerm2, foot, Konsole and
Windows Terminal from the environment; other terminals are asked what they support. Inside tmux, or
if pictures look wrong, pick one yourself with `--images kitty`, `sixel`,
`iterm2`, `blocks` or `off`.

### Arabic in small text

Titles and big lyrics use Ember's own Arabic typeface. Small text, such as the
lines around the one being sung, is drawn by your terminal in the terminal's
font. To choose that font for Arabic in Ghostty, add this line to its config
with the name of a font you have:

```
font-codepoint-map = U+0600-U+06FF,U+FB50-U+FDFF,U+FE70-U+FEFF=Your Arabic Font
```

### Commands

```sh
ember status            # ▶ Song — Artist  1:23 / 3:45  ·  Device
ember status --json     # for status bars (waybar, polybar, tmux)
ember play              # resume
ember play <link>       # a Spotify link or URI
ember play daft punk    # the top search result
ember pause | toggle | next | prev
ember volume 40         # or +10 / -10; no number prints it
ember seek 1:30         # or +15 / -15 seconds
ember shuffle [on|off]
ember repeat [off|all|one]
ember like | unlike     # the song playing now
ember devices
ember login | logout
ember discord [on|off]  # the song on your Discord profile (on by default)
ember config [--edit]   # the settings file: theme, keys, media keys, Last.fm
ember lastfm [login|logout]  # scrobble to Last.fm
ember doctor            # check sign-in, Spotify, covers, sound, Discord, settings
```

These make good keyboard shortcuts, for example in GNOME Settings, Keyboard,
Custom Shortcuts: command `ember toggle`. On Windows, a desktop shortcut
with the target `ember.exe toggle` and a shortcut key works the same way. Exit code 2 means "not signed in".

## Troubleshooting

Ember shows a message instead of crashing and retries on its own where it
can (for example when the internet drops). The details are in its log.

### Start with `ember doctor`

```sh
ember doctor
```

It checks everything Ember depends on in one go and says how to fix what's
wrong: the sign-in, Spotify (one request, so it's safe while rate-limited),
how your terminal will draw covers, Ember's own speaker, Wave's bars and
Discord. It exits with 1 when it finds a problem.

### Where the logs are

| System | Log file (`ember.previous.log` next to it is the run before) |
|---|---|
| Fedora / Linux | `~/.local/share/ember/logs/ember.log` |
| macOS | `~/Library/Application Support/app.Ember.Ember/logs/ember.log` |
| Windows | `%LOCALAPPDATA%\Ember\Ember\data\logs\ember.log` |

Show the last 50 lines:

```sh
# Fedora (fish, Nushell, bash, zsh)
tail -n 50 ~/.local/share/ember/logs/ember.log
```

```sh
# macOS (zsh)
tail -n 50 ~/Library/Application\ Support/app.Ember.Ember/logs/ember.log
```

```nu
# macOS (Nushell)
tail -n 50 ($env.HOME | path join "Library/Application Support/app.Ember.Ember/logs/ember.log")
```

```powershell
# Windows (PowerShell)
Get-Content "$env:LOCALAPPDATA\Ember\Ember\data\logs\ember.log" -Tail 50
```

### More detail in the log

Start Ember with debug logging, then look at the log again:

```sh
# fish, Nushell, bash, zsh
RUST_LOG=ember=debug ember
```

```powershell
# Windows (PowerShell)
$env:RUST_LOG = "ember=debug"; ember; Remove-Item Env:RUST_LOG
```

### Common problems

| You see | What to do |
|---|---|
| Still the old version after updating | Use the exact command from [Update](#update); it needs `--branch main` and `--force`. |
| Spotify won't let Ember play songs itself | Spotify blocks built-in players for many accounts; Ember uses the Spotify app instead. Nothing to fix on your side. |
| Couldn't find the Spotify app | Install it (see your system above), open it once and sign in, then press play again. |
| Needs Spotify Premium | Spotify only allows playback control for Premium accounts. |
| Port 5588 is in use | Another app (often a second Ember) is using the sign-in port. Close it and sign in again. |
| Spotify refused this account for your client ID | In the Spotify dashboard, open your app, **User Management**, add the email of your Spotify account. Then press `r`. |
| Spotify asked Ember to slow down. Trying again in ... | Spotify's rate limit, which counts per Spotify account. Ember waits exactly as long as Spotify says and then carries on by itself; restarting Ember or switching client ID doesn't make it shorter. If you're on the shared client ID, add your own (`i`). |
| Ember couldn't open your speakers or headphones | Plug in or pick an audio output. Ember tries again in 30 seconds and uses the Spotify app meanwhile. |
| Can't reach Spotify | Check your connection. Ember reconnects automatically. |
| Covers look blocky | Your terminal shows half blocks. Try Ghostty, kitty, WezTerm or foot; on Windows, update Windows Terminal to 1.22+. If your terminal supports sixel but isn't detected, try `ember --images sixel`. |
| Discord doesn't show the song | Run `ember discord` to check it's on (`ember discord on` if not). Open the Discord desktop app (not the browser), check **Activity Privacy**, and give Ember up to 20 seconds to find Discord after it opens. |
| Something else is stuck | Sign out and in again: `ember logout`, then `ember`. |

## Uninstall

```sh
# Fedora (fish, Nushell, bash, zsh)
cargo uninstall ember
rm -rf ~/.local/share/ember ~/.cache/ember
```

```sh
# macOS (zsh)
cargo uninstall ember
rm -rf ~/Library/Application\ Support/app.Ember.Ember ~/Library/Caches/app.Ember.Ember
```

```powershell
# Windows (PowerShell)
cargo uninstall ember
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\Ember"
```

The second line removes your sign-in, client ID and settings too.

## Project layout

```
src/
  main.rs            entry point: logging, panic hook, command line
  cli.rs             clap commands; one-shot commands use the Web API directly
  config.rs          defaults and platform paths
  settings.rs        the optional config.toml (theme, keys, media keys, Last.fm)
  logging.rs         log file + panic logging (never the terminal)
  presence.rs        Discord status over the local Discord socket (own thread)
  media_controls/    system media controls: MPRIS (Linux, zbus) and Now Playing (macOS)
  lastfm.rs          Last.fm scrobbling: when a listen counts, signing, offline queue
  history.rs         what was listened to, and the numbers made from it
  auth/              browser sign-in: OAuth 2.0 authorization code + PKCE
  engine/            background engine (own Tokio runtime and thread)
    mod.rs           Command/Event API between the player and the engine
    web/             playback through the Web API (Ember's speaker or the Spotify app)
      runner.rs      sign-in, polling, optimistic updates, commands, lookups
      api.rs         typed Web API client, token refresh, error mapping
      browse.rs      opening lists, page by page, kept on disk
      model.rs       response types, search results, device choice
      token.rs       saved tokens (token.json) and refresh timing
    videos.rs        asks Spotify where a song's video is
    speaker.rs       Ember's own Spotify Connect speaker: key check, direct controls
    librespot/       librespot session and device setup (feature `librespot-backend`, default)
  spotify/link.rs    parse Spotify links and URIs
  tui/               the terminal player
    mod.rs           terminal setup and the async event loop
    app.rs           state and input handling; returns effects, does no I/O
    playback.rs      position extrapolation and smoothing
    media.rs         cover download/decode/encode and lyrics, off the UI task
    app/pages.rs     the full-screen pages: library, search, lists, your listening
    app/videos.rs    when to ask for a song's video
    video.rs         reads and shrinks the video (pure Rust H.264)
    look.rs          the nine themes and the saved choice
    actions.rs       every player action: the command palette and help screen
    bindings.rs      keys moved in config.toml
    world.rs         Valley's landscape, drawn in characters
    headline.rs      huge titles: real fonts drawn with block characters
    cipher.rs        letters that shuffle before they settle into words
    art.rs           theme pictures: the record, Flow's neighbours, Glass's blur, Wave's bars
    kitty.rs         small compressed kitty images for animated art (Ghostty, kitty)
    bidi.rs          right-to-left layout and Arabic letter joining
    palette.rs       k-means accent colour from the cover
    lyrics.rs        LRCLIB client and LRC parser
    theme.rs color.rs  theme derived from the accent, colour maths
    view/            drawing: player, pages, lyrics, Valley and home, sign-in, pop-ups, logo
assets/fonts/        the headline fonts, cut down to the letters needed
tests/               sign-in flow end to end; Web API client against a fake server
```

### How it stays responsive

One async loop owns the terminal and waits on input, engine events,
background results and timers. Input changes in-memory state and returns
"effects" (send a command, fetch a cover); the loop runs them in the
background and redraws. The engine runs on its own runtime thread and every
Web API request is its own task, so a slow request never delays a key press.
Covers are decoded, colour-analysed and encoded for the terminal on blocking
worker threads. Input that's already waiting (a held key, a mouse drag) is
taken in one go before drawing, and each frame is sent as a synchronized
update. While a song plays, the loop wakes exactly when the clock, progress
bar or lyrics change; fades run at 30 to 60 frames a second; when paused
Ember sleeps until something happens. Volume and seek requests are
throttled (the first goes out at once, the last always does), so dragging
never runs into Spotify's rate limit.

## librespot-only engine (experimental)

The built-in player normally runs beside the Web API engine. An older engine
that does everything through librespot alone (only basic controls, no
fallback to the app) is still there for testing:

```sh
env EMBER_BACKEND=librespot cargo run --release
```

## Development

```sh
cargo test
cargo clippy --all-targets
cargo fmt
```

Debug builds read `EMBER_DEV_API_BASE`, `EMBER_DEV_LRCLIB_BASE` and
`EMBER_DEV_VIDEO_BASE` to talk to local mocks of the Spotify Web API, LRCLIB
and the song videos, for UI work without an account.

## Credits

The headlines are set in [Red Hat Display](https://github.com/RedHatOfficial/RedHatFont)
and [Alexandria](https://github.com/Gue3bara/Alexandria) (Arabic), both under the
SIL Open Font License ([Red Hat Display](assets/fonts/OFL-RedHatDisplay.txt),
[Alexandria](assets/fonts/OFL-Alexandria.txt)).
