//! The command line: `ember` opens the player; subcommands control playback
//! without it, which is handy for scripts and keyboard shortcuts.

use std::{process::ExitCode, time::Duration};

use clap::{Parser, Subcommand, ValueEnum};

use crate::{
    auth::{OAuthSettings, PendingSignIn},
    config::AppConfig,
    engine::{
        Repeat,
        web::{
            api::{Api, ApiError, Endpoints, PlayTarget},
            model::{PlayerState, pick_device},
            token::{self, TokenSet, now_secs},
        },
    },
    spotify::SpotifyLink,
    tui::{self, playback_time},
};

#[derive(Debug, Parser)]
#[command(
    name = "ember",
    version,
    about = "A fast, beautiful Spotify player for your terminal.",
    long_about = "A fast, beautiful Spotify player for your terminal.\n\n\
        Run `ember` to open the player. Ember plays music itself where Spotify \
        allows it, and otherwise controls the official Spotify app (on this \
        computer, your phone or a speaker). Needs Spotify Premium."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Cmd>,
    /// Don't show album covers (same as `--images off`).
    #[arg(long, global = true)]
    pub no_covers: bool,
    /// How to draw covers: auto, kitty (Ghostty, kitty, WezTerm), sixel,
    /// iterm2, blocks or off. Also read from EMBER_IMAGES.
    #[arg(
        long,
        global = true,
        value_enum,
        env = "EMBER_IMAGES",
        default_value = "auto"
    )]
    pub images: tui::ImageMode,
    /// Keep the terminal's own background colour (for transparent terminals).
    #[arg(long, global = true)]
    pub transparent: bool,
    /// Don't capture the mouse (keeps the terminal's text selection).
    #[arg(long, global = true)]
    pub no_mouse: bool,
    /// Right-to-left text (Arabic, Hebrew): auto, on or off. Auto lets Ember
    /// lay it out, except in terminals that do it themselves (Konsole).
    /// Also read from EMBER_BIDI.
    #[arg(
        long,
        global = true,
        value_enum,
        env = "EMBER_BIDI",
        default_value = "auto"
    )]
    pub bidi: tui::BidiMode,
    /// What Wave's bars follow: auto (the computer's sound on Linux, via
    /// parec or pw-record, else a pattern) or pattern. Also read from
    /// EMBER_BARS.
    #[arg(
        long,
        global = true,
        value_enum,
        env = "EMBER_BARS",
        default_value = "auto"
    )]
    pub bars: tui::BarsSource,
    /// Player theme for this run: valley, flow, vinyl, wave, glass,
    /// cassette, aurora, focus or horizon. Press t in the player to pick
    /// one and keep it. Also read from EMBER_THEME.
    #[arg(long, global = true, value_enum, env = "EMBER_THEME")]
    pub theme: Option<tui::Look>,
    /// Always play through the Spotify app, never through Ember itself.
    /// Same as EMBER_SPEAKER=off.
    #[arg(long, global = true)]
    pub app: bool,
    /// Don't show the playing song on your Discord profile for this run.
    #[arg(long, global = true)]
    pub no_discord: bool,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Show what's playing.
    Status {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Resume, or play a Spotify link or the top search result.
    Play {
        /// A Spotify link or URI, or words to search for.
        what: Vec<String>,
    },
    /// Pause playback.
    Pause,
    /// Play or pause.
    Toggle,
    /// Skip to the next track.
    Next,
    /// Go back to the previous track.
    #[command(alias = "prev")]
    Previous,
    /// Show or set the volume: `40`, `+10` or `-10`.
    #[command(alias = "vol")]
    Volume {
        #[arg(allow_hyphen_values = true)]
        level: Option<String>,
    },
    /// Jump to a time (`1:30`) or move by seconds (`+15`, `-15`).
    Seek {
        #[arg(allow_hyphen_values = true)]
        position: String,
    },
    /// Turn shuffle on or off (toggles without an argument).
    Shuffle { state: Option<OnOff> },
    /// Set repeat: off, all or one (cycles without an argument).
    Repeat { mode: Option<RepeatArg> },
    /// Add the current song to Liked Songs.
    Like,
    /// Remove the current song from Liked Songs.
    Unlike,
    /// List Spotify devices.
    Devices,
    /// Sign in to Spotify in the browser.
    Login,
    /// Forget the saved sign-in.
    Logout,
    /// Show the playing song on your Discord profile (on by default):
    /// `ember discord off` stops it, `on` brings it back, `<id>` uses your
    /// own Discord application; no argument says whether it's on.
    Discord { setting: Option<String> },
    /// Check that everything is set up: sign-in, Spotify, covers, sound,
    /// Discord, config.toml, Last.fm. Prints what's wrong and how to fix it.
    Doctor,
    /// Show where config.toml is (theme, keys, media controls, Last.fm),
    /// making a commented one if there's none.
    Config {
        /// Open it in your editor ($VISUAL or $EDITOR).
        #[arg(long)]
        edit: bool,
    },
    /// Scrobble to Last.fm: `login` signs in once, `logout` forgets it; no
    /// argument says whether it's on. Needs your own Last.fm API account
    /// in config.toml.
    Lastfm { action: Option<LastfmAction> },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LastfmAction {
    Login,
    Logout,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum RepeatArg {
    Off,
    All,
    One,
}

/// Parse the command line and run it.
pub fn main(mut config: AppConfig) -> ExitCode {
    // `--help` and `--version` exit here, before touching the log.
    let cli = Cli::parse();
    if cli.app {
        config.speaker = false;
    }
    if cli.no_discord {
        config.discord_app_id = None;
    }
    // Logs go to a file only: writing to the terminal would garble the player.
    let log_file = crate::logging::init(&config.paths.log_dir, cli.command.is_none());
    log::info!(
        "Ember {} starting{} (log: {})",
        env!("CARGO_PKG_VERSION"),
        cli.command
            .as_ref()
            .map_or(String::new(), |c| format!(" for `{c:?}`")),
        log_file
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "none".into())
    );
    if config.uses_custom_client_id() {
        log::info!("using a custom Spotify client ID");
    }
    if !config.speaker {
        log::info!("Ember's own speaker is off (--app or EMBER_SPEAKER)");
    }
    let Some(command) = cli.command else {
        let options = tui::Options {
            images: if cli.no_covers {
                tui::ImageMode::Off
            } else {
                cli.images
            },
            paint_background: !cli.transparent,
            mouse: !cli.no_mouse,
            bidi: cli.bidi,
            look: cli.theme,
            bars: cli.bars,
        };
        return match tui::run(config, options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("ember: the terminal stopped working: {e}");
                ExitCode::FAILURE
            }
        };
    };

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("ember: couldn't start: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(command, config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::NotSignedIn) => {
            eprintln!("ember: you're not signed in. Run `ember login` (or just `ember`) first.");
            ExitCode::from(2)
        }
        Err(Failure::Message(message)) => {
            eprintln!("ember: {message}");
            ExitCode::FAILURE
        }
    }
}

