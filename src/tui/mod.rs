//! Ember's terminal player.
//!
//! One async loop owns the terminal. It waits for terminal input, engine
//! events, background results and timers, updates [`app::App`], carries out
//! the effects it asks for, and redraws only when something changed.

mod actions;
mod app;
mod art;
mod bidi;
mod bindings;
mod cipher;
mod color;
mod headline;
mod input;
mod keymap;
mod kitty;
mod logo;
mod look;
mod lyrics;
mod media;
mod palette;
mod playback;
mod spectrum;
mod spin;
mod theme;
mod video;
mod view;
mod world;

pub use bidi::BidiMode;
pub use look::Look;
pub use spectrum::BarsSource;

use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

use crossterm::{
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        EventStream,
    },
    execute, queue,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate, SetTitle},
};
use ratatui::DefaultTerminal;
use ratatui_image::picker::Picker;
use tokio::{sync::mpsc, time::sleep_until};
use tokio_stream::StreamExt;

pub use self::playback::format_time as playback_time;
use self::{
    app::{App, Effect},
    media::Media,
};
use crate::{
    config::AppConfig,
    engine::{self, Event},
    history,
    media_controls::{self, Control},
};

/// How long to let the engine shut down cleanly when quitting.
const QUIT_GRACE: Duration = Duration::from_millis(1500);

/// How covers and the logo are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ImageMode {
    /// Ask the terminal what it supports.
    #[default]
    Auto,
    /// Kitty graphics (Ghostty, kitty, WezTerm).
    Kitty,
    Sixel,
    Iterm2,
    /// Coloured half blocks; works everywhere.
    Blocks,
    /// No covers.
    Off,
}

/// How the player draws.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub images: ImageMode,
    /// Paint Ember's own background instead of keeping the terminal's.
    pub paint_background: bool,
    pub mouse: bool,
    pub bidi: BidiMode,
    /// A theme for this run only, instead of the saved one.
    pub look: Option<Look>,
    /// What Wave's bars follow.
    pub bars: BarsSource,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            images: ImageMode::Auto,
            paint_background: true,
            mouse: true,
            bidi: BidiMode::Auto,
            look: None,
            bars: BarsSource::Auto,
        }
    }
}

/// Run the player until the user quits.
pub fn run(config: AppConfig, options: Options) -> io::Result<()> {
    let media = (config.settings.media_controls() && media_controls::SUPPORTED)
        .then(media_controls::channels);
    #[cfg(target_os = "macos")]
    if let Some((updater, presses, host)) = media {
        // macOS hands the media keys to the main thread's event loop, so
        // the player moves to a thread of its own and the main thread
        // runs that loop until the player closes.
        let player = std::thread::Builder::new()
            .name(crate::logging::PLAYER_THREAD.into())
            .spawn(move || run_player(config, options, Some((updater, presses)), None))?;
        host.run_main_thread(|| player.is_finished());
        return player
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the player stopped unexpectedly")));
    }
    let (link, host) = match media {
        Some((updater, presses, host)) => (Some((updater, presses)), Some(host)),
        None => (None, None),
    };
    run_player(config, options, link, host)
}

/// The player's end of the system media controls.
type MediaLink = (media_controls::Updater, mpsc::UnboundedReceiver<Control>);

