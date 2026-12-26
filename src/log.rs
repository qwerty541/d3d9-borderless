//! The `d3d9_borderless.log` file next to the game executable, overwritten on every launch.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

static LOG: Mutex<Option<(File, Instant)>> = Mutex::new(None);

pub fn init(dir: &Path) {
    let file = File::create(dir.join("d3d9_borderless.log")).ok();
    *LOG.lock().unwrap() = file.map(|f| (f, Instant::now()));
}

pub fn write(line: std::fmt::Arguments) {
    if let Some((file, start)) = LOG.lock().unwrap().as_mut() {
        let _ = writeln!(file, "[{:8.3}] {line}", start.elapsed().as_secs_f32());
    }
}

/// Writes a line to the log file, with the time since the DLL was loaded.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) };
}
