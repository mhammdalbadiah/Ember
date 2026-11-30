//! File logging, so problems can be diagnosed without a terminal.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const LOG_FILE: &str = "ember.log";
const PREVIOUS_LOG_FILE: &str = "ember.previous.log";
const DEFAULT_FILTER: &str = "warn,ember=info,librespot=warn";

/// Start logging to `<log_dir>/ember.log` (the last run is kept as
/// `ember.previous.log`). Set `RUST_LOG` to change the level, e.g.
/// `RUST_LOG=ember=debug,librespot=debug`. Returns the log file path.
pub fn init(log_dir: &Path) -> Option<PathBuf> {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| DEFAULT_FILTER.to_owned());
    let mut builder = env_logger::Builder::new();
    builder.parse_filters(&filter);

    let path = log_dir.join(LOG_FILE);
    let file = fs::create_dir_all(log_dir).and_then(|()| {
        let _ = fs::rename(&path, log_dir.join(PREVIOUS_LOG_FILE));
        fs::File::create(&path)
    });

    let logged_to = match file {
        Ok(file) => {
            builder.target(env_logger::Target::Pipe(Box::new(Tee(file))));
            Some(path)
        }
        Err(_) => None, // stderr only
    };
    let _ = builder.try_init();
    logged_to
}

/// Write to the log file and, for `cargo run`, to stderr too.
struct Tee(fs::File);

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Record panics in the log before the default handler runs.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log::error!(
            "panic in thread '{}': {info}",
            thread.name().unwrap_or("unnamed")
        );
        default(info);
    }));
}