fn run_player(
    config: AppConfig,
    options: Options,
    media: Option<MediaLink>,
    host: Option<media_controls::Host>,
) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ember-ui")
        .enable_all()
        .build()?;
    bidi::configure(options.bidi);
    let mut terminal = ratatui::init();
    if options.mouse {
        let _ = execute!(io::stdout(), EnableMouseCapture);
    }
    let _ = execute!(io::stdout(), EnableBracketedPaste);

    // Ask the terminal which image protocol it speaks before reading input.
    let picker = make_picker(options.images);

    if let Some(host) = host {
        runtime.spawn(host.serve());
    }
    let result = runtime.block_on(event_loop(&mut terminal, config, options, picker, media));

    if options.mouse {
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }
    let _ = execute!(io::stdout(), DisableBracketedPaste, SetTitle(""));
    ratatui::restore();
    result
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    config: AppConfig,
    options: Options,
    picker: Option<Picker>,
    media: Option<MediaLink>,
) -> io::Result<()> {
    let custom_client_id = config.uses_custom_client_id();
    // config.toml: keys, theme, and anything in it that couldn't be used.
    let (keys, mut problems) = bindings::Bindings::from_settings(&config.settings.keys);
    bindings::configure(keys);
    problems.extend(
        config
            .settings_problem
            .iter()
            .map(|p| format!("config.toml {p}")),
    );
    let configured_look = config.settings.theme.as_deref().and_then(Look::parse);
    problems.extend(theme_problem(&config.settings));
    let (mut media_updater, mut media_presses) = match media {
        Some((updater, presses)) => (Some(updater), Some(presses)),
        None => (None, None),
    };
    // Problems the background tasks want the person to see.
    let (notice_tx, mut notice_rx) = mpsc::unbounded_channel::<String>();
    let mut scrobbler = start_scrobbler(&config, notice_tx, &mut problems);
    let theme_file = config.paths.theme_file();
    let welcomed_file = config.paths.welcomed_file();
    let videos_off_file = config.paths.videos_off_file();
    let recents_file = config.paths.recents_file();
    let history = history::Store::new(config.paths.history_file(), config.settings.history());
    let mut recorder = history::Recorder::default();
    let keep = media::Keep {
        lyrics: config.paths.lyrics_dir(),
        videos: config.paths.videos_dir(),
    };
    // The song on the Discord profile, when Discord is set up.
    let mut presence = config
        .discord_app_id
        .clone()
        .and_then(crate::presence::Presence::start);
    let (engine, mut engine_events) = engine::spawn(config);
    let (loaded_tx, mut loaded_rx) = mpsc::unbounded_channel();
    // Ghostty and kitty inflate compressed images; others may not.
    let compress = speaks_kitty_graphics(&|name: &str| std::env::var(name).ok());
    let draws_shapes = draws_shapes(|name| std::env::var(name).ok());
    view::configure_pills(draws_shapes);
    headline::configure(draws_shapes);
    let media = Media::new(loaded_tx, picker, compress, keep);
    if let Some(protocol) = media.graphics_protocol() {
        log::info!("drawing covers with the {protocol} graphics protocol");
    }
    let mut app = App::new(
        custom_client_id,
        media.covers_enabled(),
        options.paint_background,
    );
    app.look = options
        .look
        .or(configured_look)
        .unwrap_or_else(|| Look::load(&theme_file));
    app.graphics = media.graphics_protocol().is_some();
    app.cover_blocks_overlays = matches!(media.graphics_protocol(), Some("sixel" | "iTerm2"));
    app.logo_animated = !app.cover_blocks_overlays;
    app.bars_source = options.bars;
    app.videos_on = !videos_off_file.exists();
    app.recents = load_recents(&recents_file);
    app.history_on = history.is_on();
    app.set_listens(history.load());
    app.welcome_pending = should_welcome(&welcomed_file);
    // Listens to the computer's sound while Wave shows (Linux).
    let mut listener: Option<spectrum::Listener> = None;
    let mut listen_failed = false;
    // Kitty graphics keep the logo's gaps clear, so the landscape shows
    // through; the others need the background painted in.
    let logo_background = (options.paint_background && app.cover_blocks_overlays)
        .then(|| theme::Theme::new(theme::DEFAULT_ACCENT, true).base());
    let mut input = EventStream::new();
    let mut redraw = true;

    loop {
        if redraw {
            // One synchronized update per frame: the terminal shows the
            // whole frame at once (text, covers and freed images together),
            // so nothing tears or flickers. Terminals without it ignore it.
            let now = Instant::now();
            let mut out = io::stdout();
            let _ = queue!(out, BeginSynchronizedUpdate);
            terminal.draw(|frame| view::draw(frame, &mut app, now))?;
            // Free the terminal's copies of images Ember no longer shows.
            let freed = kitty::take_freed();
            if !freed.is_empty() {
                let _ = out.write_all(freed.as_bytes());
            }
            let _ = execute!(out, EndSynchronizedUpdate);
        }
        if let Some(job) = app.wanted_encoding() {
            media.encode_cover(job.url, job.cover, job.size, job.from);
        }
        for job in app.wanted_art() {
            media.encode_art(job);
        }
        if let Some(job) = app.wanted_video() {
            media.load_video(job);
        }
        if let Some(size) = app.wanted_logo_encoding() {
            media.encode_logo(size, logo_background, app.logo_animated);
        }

        let wake = app.next_wake(Instant::now());
        redraw = true;
        tokio::select! {
            event = input.next() => match event {
                Some(Ok(event)) => redraw = on_input(&mut app, event),
                Some(Err(e)) => log::warn!("terminal input error: {e}"),
                // stdin closed: nothing more can happen.
                None => break,
            },
            event = engine_events.recv() => match event {
                Some(event) => app.on_engine(event, Instant::now()),
                None => break,
            },
            Some(loaded) = loaded_rx.recv() => app.on_loaded(loaded, Instant::now()),
            Some(control) = recv_opt(&mut media_presses) => {
                app.on_media_control(control, Instant::now());
            }
            Some(text) = notice_rx.recv() => app.problem(text, Instant::now()),
            _ = sleep_opt(wake) => app.on_tick(Instant::now()),
        }
        // Take everything else that's already waiting (a held key, a burst
        // of mouse events, several engine updates) before drawing once, so
        // the screen never falls behind the keyboard.
        for _ in 0..MAX_BATCH {
            let mut more = false;
            // Polled with this task's own waker (not a no-op one): crossterm
            // keeps the first waker it is given for its wake-up thread.
            let ready = tokio::select! {
                biased;
                event = input.next() => Some(event),
                () = std::future::ready(()) => None,
            };
            if let Some(Some(Ok(event))) = ready {
                redraw |= on_input(&mut app, event);
                more = true;
            }
            if let Ok(event) = engine_events.try_recv() {
                app.on_engine(event, Instant::now());
                redraw = true;
                more = true;
            }
            if let Ok(loaded) = loaded_rx.try_recv() {
                app.on_loaded(loaded, Instant::now());
                redraw = true;
                more = true;
            }
            if !more {
                break;
            }
        }

        for effect in app.take_effects() {
            match effect {
                Effect::Engine(command) => engine.send(command),
                Effect::FetchCover(url) => media.fetch_cover(url),
                Effect::FetchLyrics(track) => media.fetch_lyrics(track),
                Effect::OpenUrl(url) => {
                    tokio::task::spawn_blocking(move || {
                        if let Err(e) = open::that_detached(&url) {
                            log::warn!("could not open browser: {e}");
                        }
                    });
                }
                Effect::Copy(text) => copy_to_clipboard(&text),
                Effect::SetTitle(title) => {
                    let _ = execute!(io::stdout(), SetTitle(title));
                }
                Effect::MarkWelcomed => {
                    let path = welcomed_file.clone();
                    tokio::task::spawn_blocking(move || mark_welcomed(&path));
                }
                Effect::SaveVideos(on) => {
                    let path = videos_off_file.clone();
                    tokio::task::spawn_blocking(move || save_switch(&path, !on));
                }
                Effect::SaveRecents(items) => {
                    let path = recents_file.clone();
                    tokio::task::spawn_blocking(move || save_recents(&path, &items));
                }
                Effect::SaveListens(listens) => {
                    let history = history.clone();
                    tokio::task::spawn_blocking(move || history.append(&listens));
                }
                Effect::SaveLook(look) => {
                    let path = theme_file.clone();
                    tokio::task::spawn_blocking(move || look.save(&path));
                }
            }
        }
        let now = Instant::now();
        if let Some(presence) = presence.as_mut() {
            show_on_discord(presence, &app.playback, now);
        }
        if let Some(updater) = media_updater.as_mut() {
            updater.show(media_state(&app, now));
        }
        if let Some(scrobbler) = scrobbler.as_mut() {
            scrobbler.observe(&app.playback, now);
        }
        if history.is_on()
            && let Some(listen) = observe(&mut recorder, &app.playback, now)
        {
            app.add_listens(vec![listen]);
        }
        // Problems in config.toml, once the player is on screen (the
        // sign-in screen has its own messages).
        if !problems.is_empty() && app.in_player() {
            app.problem(std::mem::take(&mut problems).join(" · "), now);
        }
        if app.wants_to_listen() {
            if listener.is_none() && !listen_failed {
                listener = spectrum::Listener::start();
                listen_failed = listener.is_none();
                app.heard = listener.as_ref().map(spectrum::Listener::heard);
            }
        } else if listener.take().is_some() {
            app.heard = None;
        }
        if app.quitting() {
            break;
        }
    }

    for effect in app.take_effects() {
        if let Effect::SaveListens(listens) = effect {
            history.append(&listens);
        }
    }
    // The song playing now counts too.
    if let Some(listen) = recorder.finish() {
        history.append(&[listen]);
    }
    // Let the engine disconnect cleanly, but never hang on the way out.
    engine.send(engine::Command::Shutdown);
    let deadline = tokio::time::Instant::now() + QUIT_GRACE;
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, engine_events.recv()).await {
        if matches!(event, Event::Stopped) {
            break;
        }
    }
    Ok(())
}

