// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ember::{config::AppConfig, logging, ui};

fn main() -> iced::Result {
    let config = AppConfig::load();
    let log_file = logging::init(&config.paths.log_dir);
    logging::install_panic_hook();
    log::info!(
        "Ember {} starting (log: {})",
        env!("CARGO_PKG_VERSION"),
        log_file
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "stderr".into())
    );
    if config.uses_custom_client_id() {
        log::info!("using custom Spotify client ID from environment");
    }
    ui::run(config)
}
