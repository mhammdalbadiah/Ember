use std::process::ExitCode;

use ember::{cli, config::AppConfig, logging};

fn main() -> ExitCode {
    let config = AppConfig::load();
    // Logs go to a file only: writing to the terminal would garble the player.
    let log_file = logging::init(&config.paths.log_dir);
    logging::install_panic_hook();
    log::info!(
        "Ember {} starting (log: {})",
        env!("CARGO_PKG_VERSION"),
        log_file
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "none".into())
    );
    if config.uses_custom_client_id() {
        log::info!("using a custom Spotify client ID");
    }
    cli::main(config)
}