/// Let the listening history see what plays. A song that's loading isn't
/// over yet.
fn observe(
    recorder: &mut history::Recorder,
    playback: &playback::Playback,
    now: Instant,
) -> Option<history::Listen> {
    use playback::PlayStatus;
    if playback.status == PlayStatus::Loading {
        return None;
    }
    recorder.observe(
        playback.track.as_ref(),
        playback.status == PlayStatus::Playing,
        playback.position(now),
        now,
        crate::presence::unix_ms() / 1000,
    )
}

/// The lists last played from Ember.
fn load_recents(path: &std::path::Path) -> Vec<engine::CatalogItem> {
    std::fs::read(path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

fn save_recents(path: &std::path::Path, items: &[engine::CatalogItem]) {
    let result = serde_json::to_vec_pretty(items)
        .map_err(io::Error::other)
        .and_then(|text| {
            path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            std::fs::write(path, text)
        });
    if let Err(e) = result {
        log::warn!("could not save the lists played last: {e}");
    }
}

/// Remember a switch as a file that's there or not.
fn save_switch(path: &std::path::Path, on: bool) {
    let result = if on {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, ""))
    } else {
        std::fs::remove_file(path).or_else(|e| match e.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(e),
        })
    };
    if let Err(e) = result {
        log::warn!("could not save {}: {e}", path.display());
    }
}

