//! Messages. The clicker has no window of its own, so it also keeps them in log.txt.
use std::{fs::File, io::Write, path::Path, sync::Mutex};

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// Starts a new log.txt.
#[allow(dead_code)]
pub fn open(path: &Path) { *FILE.lock().unwrap() = File::create(path).ok(); }

pub fn say(text: &str) {
    println!("{text}");
    if let Some(f) = FILE.lock().unwrap().as_mut() { let _ = writeln!(f, "{text}\r"); }
}

#[macro_export]
macro_rules! say { ($($t:tt)*) => { $crate::log::say(&format!($($t)*)) } }
