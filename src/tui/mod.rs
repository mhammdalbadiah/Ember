//! Ember's terminal player.
//!
//! One async loop owns the terminal. It waits for terminal input, engine
//! events, background results and timers, updates [`app::App`], carries out
//! the effects it asks for, and redraws only when something changed.

mod app;
mod color;
mod input;
mod lyrics;
mod media;
mod palette;
mod playback;
mod theme;
mod view;

use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

use crossterm::{
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        EventStream,
    },
    execute,
    terminal::SetTitle,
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
};

/// How long to let the engine shut down cleanly when quitting.
const QUIT_GRACE: Duration = Duration::from_millis(1500);

/// How the player draws.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Show album covers.
    pub covers: bool,
    /// Paint Ember's own background instead of keeping the terminal's.
    pub paint_background: bool,
    pub mouse: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            covers: true,
            paint_background: true,
            mouse: true,
        }
    }
}

/// Run the player until the user quits.
pub fn run(config: AppConfig, options: Options) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ember-ui")
        .enable_all()
        .build()?;
    let mut terminal = ratatui::init();
    if options.mouse {
        let _ = execute!(io::stdout(), EnableMouseCapture);
    }
    let _ = execute!(io::stdout(), EnableBracketedPaste);

    // Ask the terminal which image protocol it speaks before reading input.
    let picker = options.covers.then(|| {
        Picker::from_query_stdio()
            .inspect_err(|e| log::info!("terminal graphics query failed ({e}); using half blocks"))
            .unwrap_or_else(|_| Picker::halfblocks())
    });

    let result = runtime.block_on(event_loop(&mut terminal, config, options, picker));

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
) -> io::Result<()> {
    let custom_client_id = config.uses_custom_client_id();
    let (engine, mut engine_events) = engine::spawn(config);
    let (loaded_tx, mut loaded_rx) = mpsc::unbounded_channel();
    let media = Media::new(loaded_tx, picker);
    if let Some(protocol) = media.graphics_protocol() {
        log::info!("drawing covers with the {protocol} graphics protocol");
    }
    let mut app = App::new(
        custom_client_id,
        media.covers_enabled(),
        options.paint_background,
    );
    app.cover_blocks_overlays = matches!(media.graphics_protocol(), Some("sixel" | "iTerm2"));
    let mut input = EventStream::new();

    loop {
        // Every pass follows an event or timer that may have changed the
        // screen; ratatui only sends the cells that differ.
        let now = Instant::now();
        terminal.draw(|frame| view::draw(frame, &mut app, now))?;
        if let Some((url, cover, size)) = app.wanted_encoding() {
            media.encode_cover(url, cover, size);
        }

        let wake = app.next_wake(now);
        tokio::select! {
            event = input.next() => match event {
                Some(Ok(event)) => app.on_terminal(event, Instant::now()),
                Some(Err(e)) => log::warn!("terminal input error: {e}"),
                // stdin closed: nothing more can happen.
                None => break,
            },
            event = engine_events.recv() => match event {
                Some(event) => app.on_engine(event, Instant::now()),
                None => break,
            },
            Some(loaded) = loaded_rx.recv() => app.on_loaded(loaded, Instant::now()),
            _ = sleep_opt(wake) => app.on_tick(Instant::now()),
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
            }
        }
        if app.quitting() {
            break;
        }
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

/// Copy with the OSC 52 escape sequence, which works over SSH too.
fn copy_to_clipboard(text: &str) {
    use base64::Engine as _;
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