enum Failure {
    NotSignedIn,
    Message(String),
}

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::SignInRequired => Self::NotSignedIn,
            ApiError::NoActiveDevice => Self::Message(
                "nothing is playing. Open Spotify somewhere, or run `ember` to pick a device."
                    .into(),
            ),
            other => Self::Message(other.user_message()),
        }
    }
}

type Result<T = ()> = std::result::Result<T, Failure>;

async fn run(command: Cmd, config: AppConfig) -> Result {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default();

    match command {
        Cmd::Login => return login(&config, &http).await,
        Cmd::Discord { setting } => return discord(&config, setting.as_deref()),
        Cmd::Doctor => return doctor(&config, http).await,
        Cmd::Config { edit } => return edit_config(&config, edit),
        Cmd::Lastfm { action } => return lastfm(&config, http, action).await,
        Cmd::Logout => {
            token::delete(&config.paths.token_file()).await;
            println!("Signed out.");
            return Ok(());
        }
        _ => {}
    }

    let tokens = token::load(&config.paths.token_file(), &config.client_id)
        .await
        .ok_or(Failure::NotSignedIn)?;
    let api = Api::new(
        http,
        Endpoints::default(),
        tokens,
        Some(config.paths.token_file()),
    );

    match command {
        Cmd::Status { json } => status(&api, json).await,
        Cmd::Play { what } => play(&api, &what.join(" ")).await,
        Cmd::Pause => Ok(api.pause(None).await?),
        Cmd::Toggle => match api.player().await? {
            Some(state) if state.is_playing => Ok(api.pause(None).await?),
            _ => play(&api, "").await,
        },
        Cmd::Next => Ok(api.next(None).await?),
        Cmd::Previous => Ok(api.previous(None).await?),
        Cmd::Volume { level } => volume(&api, level.as_deref()).await,
        Cmd::Seek { position } => seek(&api, &position).await,
        Cmd::Shuffle { state } => {
            let on = match state {
                Some(s) => matches!(s, OnOff::On),
                None => !current(&api).await?.shuffle_state,
            };
            api.set_shuffle(on, None).await?;
            println!("Shuffle {}.", if on { "on" } else { "off" });
            Ok(())
        }
        Cmd::Repeat { mode } => {
            let mode = match mode {
                Some(RepeatArg::Off) => Repeat::Off,
                Some(RepeatArg::All) => Repeat::Context,
                Some(RepeatArg::One) => Repeat::Track,
                None => current(&api).await?.repeat().next(),
            };
            api.set_repeat(mode, None).await?;
            let label = match mode {
                Repeat::Off => "off",
                Repeat::Context => "all",
                Repeat::Track => "one",
            };
            println!("Repeat {label}.");
            Ok(())
        }
        Cmd::Like => like(&api, true).await,
        Cmd::Unlike => like(&api, false).await,
        Cmd::Devices => {
            let devices = api.devices().await?;
            if devices.is_empty() {
                println!("No Spotify devices found. Open Spotify on this computer or your phone.");
            }
            for d in devices {
                let marker = if d.is_active { "●" } else { " " };
                println!("{marker} {}  ({})", d.name, d.kind);
            }
            Ok(())
        }
        Cmd::Login
        | Cmd::Logout
        | Cmd::Discord { .. }
        | Cmd::Doctor
        | Cmd::Config { .. }
        | Cmd::Lastfm { .. } => {
            unreachable!("handled above")
        }
    }
}

