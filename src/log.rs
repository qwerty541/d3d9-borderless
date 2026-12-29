//! The `d3d9_borderless.log` file next to the game executable, overwritten on every launch.

use std::env;
use std::fmt::Arguments;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

const NAME: &str = "d3d9_borderless.log";

/// A normal session has less than a hundred lines. Nobody reads that many, and the file must not
/// fill the disk if a game does something again and again.
pub const LIMIT: u32 = 2000;

struct Log {
    file: File,
    start: Instant,
    lines: u32,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

pub fn init(dir: &Path) {
    // A player without the rights to write into the folder of the game finds the file in the folder
    // for temporary files
    let file = open(dir).or_else(|_| open(&env::temp_dir())).ok();
    *LOG.lock().unwrap() = file.map(|file| Log {
        file,
        start: Instant::now(),
        lines: 0,
    });
}

/// Begins a new file. A launcher in the same folder may have begun one too and go on writing, so
/// every line has to go to the end, wherever that is.
fn open(dir: &Path) -> io::Result<File> {
    let path = dir.join(NAME);
    File::create(&path)?;
    OpenOptions::new().append(true).open(path)
}

pub fn write(line: Arguments) {
    let mut log = LOG.lock().unwrap();
    let Some(log) = log.as_mut().filter(|log| log.lines < LIMIT) else {
        return;
    };
    log.lines += 1;
    log.append(line);
    if log.lines == LIMIT {
        log.append(format_args!(
            "too many lines: only the end of the game gets one more"
        ));
    }
}

/// The last line, if the program ends by itself. There is none after a crash, or if somebody kills it.
///
/// Windows has stopped all other threads by now. If one of them was in the middle of a line, nobody is
/// going to unlock the file any more.
pub fn end() {
    if let Ok(mut log) = LOG.try_lock()
        && let Some(log) = log.as_mut()
    {
        log.append(format_args!("the game has ended"));
    }
}

impl Log {
    fn append(&mut self, line: Arguments) {
        let time = self.start.elapsed().as_secs_f32();
        // In one piece, or the lines of two programs could get mixed up
        let text = format!("[{time:8.3}] {line}\n");
        let _ = self.file.write_all(text.as_bytes());
    }
}

/// Writes a line to the log file, with the time since the DLL was loaded.
#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) };
}
