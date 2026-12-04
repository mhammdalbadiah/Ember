# Ember

A fast, beautiful Spotify player for your terminal, written in Rust. Runs on
**Fedora (and other Linux), macOS and Windows**.

![Ember on Fedora in the Wave theme: the cover and song side by side, synced lyrics, and bars that move with the music](docs/screenshot-wave.png)

![Ember on Fedora in the Glass theme: the cover on the left, synced lyrics on the right, frosted panels in the album's teal](docs/screenshot-glass.png)

**Jump to:** [Install](#install) · [Update](#update) · [First run](#first-run-your-own-client-id) · [Keys](#use) · [Themes](#themes) · [Troubleshooting](#troubleshooting) · [Uninstall](#uninstall)

- **Album art in the terminal.** Real pixels in kitty, WezTerm, Ghostty, foot,
  Konsole, iTerm2 and Windows Terminal (kitty, sixel or iTerm2 protocols);
  crisp half blocks everywhere else.
- **Seven themes, seven layouts** (press `t`): **Flow** centres the cover
  between the songs before and after, with lyrics below; **Vinyl** puts
  your album on a record turning slowly and smoothly on the right, lyrics
  on the left; **Wave** sets the cover and song side by side on a stage
  above the lyrics, with a warm glow and bars along the bottom; **Glass**
  lays frosted panels over a blur of the album art; **Cassette** winds a
  tape from reel to reel as the song plays; **Aurora** hangs northern
  lights in the album's colours over the screen; **Focus** leaves only big,
  calm lyrics and the song along the bottom. Switching themes or
  songs fades in softly. See [Themes](#themes).
- **Colours that follow the music.** The accent colour is taken from the
  cover (k-means clustering) and glides to the next one over a second and a
  half while the cover cross-fades. Grey covers keep Ember's teal (`#00CED1`).
- **Instant skips.** The next song (and its cover, colour and lyrics) is
  loaded ahead of time, so `n` and `p` change the screen the moment you
  press them.
- **Arabic, Persian and Hebrew lyrics** read right to left with joined
  letters, even in terminals that don't do this themselves (Ghostty, kitty).
- **Synced lyrics** from [LRCLIB](https://lrclib.net), highlighted line by
  line and fading out around the current line. Plain lyrics scroll with the
  song.
- **Search, playlists, queue and devices** in pop-ups, all from the keyboard.
- **Smooth.** Every frame reaches the terminal as one synchronized update,
  so covers and text never tear. Held keys and mouse drags are batched into
  one frame, lyrics glide up line by line, and toasts fade in and out. The
  clock, progress bar and lyrics change exactly on time, and nothing is
  drawn in between, so Ember stays near zero CPU while a song plays.
- **Like songs, sleep timer, mouse.** `f` adds the song to Liked Songs (♥),
  `z` pauses after 15 to 90 minutes or at the end of the song, and the
  buttons, heart and volume bar are clickable. Drag the progress bar to scrub.
- **Fits any pane.** In a small window (a tmux split, a corner of the
  screen) Ember shows a compact player: the song, the heart and the bar.
- **Scriptable.** `ember next`, `ember play daft punk`, `ember status --json`
  and friends work without opening the player.

### How Ember plays music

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

## Requirements

- **Spotify Premium.** Spotify only allows playback control for Premium
  accounts.
- **The Spotify app** on this computer or any of your devices, because
  Spotify may not let Ember play by itself (see above). The install steps
  below include it.
- **Rust 1.88 or newer** to build Ember. The install steps below set it up.
- **A terminal with true colour.** Any modern one works. For real-pixel
  covers use Ghostty, kitty, WezTerm, foot or Konsole (see [Terminals](#terminals)).
- **Your own Spotify client ID** (free, about two minutes, once). Ember walks
  you through it on its first screen; see [First run](#first-run-your-own-client-id).

## Install

Pick your system and paste the blocks in order. Each one is safe to run
again.

### Fedora

**1. Tools, sound headers and Rust.** Works in fish, Nushell, bash and zsh:

```sh
sudo dnf install -y gcc git pkgconf-pkg-config alsa-lib-devel
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
```

**2. Put `cargo` on your `PATH`** (once). Pick your shell:

```fish
# fish
fish_add_path ~/.cargo/bin
```

```nu
# Nushell
"\n$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))\n" | save --append $nu.env-path
$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))
```

```sh
# bash or zsh
source "$HOME/.cargo/env"
```

**3. Ember and the Spotify app:**

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
flatpak install -y flathub com.spotify.Client
ember
```

`alsa-lib-devel` is what Ember's built-in player needs to make sound (on
Fedora, ALSA plays through PipeWire). Wave's bars use `parec` or
`pw-record`, which Fedora already has.

### macOS

**1. Apple's command line tools and Rust.** In zsh (the default shell):

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

If `xcode-select` says the tools are already installed, that's fine; carry
on. In Nushell, run the `curl` line as it is, then add `cargo` to your
`PATH` once:

```nu
"\n$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))\n" | save --append $nu.env-path
$env.PATH = ($env.PATH | prepend ($env.HOME | path join .cargo bin))
```

**2. Ember:**

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
ember
```

**3. The Spotify app:** download it from <https://www.spotify.com/download/>
(or `brew install --cask spotify` if you use Homebrew).

### Windows

Windows 10 or 11. Use **Windows Terminal** (built into Windows 11; on
Windows 10 get it with `winget install --id Microsoft.WindowsTerminal`) and
**PowerShell** in it.

**1. Build tools, Rust and the Spotify app.** Paste in a normal (not
administrator) PowerShell. The build tools are a large download and take a
few minutes; accept any Windows prompts:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup -e
winget install --id Spotify.Spotify -e
```

**2. Close Windows Terminal and open it again** (so `cargo` is found), then:

```powershell
rustup default stable
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
ember
```

Good to know on Windows:

- **Covers** are drawn with half blocks by default. Windows Terminal 1.22 or
  newer can show real pixels: run `ember --images sixel` (check your version
  in Windows Terminal's Settings, About). WezTerm shows real pixels on its own.
- **Pasting a Spotify link:** press `o` first, then `ctrl+v`. (Windows
  delivers a paste as typed keys, so pasting straight into the player would
  press its shortcuts.)
- **Wave's bars** hear what your computer plays (WASAPI loopback), just like
  on Linux.
- **Sign-in** listens only on `127.0.0.1:5588`, so Windows Firewall doesn't
  ask about it.

## Update

The same command on every system and shell:

```sh
cargo install --git https://github.com/mhammdalbadiah/Ember --branch main --locked --force
ember --version
```

The welcome screen shows the version in its top-right corner too. Your
sign-in, client ID and theme are kept.

## First run: your own client ID

Spotify needs every app to have a client ID. Ember's first screen walks you
through making your own (free, about two minutes, once):

1. Press `o` to open the Spotify developer dashboard and create an app.
2. Press `c` to copy the redirect URI (`http://127.0.0.1:5588/login`) and
   paste it into the app's settings. Tick **Web API**.
3. Copy the app's **Client ID**, press `i` in Ember and paste it.
4. Press `enter` to sign in. Your browser opens on Spotify's page; approve
   Ember and switch back. You stay signed in between launches.

Doing it by hand instead: on <https://developer.spotify.com/dashboard>,
**Create app**, any name and description, redirect URI exactly
`http://127.0.0.1:5588/login` (not `localhost`), tick **Web API**, save.
Copy the **Client ID**. If Spotify later says it refused your account, open
the app's **User Management** and add the email of your Spotify account.
You can also set the ID in the environment instead of typing it in Ember:
`EMBER_SPOTIFY_CLIENT_ID=<id> ember` (PowerShell:
`$env:EMBER_SPOTIFY_CLIENT_ID = "<id>"; ember`).

There's no client secret and Ember never sees your password. Step-by-step
details: [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

## Use

| Key | Does |
|---|---|
| `space` | play / pause |
| `n` / `p` | next / previous |
| `←` `→` | seek 5 s (`shift`: 15 s); click the bar to jump |
| `0`–`9` | jump to 0–90 % of the song |
| `+` `-` | volume (or scroll the mouse wheel); `m` mutes |
| `f` | like / unlike the song (♥ next to "now playing") |
| `z` | sleep timer: 15, 30, 45, 60, 90 minutes, end of song, off |
| `s` / `r` | shuffle / repeat (off, all, one) |
| `/` | search; `enter` plays, `tab` adds a song to the queue |
| `l` / `L` | your playlists / play Liked Songs |
| `o` | open a Spotify link (or just paste one) |
| `d` | choose the device |
| `tab` | switch between lyrics and up next |
| `t` | theme: `↑` `↓` previews, `enter` keeps it, `esc` cancels |
| mouse | click the buttons, ♥ or volume bar; drag the progress bar |
| `?` | all keys |
| `q` | quit (the music keeps playing in Spotify) |

Options: `ember --transparent` keeps your terminal's background,
`--no-covers` hides album art, `--no-mouse` keeps normal text selection,
`--theme vinyl` picks a theme for one run, and `--bidi off` leaves
right-to-left text to the terminal (Konsole is detected automatically).

## Themes

![The four themes: Flow, Vinyl, Wave and Glass](docs/themes.png)

*Flow, Vinyl, Wave and Glass, here drawn with half blocks. In Ghostty and
kitty the covers and the record are real pixels.*

Press `t`, move with `↑` `↓` (or `1`–`7`) to preview, `enter` to keep the
theme or `esc` to go back. Ember remembers your choice. The colours always
come from the album art, whichever theme you pick.

<img src="docs/vinyl.png" width="240" align="right" alt="The record in Vinyl, at full resolution">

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

**Focus** is for reading along: the song on one line at the top, the
lyrics big and spaced out in the middle, the bar and buttons at the bottom.

**Wave**'s bars move like [cava](https://github.com/karlstav/cava): they
jump up fast, fall back with gravity, and sink slowly to rest when you
pause. On Linux and Windows Ember listens to what your computer is playing
(on Linux the default output's monitor, through `parec` or `pw-record`,
both part of Fedora's PipeWire; on Windows a WASAPI loopback of the default
output) and the bars show the real spectrum. Nothing is recorded or sent
anywhere. When Ember can't hear the song (macOS, or Spotify playing on
another device) the bars follow a lively pattern on a steady beat instead. `--bars pattern` always uses the pattern.

## Terminals

| Terminal | Covers | Notes |
|---|---|---|
| Ghostty, kitty | real pixels (kitty graphics) | best: smooth record, cover fades; right-to-left text handled by Ember |
| WezTerm, iTerm2 | real pixels (iTerm2 images) | the record stays still |
| foot, Konsole | real pixels (sixel) | Konsole lays out right-to-left text itself |
| Windows Terminal | half blocks; real pixels with `--images sixel` (1.22+) | Windows doesn't let Ember ask the terminal, so sixel is opt-in |
| anything else | half blocks | works everywhere with true colour |

Ember recognises Ghostty, kitty, WezTerm, iTerm2 and foot from the
environment; other terminals are asked what they support. Inside tmux, or
if pictures look wrong, pick one yourself with `--images kitty`, `sixel`,
`iterm2`, `blocks` or `off`.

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
```

These make good keyboard shortcuts, for example in GNOME Settings, Keyboard,
Custom Shortcuts: command `ember toggle`. On Windows, a desktop shortcut
with the target `ember.exe toggle` and a shortcut key works the same way. Exit code 2 means "not signed in".

## Troubleshooting

Ember shows a message instead of crashing and retries on its own where it
can (for example when the internet drops). The details are in its log.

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
| `ember: command not found` / not recognized | `cargo` isn't on your `PATH` yet. Fedora/macOS: do the "Put `cargo` on your `PATH`" step, then open a new terminal. Windows: close and reopen Windows Terminal. |
| Build fails with `alsa` / `alsa-sys` (Fedora) | `sudo dnf install -y alsa-lib-devel pkgconf-pkg-config`, then run the install command again. |
| Build fails with `link.exe not found` (Windows) | The C++ build tools are missing. Run the `Microsoft.VisualStudio.2022.BuildTools` line from the Windows install again, reopen the terminal, try again. |
| Still the old version after updating | Use the exact update command above; it needs `--branch main` and `--force`. |
| Spotify won't let Ember play songs itself | Spotify blocks built-in players for many accounts; Ember uses the Spotify app instead. Nothing to fix on your side. |
| Couldn't find the Spotify app | Install it (see your system above), open it once and sign in, then press play again. |
| Needs Spotify Premium | Spotify only allows playback control for Premium accounts. |
| Port 5588 is in use | Another app (often a second Ember) is using the sign-in port. Close it and sign in again. |
| Spotify refused this account for your client ID | In the Spotify dashboard, open your app, **User Management**, add the email of your Spotify account. Then press `r`. |
| Spotify asked Ember to slow down. Trying again in ... | Spotify's rate limit, which counts per Spotify account. Ember waits exactly as long as Spotify says and then carries on by itself; restarting Ember or switching client ID doesn't make it shorter. If you're on the shared client ID, add your own (`i`). |
| Ember couldn't open your speakers or headphones | Plug in or pick an audio output. Ember tries again in 30 seconds and uses the Spotify app meanwhile. |
| Can't reach Spotify | Check your connection. Ember reconnects automatically. |
| Covers look blocky | Your terminal shows half blocks. Try Ghostty, kitty, WezTerm or foot, or `ember --images sixel` in Windows Terminal 1.22+. |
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
  config.rs          defaults and platform paths (no config file needed)
  logging.rs         log file + panic logging (never the terminal)
  auth/              browser sign-in: OAuth 2.0 authorization code + PKCE
  engine/            background engine (own Tokio runtime and thread)
    mod.rs           Command/Event API between the player and the engine
    web/             playback through the Web API (Ember's speaker or the Spotify app)
      runner.rs      sign-in, polling, optimistic updates, commands, lookups
      api.rs         typed Web API client, token refresh, error mapping
      model.rs       response types, search results, device choice
      token.rs       saved tokens (token.json) and refresh timing
    speaker.rs       Ember's own Spotify Connect speaker: key check, direct controls
    librespot/       librespot session and device setup (feature `librespot-backend`, default)
  spotify/link.rs    parse Spotify links and URIs
  tui/               the terminal player
    mod.rs           terminal setup and the async event loop
    app.rs           state and input handling; returns effects, does no I/O
    playback.rs      position extrapolation and smoothing
    media.rs         cover download/decode/encode and lyrics, off the UI task
    look.rs          the seven themes and the saved choice
    art.rs           theme pictures: the record, Flow's neighbours, Glass's blur, Wave's bars
    kitty.rs         small compressed kitty images for animated art (Ghostty, kitty)
    bidi.rs          right-to-left layout and Arabic letter joining
    palette.rs       k-means accent colour from the cover
    lyrics.rs        LRCLIB client and LRC parser
    theme.rs color.rs  theme derived from the accent, colour maths
    view/            drawing: player, sign-in, pop-ups, logo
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

Debug builds read `EMBER_DEV_API_BASE` and `EMBER_DEV_LRCLIB_BASE` to talk to
local mocks of the Spotify Web API and LRCLIB, for UI work without an account.
