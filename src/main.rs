// Without this a console window would open next to the editor on Windows.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::process::ExitCode;

use clap::Parser;
use textforge::app::App;
use textforge::cli::Launch;
use textforge::paths::Paths;
use textforge::settings::{OpenIn, Settings};
use textforge::{platform, session};

fn main() -> ExitCode {
    platform::attach_console();
    let mut launch = Launch::parse();
    // Another window may run in a different folder.
    for file in &mut launch.files {
        *file = std::path::absolute(&*file).unwrap_or_else(|_| file.clone());
    }
    if launch.register || launch.unregister {
        let result = if launch.register { platform::register() } else { platform::unregister() };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("textforge: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let paths = Paths::new(launch.data_dir.clone());
    let (settings, problem) = Settings::load(&paths.settings());
    let in_tab = settings.files.open_in == OpenIn::Tab && !launch.new_window;
    if in_tab && !launch.files.is_empty() && session::hand_over(&paths.sessions(), &launch.files, launch.line) {
        return ExitCode::SUCCESS;
    }
    textforge::logging::start(&paths.state);
    match App::open_window(paths, settings, problem, launch) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error}");
            platform::show_error(&format!("TextForge cannot open its window.\n\n{error}"));
            ExitCode::FAILURE
        }
    }
}