/// How covers will be drawn in this terminal, as far as its environment
/// tells (for `ember doctor`; the player may also ask the terminal).
pub fn graphics_guess() -> &'static str {
    use ratatui_image::picker::ProtocolType;
    let var = |k: &str| std::env::var(k).ok();
    if std::env::var_os("TMUX").is_some() {
        return "asked at start (inside tmux)";
    }
    match known_protocol(var) {
        Some(ProtocolType::Kitty) => "kitty graphics (sharpest)",
        Some(ProtocolType::Iterm2) => "iTerm2 images",
        Some(ProtocolType::Sixel) => "sixel",
        Some(ProtocolType::Halfblocks) => "half blocks",
        None if cfg!(windows) && windows_terminal(var) => "sixel (Windows Terminal)",
        None if cfg!(windows) => "half blocks (use Windows Terminal for real covers)",
        None => "asked at start; half blocks if the terminal doesn't answer",
    }
}

/// The release whose "what's new" Ember shows once.
const WELCOME_RELEASE: &str = "3.0";

/// Whether this release's "what's new" hasn't been shown yet.
fn should_welcome(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path).map_or(true, |seen| seen.trim() != WELCOME_RELEASE)
}

fn mark_welcomed(path: &std::path::Path) {
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(path, format!("{WELCOME_RELEASE}\n")));
    if let Err(e) = result {
        log::warn!("could not save the welcome marker: {e}");
    }
}

/// Tell Discord what plays. A song that's loading keeps the old status, so
/// it doesn't blink between songs.
fn show_on_discord(
    presence: &mut crate::presence::Presence,
    playback: &playback::Playback,
    now: Instant,
) {
    use playback::PlayStatus;
    let playing = match (playback.status, &playback.track) {
        (PlayStatus::Loading, _) => return,
        (PlayStatus::Playing, Some(track)) => Some(crate::presence::NowPlaying {
            uri: track.uri.clone(),
            title: track.title.clone(),
            artists: track.artist_line(),
            album: track.album.clone(),
            cover_url: track
                .art_url
                .clone()
                .filter(|url| url.starts_with("https://")),
            started_ms: crate::presence::unix_ms() - i64::from(playback.position(now)),
            duration_ms: track.duration_ms,
        }),
        _ => None,
    };
    presence.show(playing);
}

