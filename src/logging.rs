//! File logging. The terminal belongs to the player, so logs never go there.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// Where this run logs, for the crash message.
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

const LOG_FILE: &str = "ember.log";
const PREVIOUS_LOG_FILE: &str = "ember.previous.log";
const DEFAULT_FILTER: &str = "warn,ember=info,librespot=warn,discord_rich_presence=off";

/// Start logging to `<log_dir>/ember.log`. Set `RUST_LOG` to change the
/// level, e.g. `RUST_LOG=ember=debug,librespot=debug`. Returns the log file
/// path.
///
/// `fresh` (opening the player) starts a new file and keeps the last one as
/// `ember.previous.log`. One-shot commands (`ember next`) add to the current
/// file instead, so they never push the player's log out of the way.
pub fn init(log_dir: &Path, fresh: bool) -> Option<PathBuf> {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| DEFAULT_FILTER.to_owned());
    let mut builder = env_logger::Builder::new();
    builder.parse_filters(&filter);

    let path = log_dir.join(LOG_FILE);
    let file = fs::create_dir_all(log_dir).and_then(|()| {
        if fresh {
            let _ = fs::rename(&path, log_dir.join(PREVIOUS_LOG_FILE));
            fs::File::create(&path)
        } else {
            fs::OpenOptions::new().create(true).append(true).open(&path)
        }
    });

    let logged_to = match file {
        Ok(file) => {
            builder.target(env_logger::Target::Pipe(Box::new(file)));
            let _ = LOG_PATH.set(path.clone());
            Some(path)
        }
        Err(_) => {
            // No log file: drop logs rather than draw over the player.
            builder.target(env_logger::Target::Pipe(Box::new(std::io::sink())));
            None
        }
    };
    let _ = builder.try_init();
    logged_to
}

/// Record panics in the log. Only the main thread's panics also go to the
/// terminal: a background thread that panics (librespot's audio thread when
/// the sound output won't open, say) is handled by Ember, and printing over
/// the player would garble the screen.
///
/// A main-thread panic puts the terminal back (ratatui's own hook leaves
/// mouse capture and bracketed paste on) and prints a short message that
/// says where the details are, instead of Rust's raw dump. Set
/// `RUST_BACKTRACE=1` to get the full dump as well.
/// The thread the player runs on when it isn't the main one (on macOS,
/// where the main thread runs the system's event loop for the media keys).
pub const PLAYER_THREAD: &str = "ember-player";

pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let backtrace = std::backtrace::Backtrace::force_capture();
        log::error!("panic in thread '{name}': {info}\n{backtrace}");
        if name != "main" && name != PLAYER_THREAD {
            return;
        }
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::DisableMouseCapture,
            crossterm::event::DisableBracketedPaste,
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::cursor::Show,
        );
        let _ = crossterm::terminal::disable_raw_mode();
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            default(info);
            return;
        }
        let place = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        eprintln!("\nEmber hit a bug and had to close{place}. Sorry about that.");
        if !what.is_empty() {
            eprintln!("  {what}");
        }
        match LOG_PATH.get() {
            Some(path) => eprintln!("Details are in {}", path.display()),
            None => eprintln!("Run with RUST_BACKTRACE=1 for details."),
        }
        eprintln!("Please report it at https://github.com/mhammdalbadiah/Ember/issues");
    }));
}
