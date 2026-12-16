use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use il2cpp::Runtime;
use reflector::Reflector;
use session::SessionInfo;

use crate::targets::NetworkTargets;
use crate::{capture, logging, recorder};

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const RUNTIME_TIMEOUT: Duration = Duration::from_secs(600);

/// UnityPlayer fills the function table before it calls `il2cpp_init`, and il2cpp may be called only after that
/// returns, which nothing outside the runtime shows.
const INIT_GRACE: Duration = Duration::from_secs(5);

pub fn run() {
    let Some(game_folder) = game_folder() else {
        return logging::report_without_log("the folder of the game executable is unknown");
    };

    logging::init(&game_folder);

    if let Err(error) = record(&game_folder) {
        log::error!("nothing is recorded: {error:#}");
    }

    idle_forever();
}

fn record(game_folder: &Path) -> Result<()> {
    let runtime = wait_for_runtime()?;

    thread::sleep(INIT_GRACE);
    runtime.attach_current_thread()?;

    let reflector = Reflector::new(&runtime)?;
    let targets = NetworkTargets::find(&reflector)?;
    let game_assembly = runtime.game_assembly();

    targets.log(game_assembly.base());

    let info = SessionInfo {
        started_ms: recorder::now_ms(),
        client_build: Some(game_assembly.image().time_date_stamp()),
    };
    let recording = recorder::start(&game_folder.join(session::SESSIONS_FOLDER), &info)?;

    capture::install(targets)?;
    log::info!("recording to {}", recording.path().display());

    recording.run()
}

fn wait_for_runtime() -> Result<Runtime> {
    let started = Instant::now();

    loop {
        let error = match Runtime::connect() {
            Ok(runtime) => return Ok(runtime),
            Err(error) => error,
        };

        if !error.is_not_ready() || started.elapsed() > RUNTIME_TIMEOUT {
            return Err(error).context("cannot reach the il2cpp runtime");
        }

        thread::sleep(POLL_INTERVAL);
    }
}

fn game_folder() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;

    Some(executable.parent()?.to_path_buf())
}

/// A thread attached to il2cpp stays in its thread list, so this one never exits.
fn idle_forever() -> ! {
    loop {
        thread::park();
    }
}
