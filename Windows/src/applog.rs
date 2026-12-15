//! The app's log file and panic record.
//!
//! A release build has no console (`windows_subsystem = "windows"`), so what `tracing` wrote to
//! stderr went nowhere and a failure left no trace. Everything logged now also goes to
//! `<data>/logs/entrelinhas.log`, which is kept small: when it passes `MAX_BYTES` it becomes
//! `entrelinhas.1.log` (the one before that is dropped). A panic is written there too, with
//! where it happened, before the default hook runs.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tracing_subscriber::fmt::MakeWriter;

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const LOG_FILE: &str = "entrelinhas.log";
pub const OLD_LOG_FILE: &str = "entrelinhas.1.log";

struct Sink {
    dir: PathBuf,
    file: Option<File>,
    written: u64,
}

impl Sink {
    fn open(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        let path = dir.join(LOG_FILE);
        let written = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut sink = Sink { dir: dir.to_path_buf(), file: None, written };
        if written >= MAX_BYTES {
            sink.rotate();
        } else {
            sink.file = OpenOptions::new().create(true).append(true).open(&path).ok();
        }
        sink
    }

    fn rotate(&mut self) {
        self.file = None;
        let path = self.dir.join(LOG_FILE);
        let old = self.dir.join(OLD_LOG_FILE);
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&path, &old);
        self.file = OpenOptions::new().create(true).append(true).open(&path).ok();
        self.written = 0;
    }

    fn write(&mut self, buf: &[u8]) {
        if self.written >= MAX_BYTES {
            self.rotate();
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(buf).is_ok() {
                self.written += buf.len() as u64;
            }
        }
    }
}

static SINK: OnceLock<Arc<Mutex<Sink>>> = OnceLock::new();

/// Opens the log file in `logs_dir`. Safe to call once; later calls keep the first file.
pub fn open(logs_dir: &Path) {
    let _ = SINK.set(Arc::new(Mutex::new(Sink::open(logs_dir))));
}

/// Where the log is, once opened.
pub fn log_dir() -> Option<PathBuf> {
    SINK.get().map(|s| s.lock().unwrap_or_else(|e| e.into_inner()).dir.clone())
}

fn write_to_file(buf: &[u8]) {
    if let Some(sink) = SINK.get() {
        sink.lock().unwrap_or_else(|e| e.into_inner()).write(buf);
    }
}

/// Writes one line straight to the file, for moments when `tracing` may not be usable (a panic).
pub fn write_line(line: &str) {
    let stamp = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f");
    write_to_file(format!("{stamp} {line}\n").as_bytes());
    if let Some(sink) = SINK.get() {
        if let Some(file) = sink.lock().unwrap_or_else(|e| e.into_inner()).file.as_mut() {
            let _ = file.flush();
        }
    }
}

/// `tracing` writer: stderr (a console, when there is one) and the log file.
#[derive(Clone, Copy, Default)]
pub struct Tee;

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let _ = io::stderr().write_all(buf);
        write_to_file(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let _ = io::stderr().flush();
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Tee {
    type Writer = Tee;

    fn make_writer(&'a self) -> Self::Writer {
        Tee
    }
}

/// Records a panic (message, place, thread) in the log before the default hook prints it.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "sem mensagem".to_string());
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "lugar desconhecido".to_string());
        let thread = std::thread::current();
        write_line(&format!(
            "PANIC thread={} at {place}: {message}",
            thread.name().unwrap_or("sem nome")
        ));
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_log_becomes_the_old_one_and_a_fresh_one_starts() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LOG_FILE), vec![b'x'; MAX_BYTES as usize]).unwrap();
        let mut sink = Sink::open(dir.path());
        sink.write(b"new line\n");
        drop(sink);
        assert_eq!(fs::read(dir.path().join(LOG_FILE)).unwrap(), b"new line\n");
        assert_eq!(fs::metadata(dir.path().join(OLD_LOG_FILE)).unwrap().len(), MAX_BYTES);
    }

    #[test]
    fn lines_are_appended_across_openings() {
        let dir = tempfile::tempdir().unwrap();
        Sink::open(dir.path()).write(b"one\n");
        Sink::open(dir.path()).write(b"two\n");
        assert_eq!(fs::read(dir.path().join(LOG_FILE)).unwrap(), b"one\ntwo\n");
    }
}
