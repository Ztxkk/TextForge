//! Warnings and errors go to `textforge.log`, because a window has no console.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use log::{Level, LevelFilter, Log, Metadata, Record};

/// An older log is dropped at the start once it is larger than this.
const MAX_SIZE: u64 = 1024 * 1024;

struct Logger(Mutex<File>);

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Warn
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let mut file = self.0.lock().unwrap_or_else(|e| e.into_inner());
            _ = writeln!(file, "{time} {} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

pub fn start(folder: &Path) {
    let path = folder.join("textforge.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_SIZE) {
        _ = fs::remove_file(&path);
    }
    let file = fs::create_dir_all(folder).and_then(|()| File::options().create(true).append(true).open(&path));
    // The editor works without a log as well.
    let Ok(file) = file else { return };
    if log::set_boxed_logger(Box::new(Logger(Mutex::new(file)))).is_ok() {
        log::set_max_level(LevelFilter::Warn);
        std::panic::set_hook(Box::new(|panic| log::error!("{panic}\n{}", std::backtrace::Backtrace::force_capture())));
    }
}