/// One line of `ember doctor`.
enum Check {
    Good,
    Note,
    Problem,
}

fn report(check: Check, what: &str, detail: &str) {
    let (mark, colour) = match check {
        Check::Good => ("✓", "32"),
        Check::Note => ("•", "33"),
        Check::Problem => ("✗", "31"),
    };
    // Colours only for a terminal, not when piped into a file.
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() {
        println!("  \x1b[{colour}m{mark}\x1b[0m \x1b[1m{what:<14}\x1b[0m {detail}");
    } else {
        println!("  {mark} {what:<14} {detail}");
    }
}

/// `ember doctor`: everything Ember depends on, checked in one go. Makes at
/// most one Spotify request, so it's safe to run while rate-limited.
async fn doctor(config: &AppConfig, http: reqwest::Client) -> Result {
    use crate::config::DEFAULT_DISCORD_APP_ID;
    println!(
        "Ember {} on {} {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut problems = 0;

    // Terminal and covers.
    let term = std::env::var("TERM_PROGRAM")
        .or_else(|_| std::env::var("TERM"))
        .unwrap_or_else(|_| "unknown".into());
    report(
        Check::Good,
        "Terminal",
        &format!("{term}: covers with {}", tui::graphics_guess()),
    );

    // Data folder.
    let data = &config.paths.data_dir;
    match std::fs::create_dir_all(data) {
        Ok(()) => report(Check::Good, "Data folder", &data.display().to_string()),
        Err(e) => {
            problems += 1;
            report(
                Check::Problem,
                "Data folder",
                &format!("can't create {}: {e}", data.display()),
            );
        }
    }

    // Client ID.
    if config.uses_custom_client_id() {
        report(
            Check::Good,
            "Client ID",
            "your own (best: its own request quota)",
        );
    } else {
        report(
            Check::Note,
            "Client ID",
            "the shared one, which Spotify limits hard. Add your own on the sign-in screen \
             (docs/SPOTIFY_SETUP.md).",
        );
    }

    // Sign-in, and one request to Spotify.
    match token::load(&config.paths.token_file(), &config.client_id).await {
        None => {
            problems += 1;
            report(
                Check::Problem,
                "Sign-in",
                "not signed in. Run `ember login` (or just `ember`).",
            );
        }
        Some(tokens) => {
            report(Check::Good, "Sign-in", "saved");
            let api = Api::new(
                http,
                Endpoints::default(),
                tokens,
                Some(config.paths.token_file()),
            );
            match api.devices().await {
                Ok(devices) if devices.is_empty() => report(
                    Check::Note,
                    "Spotify",
                    "reachable, but no devices are open. Open Spotify or run `ember`.",
                ),
                Ok(devices) => {
                    let names: Vec<String> = devices
                        .iter()
                        .map(|d| {
                            if d.is_active {
                                format!("{} (playing)", d.name)
                            } else {
                                d.name.clone()
                            }
                        })
                        .collect();
                    report(
                        Check::Good,
                        "Spotify",
                        &format!("devices: {}", names.join(", ")),
                    );
                }
                Err(ApiError::RateLimited(wait)) => {
                    problems += 1;
                    report(
                        Check::Problem,
                        "Spotify",
                        &format!(
                            "Spotify asks Ember to wait {} before the next request. \
                             Ember waits on its own; a client ID of your own helps.",
                            playback_time(wait.as_millis() as u32)
                        ),
                    );
                }
                Err(e) => {
                    problems += 1;
                    report(Check::Problem, "Spotify", &e.user_message());
                }
            }
        }
    }

    // Ember's own speaker.
    if !cfg!(feature = "librespot-backend") {
        report(
            Check::Note,
            "Speaker",
            "not built in; Ember controls the Spotify app.",
        );
    } else if !config.speaker {
        report(
            Check::Note,
            "Speaker",
            "off (--app or EMBER_SPEAKER); Ember controls the Spotify app.",
        );
    } else if config.paths.credentials_file().exists() {
        report(
            Check::Good,
            "Speaker",
            "signed in. If Spotify refuses it, Ember opens the Spotify app instead.",
        );
    } else {
        report(
            Check::Note,
            "Speaker",
            "not signed in yet. Press E in the player to let Ember play music itself.",
        );
    }

    // Wave's bars.
    if cfg!(target_os = "linux") {
        let tool = ["parec", "pw-record"].into_iter().find(|t| on_path(t));
        match tool {
            Some(tool) => report(
                Check::Good,
                "Wave bars",
                &format!("follow the music ({tool})"),
            ),
            None => report(
                Check::Note,
                "Wave bars",
                "follow a pattern. Install pulseaudio-utils or pipewire for real ones.",
            ),
        }
    } else if cfg!(windows) {
        report(
            Check::Good,
            "Wave bars",
            "follow the music (Windows sound loopback)",
        );
    } else {
        report(
            Check::Note,
            "Wave bars",
            "follow a pattern (macOS doesn't share its sound)",
        );
    }

    // Discord.
    match &config.discord_app_id {
        None => report(
            Check::Note,
            "Discord",
            "status off (`ember discord on` brings it back)",
        ),
        Some(id) => {
            let app = if id == DEFAULT_DISCORD_APP_ID {
                "Ember's app"
            } else {
                "your own app"
            };
            if discord_running() {
                report(
                    Check::Good,
                    "Discord",
                    &format!("status on ({app}), Discord is open"),
                );
            } else {
                report(
                    Check::Note,
                    "Discord",
                    &format!("status on ({app}), but Discord isn't open on this computer"),
                );
            }
        }
    }

    // config.toml.
    let file = config.settings_file.display().to_string();
    let mut config_problems = settings_problems(config);
    if !config.settings_file.exists() {
        report(
            Check::Note,
            "Config",
            &format!("none (optional). `ember config` makes {file}"),
        );
    } else if config_problems.is_empty() {
        report(Check::Good, "Config", &file);
    } else {
        problems += 1;
        report(Check::Problem, "Config", &file);
        for problem in config_problems.drain(..) {
            println!("{:19}{problem}", "");
        }
    }

    // Media keys.
    if !config.settings.media_controls() {
        report(Check::Note, "Media keys", "off (media_controls = false)");
    } else if cfg!(target_os = "macos") {
        report(
            Check::Good,
            "Media keys",
            "on: Now Playing and the media keys",
        );
    } else if cfg!(unix) {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            report(
                Check::Good,
                "Media keys",
                "on: MPRIS (the desktop's media widget, playerctl)",
            );
        } else {
            report(
                Check::Note,
                "Media keys",
                "no desktop session bus here (e.g. over SSH), so no media widget",
            );
        }
    } else {
        report(
            Check::Note,
            "Media keys",
            "not on Windows yet; the Spotify app takes them when it plays",
        );
    }

    // Last.fm.
    use crate::lastfm::Setup;
    match crate::lastfm::setup(&config.settings.lastfm, &config.paths.lastfm_file()) {
        Setup::NoApiAccount => report(
            Check::Note,
            "Last.fm",
            "off (add your API account to config.toml to scrobble)",
        ),
        Setup::Paused => report(Check::Note, "Last.fm", "paused (enabled = false)"),
        Setup::NotSignedIn => {
            problems += 1;
            report(
                Check::Problem,
                "Last.fm",
                "API account set, but not signed in. Run `ember lastfm login`.",
            );
        }
        Setup::On(session) => report(
            Check::Good,
            "Last.fm",
            &format!("scrobbling as {}", session.name),
        ),
    }

    report(
        Check::Good,
        "Logs",
        &config.paths.log_dir.display().to_string(),
    );
    println!();
    if problems == 0 {
        println!("All set. Run `ember` to start listening.");
        Ok(())
    } else {
        Err(Failure::Message(format!(
            "{problems} problem{} found (marked ✗ above).",
            if problems == 1 { "" } else { "s" }
        )))
    }
}

