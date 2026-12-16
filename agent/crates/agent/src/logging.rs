use std::fs::File;
use std::panic;
use std::path::Path;

use env_logger::Target;
use log::LevelFilter;
use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::HSTRING;

const LOG_FILE: &str = "silverwolf-agent.log";

pub fn init(game_folder: &Path) {
    let path = game_folder.join(LOG_FILE);
    let file = match File::create(&path) {
        Ok(file) => file,
        Err(error) => return report_without_log(&format!("cannot create {}: {error}", path.display())),
    };

    let installed = env_logger::Builder::new()
        .filter_level(LevelFilter::Info)
        .parse_default_env()
        .target(Target::Pipe(Box::new(file)))
        .try_init();

    if installed.is_err() {
        return report_without_log("another logger is installed in the game process");
    }

    panic::set_hook(Box::new(|panic| log::error!("{panic}")));
}

pub fn report_without_log(message: &str) {
    unsafe { OutputDebugStringW(&HSTRING::from(format!("silverwolf agent: {message}"))) };
}
