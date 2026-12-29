//! How the settings window starts, stops and watches the clicker.
use std::ptr::null;
use windows_sys::Win32::{Foundation::*, System::Threading::*};

pub const INSTANCE: &str = "PumpClickerSingleInstance";
const STOP: &str = "PumpClickerStop";
const RESUME: &str = "PumpClickerResume";
const RUNNING: &str = "PumpClickerRunning";

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Name shared by both programs. PUMP_TEST keeps test copies apart from the real one.
pub fn shared(name: &str) -> Vec<u16> { wide(&format!("{name}{}", std::env::var("PUMP_TEST").unwrap_or_default())) }

/// The clicker's side. The first two handles wake it up.
#[allow(dead_code)]
pub struct Control { pub wake: [HANDLE; 2], running: HANDLE }

#[allow(dead_code)]
impl Control {
    pub fn new() -> Self {
        let event = |name: &str, stays_set: i32| unsafe { CreateEventW(null(), stays_set, 0, shared(name).as_ptr()) };
        Control { wake: [event(STOP, 0), event(RESUME, 0)], running: event(RUNNING, 1) }
    }

    pub fn show_running(&self, on: bool) { unsafe { if on { SetEvent(self.running); } else { ResetEvent(self.running); } } }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status { Stopped, Paused, Running }

fn with_event(name: &str, act: impl Fn(HANDLE) -> bool) -> bool {
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE, 0, shared(name).as_ptr());
        if h.is_null() { return false; }
        let result = act(h);
        CloseHandle(h);
        result
    }
}

#[allow(dead_code)]
pub fn status() -> Status {
    let is_set = |h| unsafe { WaitForSingleObject(h, 0) == WAIT_OBJECT_0 };
    if !with_event(RUNNING, |_| true) { Status::Stopped } else if with_event(RUNNING, is_set) { Status::Running } else { Status::Paused }
}

#[allow(dead_code)]
pub fn stop() -> bool { with_event(STOP, |h| unsafe { SetEvent(h) != 0 }) }

/// Resumes a paused clicker, or starts the one next to this program.
#[allow(dead_code)]
pub fn start() -> Result<(), String> {
    match status() {
        Status::Running => return Ok(()),
        Status::Paused => { with_event(RESUME, |h| unsafe { SetEvent(h) != 0 }); return Ok(()); }
        Status::Stopped => {}
    }
    // Versions without Start and Stop still hold this.
    let older = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, shared(INSTANCE).as_ptr()) };
    if !older.is_null() {
        unsafe { CloseHandle(older); }
        return Err("An older clicker is already running. Quit it with its own shortcut first.".into());
    }
    let me = std::env::current_exe().unwrap_or_default();
    let Some(exe) = ["OrangeDuck Image Clicker.exe", "orangeduck-image-clicker.exe"].map(|n| me.with_file_name(n)).into_iter().find(|p| p.exists()) else {
        return Err("\"OrangeDuck Image Clicker.exe\" must be in the same folder as this program.".into());
    };
    std::process::Command::new(exe).spawn().map(|_| ()).map_err(|e| format!("Could not start: {e}"))
}