/// Everything wrong with config.toml.
fn settings_problems(config: &AppConfig) -> Vec<String> {
    match &config.settings_problem {
        Some(problem) => vec![problem.clone()],
        None => tui::settings_problems(&config.settings)
            .into_iter()
            .map(|p| p.trim_start_matches("config.toml: ").to_owned())
            .collect(),
    }
}

/// `ember config`: where the file is, made from the template if missing.
fn edit_config(config: &AppConfig, edit: bool) -> Result {
    let file = &config.settings_file;
    if !file.exists() {
        file.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, crate::settings::TEMPLATE))
            .map_err(|e| Failure::Message(format!("can't write {}: {e}", file.display())))?;
        println!("Made {} with every setting, all off.", file.display());
    } else {
        println!("{}", file.display());
    }
    let problems = settings_problems(config);
    for problem in &problems {
        println!("  ✗ {problem}");
    }
    if !edit {
        if problems.is_empty() {
            println!("Edit it, then restart Ember. `ember config --edit` opens it.");
        }
        return Ok(());
    }
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .ok()
        .filter(|e| !e.trim().is_empty());
    match editor {
        Some(editor) => {
            // "code --wait" and similar: the first word is the program.
            let mut words = editor.split_whitespace();
            let program = words.next().unwrap_or_default();
            let status = std::process::Command::new(program)
                .args(words)
                .arg(file)
                .status()
                .map_err(|e| Failure::Message(format!("can't start {program}: {e}")))?;
            if !status.success() {
                return Err(Failure::Message(format!("{program} exited with {status}")));
            }
            // Check what was saved.
            let (settings, problem) = crate::settings::Settings::load(file);
            let mut after = problem.into_iter().collect::<Vec<_>>();
            after.extend(
                tui::settings_problems(&settings)
                    .into_iter()
                    .map(|p| p.trim_start_matches("config.toml: ").to_owned()),
            );
            if after.is_empty() {
                println!("Looks good. Restart Ember to use it.");
            }
            for problem in after {
                println!("  ✗ {problem}");
            }
            Ok(())
        }
        None => open::that_detached(file)
            .map_err(|e| Failure::Message(format!("can't open it ({e}); set $EDITOR"))),
    }
}