/// What the system's media controls should show.
fn media_state(app: &App, now: Instant) -> media_controls::State {
    use media_controls::{Song, State, Status};
    use playback::PlayStatus;
    let playback = &app.playback;
    let status = match (playback.status, &playback.track) {
        (_, None) => Status::Stopped,
        (PlayStatus::Playing | PlayStatus::Loading, _) => Status::Playing,
        (PlayStatus::Paused, _) => Status::Paused,
        _ => Status::Stopped,
    };
    State {
        song: playback.track.as_ref().map(|t| Song {
            uri: t.uri.clone(),
            title: t.title.clone(),
            artists: t.artists.clone(),
            album: t.album.clone(),
            art_url: t.art_url.clone(),
            duration_ms: t.duration_ms,
        }),
        status,
        position_ms: playback.position(now),
        at: now,
        volume: playback.volume,
        shuffle: playback.shuffle,
        repeat: playback.repeat,
        ember_plays: app
            .devices
            .iter()
            .any(|d| d.is_active && d.name == crate::config::DEVICE_NAME),
    }
}

/// Feeds Last.fm what plays.
struct Scrobbler {
    tracker: crate::lastfm::Tracker,
    events: mpsc::UnboundedSender<crate::lastfm::Event>,
}

impl Scrobbler {
    fn observe(&mut self, playback: &playback::Playback, now: Instant) {
        use playback::PlayStatus;
        if playback.status == PlayStatus::Loading {
            return;
        }
        let track = playback.track.as_ref().map(|t| crate::lastfm::Track {
            uri: t.uri.clone(),
            artist: t.artists.first().cloned().unwrap_or_default(),
            title: t.title.clone(),
            album: t.album.clone(),
            duration_ms: t.duration_ms,
        });
        // Last.fm needs an artist; podcasts without one aren't scrobbled.
        let track = track.filter(|t| !t.artist.is_empty() && !t.title.is_empty());
        let playing = playback.status == PlayStatus::Playing;
        let unix_now = crate::presence::unix_ms() / 1000;
        for event in self.tracker.observe(
            track.as_ref(),
            playing,
            playback.position(now),
            now,
            unix_now,
        ) {
            let _ = self.events.send(event);
        }
    }
}

/// Start Last.fm scrobbling when config.toml and `ember lastfm login`
/// have set it up.
fn start_scrobbler(
    config: &AppConfig,
    notices: mpsc::UnboundedSender<String>,
    problems: &mut Vec<String>,
) -> Option<Scrobbler> {
    use crate::lastfm::{self, Setup};
    let settings = &config.settings.lastfm;
    match lastfm::setup(settings, &config.paths.lastfm_file()) {
        Setup::NoApiAccount | Setup::Paused => None,
        Setup::NotSignedIn => {
            problems.push("Last.fm: run `ember lastfm login` once to start scrobbling".into());
            None
        }
        Setup::On(session) => {
            let (api_key, secret) = settings.credentials()?;
            let http = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("Ember/", env!("CARGO_PKG_VERSION")))
                .build()
                .ok()?;
            let client = lastfm::Client::new(http, api_key, secret);
            let (events, rx) = mpsc::unbounded_channel();
            tokio::spawn(lastfm::run(
                client,
                session,
                config.paths.lastfm_queue_file(),
                rx,
                notices,
            ));
            Some(Scrobbler {
                tracker: lastfm::Tracker::default(),
                events,
            })
        }
    }
}

/// Wait for the next press, or forever when there are no media controls.
async fn recv_opt<T>(rx: &mut Option<mpsc::UnboundedReceiver<T>>) -> Option<T> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// What's wrong with the theme and keys in config.toml, for `ember doctor`.
pub fn settings_problems(settings: &crate::settings::Settings) -> Vec<String> {
    let (_, mut problems) = bindings::Bindings::from_settings(&settings.keys);
    problems.extend(theme_problem(settings));
    problems
}

fn theme_problem(settings: &crate::settings::Settings) -> Option<String> {
    let name = settings.theme.as_deref()?;
    Look::parse(name).is_none().then(|| {
        let names: Vec<&str> = Look::ALL.iter().map(|l| l.name()).collect();
        format!(
            "config.toml: no theme called '{name}' (try {})",
            names.join(", ").to_lowercase()
        )
    })
}

