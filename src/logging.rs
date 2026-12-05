//! File logging. The terminal belongs to the player, so logs never go there.

use std::{
    fs,
    path::{Path, PathBuf},
};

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
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        log::error!("panic in thread '{name}': {info}");
        if name == "main" {
            default(info);
        }
    }));
}