/// `ember lastfm`: sign in, sign out, or say how scrobbling is set up.
async fn lastfm(config: &AppConfig, http: reqwest::Client, action: Option<LastfmAction>) -> Result {
    use crate::lastfm::{API_ACCOUNT_URL, Client, LastfmError, Session, Setup};
    let session_file = config.paths.lastfm_file();
    let settings = &config.settings.lastfm;
    let how_to = || {
        format!(
            "To scrobble, make a Last.fm API account (free, takes a minute) at\n  {API_ACCOUNT_URL}\n\
             then put its key and secret in {}:\n\n  [lastfm]\n  api_key    = \"...\"\n  api_secret = \"...\"\n\n\
             and run `ember lastfm login`.",
            config.settings_file.display()
        )
    };
    match action {
        None => {
            match crate::lastfm::setup(settings, &session_file) {
                Setup::NoApiAccount => println!("Last.fm scrobbling is off.\n\n{}", how_to()),
                Setup::Paused => println!(
                    "Last.fm scrobbling is paused (enabled = false in {}).",
                    config.settings_file.display()
                ),
                Setup::NotSignedIn => {
                    println!(
                        "Your Last.fm API account is set. Run `ember lastfm login` to sign in."
                    )
                }
                Setup::On(session) => println!(
                    "Scrobbling to Last.fm as {}. `ember lastfm logout` stops it.",
                    session.name
                ),
            }
            Ok(())
        }
        Some(LastfmAction::Logout) => {
            match std::fs::remove_file(&session_file) {
                Ok(()) => println!("Signed out of Last.fm. Nothing more will be scrobbled."),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("Not signed in to Last.fm.")
                }
                Err(e) => return Err(Failure::Message(format!("can't sign out: {e}"))),
            }
            Ok(())
        }
        Some(LastfmAction::Login) => {
            let Some((api_key, secret)) = settings.credentials() else {
                println!("{}", how_to());
                return Err(Failure::Message(
                    "no Last.fm API account in config.toml yet.".into(),
                ));
            };
            let client = Client::new(http, api_key, secret);
            let token = client
                .token()
                .await
                .map_err(|e| Failure::Message(e.to_string()))?;
            let url = client.approve_url(&token);
            println!("Approve Ember in your browser:\n  {url}\n");
            if open::that_detached(&url).is_err() {
                println!("(Open the link above yourself.)");
            }
            println!("Waiting for you to click \"Yes, allow access\"…");
            // The token lasts an hour; five minutes of waiting is plenty.
            let deadline = std::time::Instant::now() + Duration::from_secs(300);
            let session: Session = loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                match client.session(&token).await {
                    Ok(session) => break session,
                    Err(LastfmError::NotApproved | LastfmError::Later(_))
                        if std::time::Instant::now() < deadline => {}
                    Err(LastfmError::NotApproved) => {
                        return Err(Failure::Message(
                            "not approved in time. Run `ember lastfm login` again.".into(),
                        ));
                    }
                    Err(e) => return Err(Failure::Message(e.to_string())),
                }
            };
            session
                .save(&session_file)
                .map_err(|e| Failure::Message(format!("can't save the sign-in: {e}")))?;
            println!(
                "Signed in as {}. Ember scrobbles what you play from now on.",
                session.name
            );
            if settings.paused() {
                println!("(It's paused: remove `enabled = false` from config.toml to start.)");
            }
            Ok(())
        }
    }
}