/// Events taken at once before a redraw.
const MAX_BATCH: usize = 256;

/// Pass terminal input on. Returns whether it can change the screen: mouse
/// movement without a button, key releases and focus changes don't.
fn on_input(app: &mut App, event: crossterm::event::Event) -> bool {
    use crossterm::event::{Event as E, KeyEventKind, MouseEventKind};
    let visible = match &event {
        E::Mouse(m) => !matches!(m.kind, MouseEventKind::Moved),
        E::Key(k) => k.kind != KeyEventKind::Release,
        E::FocusGained | E::FocusLost => false,
        _ => true,
    };
    app.on_terminal(event, Instant::now());
    visible
}

/// The image renderer for `mode`. `None` turns covers off.
///
/// Terminals that are known from their environment (Ghostty, kitty, WezTerm,
/// iTerm2, foot) are set up without querying, because the query reads stdin
/// on a background thread that can swallow the first key press when a
/// terminal doesn't answer. Unknown terminals are asked.
fn make_picker(mode: ImageMode) -> Option<Picker> {
    use ratatui_image::picker::ProtocolType;
    let wanted = match mode {
        ImageMode::Off => return None,
        ImageMode::Blocks => return Some(Picker::halfblocks()),
        ImageMode::Kitty => Some(ProtocolType::Kitty),
        ImageMode::Sixel => Some(ProtocolType::Sixel),
        ImageMode::Iterm2 => Some(ProtocolType::Iterm2),
        ImageMode::Auto => {
            let in_tmux = std::env::var_os("TMUX").is_some();
            let known = (!in_tmux)
                .then(|| known_protocol(|k| std::env::var(k).ok()))
                .flatten();
            // Windows consoles don't reliably pass the terminal's answer
            // back, and the unanswered query would swallow a key press.
            // Windows Terminal (1.22, early 2025, and newer) draws sixel
            // with a fixed 10 x 20 pixel cell, scaled to its font, so it
            // needs no query; the old console gets half blocks.
            if known.is_none() && cfg!(windows) {
                if windows_terminal(|k| std::env::var(k).ok()) {
                    let mut picker = Picker::halfblocks();
                    picker.set_protocol_type(ProtocolType::Sixel);
                    log::info!("image protocol: Sixel (Windows Terminal), font 10x20");
                    return Some(picker);
                }
                return Some(Picker::halfblocks());
            }
            known
        }
    };
    let picker = match wanted {
        Some(protocol) => {
            #[allow(deprecated)] // The replacement always queries stdin.
            let mut picker = Picker::from_fontsize(font_size());
            picker.set_protocol_type(protocol);
            picker
        }
        None => Picker::from_query_stdio()
            .inspect_err(|e| log::info!("terminal graphics query failed: {e}"))
            .unwrap_or_else(|_| Picker::halfblocks()),
    };
    log::info!(
        "image protocol: {:?}, font {:?}",
        picker.protocol_type(),
        picker.font_size()
    );
    Some(picker)
}

/// The image protocol a terminal is known to support, from its environment.
fn known_protocol(
    var: impl Fn(&str) -> Option<String>,
) -> Option<ratatui_image::picker::ProtocolType> {
    use ratatui_image::picker::ProtocolType;
    let term = var("TERM").unwrap_or_default();
    let program = var("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    if speaks_kitty_graphics(&var) {
        Some(ProtocolType::Kitty)
    } else if program == "iterm.app" || program == "wezterm" || var("WEZTERM_EXECUTABLE").is_some()
    {
        Some(ProtocolType::Iterm2)
    } else if term.starts_with("foot") || var("KONSOLE_VERSION").is_some() {
        // Konsole speaks kitty graphics but not its Unicode placeholders,
        // which Ember draws with, so it gets sixel.
        Some(ProtocolType::Sixel)
    } else {
        None
    }
}

/// Whether this is Windows Terminal, which sets `WT_SESSION` in every tab.
fn windows_terminal(var: impl Fn(&str) -> Option<String>) -> bool {
    var("WT_SESSION").is_some_and(|v| !v.is_empty())
}

