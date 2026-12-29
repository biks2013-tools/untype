//! Port of Sources/UntypeCore/UntypeEventLogFile.swift

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;

use crate::swift_compat;

/// Appends the native UI's session and diagnostic events to
/// `~/.tool-agents/untype/events.log`, so a failure can be traced after the
/// app was quit or relaunched (the in-app Events list lives in memory only).
/// Only lines without dictated text are persisted: `session.*`,
/// `diagnostic.*`, `prompts.*` and `ready:`; transcripts and protocol events
/// never reach the file. The file rotates to `events.log.1` past 1 MB.
///
/// PORT-NOTE: Swift writes on a serial `DispatchQueue`. Here each log file
/// has one thread that takes the entries in the order they were appended;
/// it ends when the value is dropped, after writing what is pending.
pub struct UntypeEventLogFile {
    pub url: PathBuf,
    queue: Mutex<Option<mpsc::Sender<Job>>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

enum Job {
    Write(String),
    Sync(mpsc::Sender<()>),
}

impl UntypeEventLogFile {
    pub const PERSISTED_PREFIXES: [&'static str; 4] = ["session.", "diagnostic.", "prompts.", "ready:"];
    pub const MAX_BYTES: i64 = 1_000_000;

    pub fn new(url: impl Into<PathBuf>) -> Self {
        let url = url.into();
        let (sender, receiver) = mpsc::channel::<Job>();
        let path = url.clone();
        let worker = std::thread::Builder::new()
            .name("untype.events-log".to_string())
            .spawn(move || {
                for job in receiver {
                    match job {
                        Job::Write(entry) => {
                            let _ = Self::write(&path, &entry);
                        }
                        Job::Sync(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
            .ok();
        Self { url, queue: Mutex::new(Some(sender)), worker: Mutex::new(worker) }
    }

    /// Swift `userFile(home:)`; the default `home` is `untype_home_directory()`.
    pub fn user_file(home: &Path) -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&swift_compat::appending_path_component(home, ".tool-agents"), "untype"),
            "events.log",
        )
    }

    pub fn should_persist(line: &str) -> bool {
        Self::PERSISTED_PREFIXES.iter().any(|prefix| swift_compat::has_prefix(line, prefix))
    }

    /// Swift `append(_:)` with the date at its default, now.
    pub fn append(&self, line: &str) {
        self.append_at(line, jiff::Timestamp::now());
    }

    /// Swift `append(_:at:)`.
    pub fn append_at(&self, line: &str, date: jiff::Timestamp) {
        if !Self::should_persist(line) {
            return;
        }
        let entry = format!(
            "{} {}\n",
            swift_compat::iso8601_internet_date_time_fractional(date),
            line.replace('\n', " ")
        );
        if let Some(queue) = self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
            let _ = queue.send(Job::Write(entry));
        }
    }

    /// Waits for pending writes (tests, quit).
    pub fn flush(&self) {
        let (done, wait) = mpsc::channel();
        let sent = match self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
            Some(queue) => queue.send(Job::Sync(done)).is_ok(),
            None => false,
        };
        if sent {
            let _ = wait.recv();
        }
    }

    fn write(url: &Path, entry: &str) -> Result<(), swift_compat::CocoaError> {
        let directory = swift_compat::deleting_last_path_component(url);
        swift_compat::create_directory(&directory, true, None)?;
        // `attributesOfItem` does not follow a link.
        if let Ok(metadata) = std::fs::symlink_metadata(url)
            && metadata.len() as i64 + entry.len() as i64 > Self::MAX_BYTES
        {
            let rotated = PathBuf::from(format!("{}.1", swift_compat::path_string(url)));
            // Swift `try? removeItem(at:)` removes a file or a whole folder.
            if std::fs::symlink_metadata(&rotated).is_ok_and(|existing| existing.is_dir()) {
                let _ = std::fs::remove_dir_all(&rotated);
            } else {
                let _ = std::fs::remove_file(&rotated);
            }
            swift_compat::move_item(url, &rotated)?;
        }
        if !swift_compat::file_exists(url) {
            let _ = swift_compat::create_file(url, b"", Some(0o600));
        }
        let mut handle = swift_compat::open_for_writing(url)?;
        // FileHandle: seekToEnd, then write.
        use std::io::Seek as _;
        let wrote = handle.seek(std::io::SeekFrom::End(0)).and_then(|_| handle.write_all(entry.as_bytes()));
        wrote.map_err(swift_compat::CocoaError::other)
    }
}

impl Drop for UntypeEventLogFile {
    fn drop(&mut self) {
        // Closing the channel lets the thread finish what is pending and end.
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(worker) = self.worker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            let _ = worker.join();
        }
    }
}