/// Whether a program can be found on PATH.
fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

/// Whether Discord's local socket is there, where Discord makes it.
fn discord_running() -> bool {
    if cfg!(windows) {
        return std::path::Path::new(r"\\.\pipe\discord-ipc-0").exists();
    }
    let mut dirs: Vec<std::path::PathBuf> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .filter_map(std::env::var_os)
        .map(std::path::PathBuf::from)
        .collect();
    dirs.push("/tmp".into());
    dirs.iter().any(|dir| {
        [
            "",
            "app/com.discordapp.Discord",
            "snap.discord",
            ".flatpak/dev.vencord.Vesktop/xdg-run",
        ]
        .iter()
        .any(|sub| (0..10).any(|i| dir.join(sub).join(format!("discord-ipc-{i}")).exists()))
    })
}

/// `ember discord`: show, save or turn off the Discord status setting.
fn discord(config: &AppConfig, setting: Option<&str>) -> Result {
    use crate::config::{DEFAULT_DISCORD_APP_ID, DISCORD_ENV, DISCORD_PORTAL_URL, DiscordSetting};
    let file = config.paths.discord_file();
    let Some(setting) = setting else {
        match &config.discord_app_id {
            Some(id) if id == DEFAULT_DISCORD_APP_ID => println!(
                "Discord status is on.\n\
                 While Ember plays, your Discord profile shows the song, the artist,\n\
                 the cover and a time bar. Discord must be open on this computer.\n\
                 Turn it off with `ember discord off`."
            ),
            Some(id) => println!(
                "Discord status is on, with your own Discord application ({id}).\n\
                 `ember discord on` goes back to Ember's own; `ember discord off` turns it off."
            ),
            None => println!("Discord status is off. Turn it on with `ember discord on`."),
        }
        return Ok(());
    };
    // `on` forgets the setting, so Ember's own application is used.
    let saved = match setting.trim().to_ascii_lowercase().as_str() {
        "on" => None,
        _ => match DiscordSetting::parse(setting) {
            Some(DiscordSetting::Off) => Some("off".to_owned()),
            Some(DiscordSetting::App(id)) => Some(id),
            None => {
                return Err(Failure::Message(format!(
                    "'{}' isn't on, off or a Discord application ID (17 to 20 digits, from \"General Information\" in {DISCORD_PORTAL_URL}).",
                    setting.trim()
                )));
            }
        },
    };
    let written = match &saved {
        Some(value) => std::fs::create_dir_all(&config.paths.data_dir)
            .and_then(|()| std::fs::write(&file, value)),
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    };
    written.map_err(|e| {
        Failure::Message(format!(
            "Could not save the setting to {}: {e}",
            file.display()
        ))
    })?;
    match saved.as_deref() {
        Some("off") => println!("Discord status is off."),
        Some(_) => {
            println!("Saved. While Ember plays, Discord shows the song with your own application.")
        }
        None => println!(
            "Discord status is on. While Ember plays, Discord shows the song (Discord must be open)."
        ),
    }
    if std::env::var(DISCORD_ENV).is_ok_and(|v| !v.trim().is_empty()) {
        println!("Note: {DISCORD_ENV} is set and wins over this setting.");
    }
    Ok(())
}