/// The cell size in pixels, from the terminal's reported window size.
fn font_size() -> ratatui_image::FontSize {
    match crossterm::terminal::window_size() {
        Ok(w) if w.columns > 0 && w.rows > 0 && w.width > 0 && w.height > 0 => {
            ratatui_image::FontSize::new((w.width / w.columns).max(1), (w.height / w.rows).max(1))
        }
        // Typical cell proportions when the terminal doesn't say.
        _ => ratatui_image::FontSize::new(10, 20),
    }
}

/// Terminals that draw half circles and sextant blocks themselves, whatever
/// the font: pills get round ends and headlines smoother letters. Elsewhere
/// Ember sticks to blocks every font has.
fn draws_shapes(var: impl Fn(&str) -> Option<String>) -> bool {
    let program = var("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    if var("TMUX").is_some() && program == "tmux" {
        return false;
    }
    speaks_kitty_graphics(&var)
        || matches!(program.as_str(), "wezterm" | "iterm.app")
        || var("WEZTERM_EXECUTABLE").is_some()
        || windows_terminal(var)
}

/// Whether the environment names a terminal with kitty graphics.
fn speaks_kitty_graphics(var: &impl Fn(&str) -> Option<String>) -> bool {
    let term = var("TERM").unwrap_or_default();
    let program = var("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    term.contains("ghostty")
        || term.contains("kitty")
        || program == "ghostty"
        || program == "kitty"
        || var("GHOSTTY_RESOURCES_DIR").is_some()
        || var("KITTY_WINDOW_ID").is_some()
}

/// Copy to the clipboard: with the system tool when there is one (pbcopy,
/// wl-copy, xclip, clip on Windows), and always with the OSC 52 escape sequence, which also
/// works over SSH.
fn copy_to_clipboard(text: &str) {
    use base64::Engine as _;
    let owned = text.to_owned();
    std::thread::spawn(move || {
        let tools: &[(&str, &[&str])] = &[
            ("pbcopy", &[]),
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            #[cfg(windows)]
            ("clip.exe", &[]),
        ];
        for (tool, args) in tools {
            let child = std::process::Command::new(tool)
                .args(*args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            if let Ok(mut child) = child {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(owned.as_bytes());
                }
                if child.wait().is_ok_and(|s| s.success()) {
                    return;
                }
            }
        }
    });
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    let mut out = io::stdout();
    let _ = write!(out, "\x1b]52;c;{encoded}\x07");
    let _ = out.flush();
}

async fn sleep_opt(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_encodes_for_kitty_graphics() {
        use ratatui::layout::Size;
        use ratatui_image::{Resize, picker::ProtocolType};
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let size = Size::new(32, 16);
        let protocol = picker
            .new_protocol(
                logo::image(&logo::frames()[0], None),
                size,
                Resize::Scale(Some(image::imageops::FilterType::Nearest)),
            )
            .expect("kitty encoding");
        assert_eq!(protocol.size(), size);
    }

    #[test]
    fn recognises_kitty_graphics_terminals() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(speaks_kitty_graphics(&env(&[("TERM", "xterm-ghostty")])));
        assert!(speaks_kitty_graphics(&env(&[("TERM_PROGRAM", "ghostty")])));
        assert!(speaks_kitty_graphics(&env(&[("TERM", "xterm-kitty")])));
        assert!(!speaks_kitty_graphics(&env(&[("TERM", "xterm-256color")])));
        assert!(!speaks_kitty_graphics(&env(&[])));
        use ratatui_image::picker::ProtocolType;
        assert_eq!(
            known_protocol(env(&[("TERM_PROGRAM", "ghostty")])),
            Some(ProtocolType::Kitty)
        );
        assert_eq!(
            known_protocol(env(&[("TERM_PROGRAM", "iTerm.app")])),
            Some(ProtocolType::Iterm2)
        );
        assert_eq!(
            known_protocol(env(&[("TERM", "foot")])),
            Some(ProtocolType::Sixel)
        );
        assert_eq!(
            known_protocol(env(&[("KONSOLE_VERSION", "250402")])),
            Some(ProtocolType::Sixel)
        );
        assert_eq!(known_protocol(env(&[("TERM", "xterm-256color")])), None);
        assert!(windows_terminal(env(&[("WT_SESSION", "6c1b-41f2")])));
        assert!(!windows_terminal(env(&[("WT_SESSION", "")])));
        assert!(!windows_terminal(env(&[])));
    }
}
