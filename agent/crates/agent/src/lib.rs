//! Records every packet the client sends and receives into a session file in `sessions/` of the game folder.

mod capture;
mod frame;
mod logging;
mod managed;
mod recorder;
mod startup;
mod targets;

use std::ffi::c_void;
use std::thread;

use windows::Win32::Foundation::{HINSTANCE, TRUE};
use windows::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};
use windows::core::BOOL;

const THREAD_NAME: &str = "silverwolf-agent";

#[unsafe(no_mangle)]
extern "system" fn DllMain(_module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        start();
    }

    if reason == DLL_PROCESS_DETACH {
        recorder::flush_on_exit();
    }

    TRUE
}

fn start() {
    let spawned = thread::Builder::new().name(THREAD_NAME.to_owned()).spawn(startup::run);

    if spawned.is_err() {
        logging::report_without_log("the agent thread could not start");
    }
}