async fn like(api: &Api, liked: bool) -> Result {
    let state = current(api).await?;
    let Some(item) = state.item.as_ref() else {
        return Err(ApiError::NoActiveDevice.into());
    };
    if !item.uri.starts_with("spotify:track:") {
        return Err(Failure::Message("Only songs can be liked.".into()));
    }
    if liked {
        api.save_to_library(&[&item.uri]).await?;
        println!("♥ {} — added to Liked Songs.", item.track_info().title);
    } else {
        api.remove_from_library(&[&item.uri]).await?;
        println!("{} — removed from Liked Songs.", item.track_info().title);
    }
    Ok(())
}

async fn current(api: &Api) -> Result<PlayerState> {
    api.player()
        .await?
        .ok_or(Failure::from(ApiError::NoActiveDevice))
}

async fn status(api: &Api, json: bool) -> Result {
    let state = api.player().await?;
    if json {
        let value = match &state {
            None => serde_json::json!({ "playing": false }),
            Some(s) => {
                let track = s.item.as_ref().map(|i| i.track_info());
                serde_json::json!({
                    "playing": s.is_playing,
                    "title": track.as_ref().map(|t| t.title.clone()),
                    "artists": track.as_ref().map(|t| t.artists.clone()),
                    "album": track.as_ref().and_then(|t| t.album.clone()),
                    "uri": track.as_ref().map(|t| t.uri.clone()),
                    "progress_ms": s.progress_ms,
                    "duration_ms": track.as_ref().map(|t| t.duration_ms),
                    "shuffle": s.shuffle_state,
                    "repeat": s.repeat().as_str(),
                    "device": s.device.as_ref().map(|d| d.name.clone()),
                    "volume": s.device.as_ref().and_then(|d| d.volume_percent),
                })
            }
        };
        println!("{value}");
        return Ok(());
    }
    match state
        .as_ref()
        .and_then(|s| s.item.as_ref().map(|i| (s, i.track_info())))
    {
        None => println!("Nothing playing."),
        Some((s, track)) => {
            let icon = if s.is_playing { "▶" } else { "❚❚" };
            let progress = s.progress_ms.unwrap_or(0).min(u64::from(u32::MAX)) as u32;
            let device = s
                .device
                .as_ref()
                .map(|d| format!("  ·  {}", d.name))
                .unwrap_or_default();
            println!(
                "{icon} {} — {}  {} / {}{device}",
                track.title,
                track.artist_line(),
                playback_time(progress),
                playback_time(track.duration_ms),
            );
        }
    }
    Ok(())
}

/// Resume, play a link, or search and play the top song.
async fn play(api: &Api, what: &str) -> Result {
    let what = what.trim();
    let target = if what.is_empty() {
        PlayTarget::Resume
    } else if let Ok(link) = SpotifyLink::parse(what) {
        target_for(&link.uri())
    } else {
        let results = api.search(what).await?.catalog_items();
        let first = results
            .into_iter()
            .next()
            .ok_or_else(|| Failure::Message(format!("nothing found for \"{what}\".")))?;
        println!("▶ {} — {}", first.name, first.detail);
        target_for(&first.uri)
    };
    match api.play(&target, None).await {
        Err(ApiError::NoActiveDevice) => {
            // Nothing active: use the best available device.
            let devices = api.devices().await?;
            let id = pick_device(&devices)
                .and_then(|d| d.id.clone())
                .ok_or_else(|| Failure::from(ApiError::NoDevice))?;
            Ok(api.play(&target, Some(&id)).await?)
        }
        other => Ok(other?),
    }
}

fn target_for(uri: &str) -> PlayTarget {
    if uri.starts_with("spotify:track:") || uri.starts_with("spotify:episode:") {
        PlayTarget::Tracks(vec![uri.to_owned()])
    } else {
        PlayTarget::Context(uri.to_owned())
    }
}

async fn volume(api: &Api, level: Option<&str>) -> Result {
    let now = current(api)
        .await?
        .device
        .and_then(|d| d.volume_percent)
        .unwrap_or(50);
    let Some(level) = level else {
        println!("Volume {now}%");
        return Ok(());
    };
    let target = parse_level(level, now).ok_or_else(|| {
        Failure::Message(format!(
            "\"{level}\" isn't a volume. Use 0 to 100, +10 or -10."
        ))
    })?;
    api.set_volume(target, None).await?;
    println!("Volume {target}%");
    Ok(())
}

