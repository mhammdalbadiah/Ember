use std::process::ExitCode;

use ember::{cli, config::AppConfig, logging};

fn main() -> ExitCode {
    let config = AppConfig::load();
    logging::install_panic_hook();
    // Logging starts in `cli::main`, once it knows whether the player opens.
    cli::main(config)
}