/// `40`, `+10` or `-10`, relative to `now`, clamped to 0..=100.
fn parse_level(level: &str, now: u8) -> Option<u8> {
    let level = level.trim().trim_end_matches('%');
    let value: i32 = level.trim_start_matches('+').parse().ok()?;
    let target = if level.starts_with(['+', '-']) {
        i32::from(now) + value
    } else {
        value
    };
    Some(target.clamp(0, 100) as u8)
}

async fn seek(api: &Api, position: &str) -> Result {
    let state = current(api).await?;
    let progress = state.progress_ms.unwrap_or(0) as i64;
    let duration = state.item.as_ref().map_or(0, |i| i64::from(i.duration_ms));
    let target = parse_position(position, progress).ok_or_else(|| {
        Failure::Message(format!(
            "\"{position}\" isn't a position. Use 1:30, 90, +15 or -15."
        ))
    })?;
    let target = target.clamp(0, duration.max(1) - 1) as u32;
    api.seek(target, None).await?;
    println!("{}", playback_time(target));
    Ok(())
}

/// `1:30`, `90` (seconds), or `+15` / `-15` relative to `progress_ms`.
fn parse_position(text: &str, progress_ms: i64) -> Option<i64> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix(['+', '-']) {
        let secs: i64 = rest.parse().ok()?;
        let sign = if text.starts_with('-') { -1 } else { 1 };
        return Some(progress_ms + sign * secs * 1000);
    }
    let mut total = 0i64;
    for part in text.split(':') {
        total = total * 60 + part.parse::<i64>().ok()?;
    }
    Some(total * 1000)
}

async fn login(config: &AppConfig, http: &reqwest::Client) -> Result {
    let settings = OAuthSettings {
        client_id: config.client_id.clone(),
        redirect_port: config.redirect_port,
    };
    let pending = PendingSignIn::start(settings)
        .await
        .map_err(|e| Failure::Message(e.user_message()))?;
    let url = pending.url().to_string();
    println!("Opening Spotify in your browser. If nothing opens, visit:\n\n  {url}\n");
    let open_url = url.clone();
    let _ = tokio::task::spawn_blocking(move || open::that_detached(open_url)).await;
    println!("Waiting for you to approve Ember…");
    let grant = pending
        .finish(http)
        .await
        .map_err(|e| Failure::Message(e.user_message()))?;
    let tokens = TokenSet::from_grant(&config.client_id, grant, now_secs()).ok_or_else(|| {
        Failure::Message("Spotify didn't return a complete sign-in. Please try again.".into())
    })?;
    token::save(&config.paths.token_file(), &tokens)
        .await
        .map_err(|e| Failure::Message(format!("couldn't save the sign-in: {e}")))?;
    let api = Api::new(
        http.clone(),
        Endpoints::default(),
        tokens,
        Some(config.paths.token_file()),
    );
    match api.me().await {
        Ok(user) => println!(
            "Signed in as {}. Run `ember` to start listening.",
            user.label()
        ),
        Err(_) => println!("Signed in. Run `ember` to start listening."),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_levels() {
        assert_eq!(parse_level("40", 10), Some(40));
        assert_eq!(parse_level("+10", 95), Some(100));
        assert_eq!(parse_level("-10", 5), Some(0));
        assert_eq!(parse_level("30%", 0), Some(30));
        assert_eq!(parse_level("loud", 0), None);
    }

    #[test]
    fn positions() {
        assert_eq!(parse_position("1:30", 0), Some(90_000));
        assert_eq!(parse_position("90", 0), Some(90_000));
        assert_eq!(parse_position("1:02:03", 0), Some(3_723_000));
        assert_eq!(parse_position("+15", 10_000), Some(25_000));
        assert_eq!(parse_position("-15", 10_000), Some(-5_000));
        assert_eq!(parse_position("soon", 0), None);
    }

    #[test]
    fn parses_commands() {
        let cli = Cli::try_parse_from(["ember", "volume", "-10"]).unwrap();
        assert!(matches!(cli.command, Some(Cmd::Volume { level: Some(l) }) if l == "-10"));
        let cli = Cli::try_parse_from(["ember", "play", "daft", "punk"]).unwrap();
        assert!(matches!(cli.command, Some(Cmd::Play { what }) if what == ["daft", "punk"]));
        let cli = Cli::try_parse_from(["ember", "--transparent"]).unwrap();
        assert!(cli.command.is_none() && cli.transparent);
    }
}
