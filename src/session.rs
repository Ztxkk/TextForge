//! Keeps open documents over restarts and crashes. Unsaved text is written while the user works.
//!
//! Every window has a folder of its own with a lock file. A window that starts takes over all folders that nobody
//! has locked, so documents of closed or crashed windows come back.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use ropey::Rope;
use serde::{Deserialize, Serialize};

use crate::encoding::{self, LineEnding, TextEncoding};
use crate::file_io::{DiskStamp, write_atomic};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedView {
    pub anchor: usize,
    pub head: usize,
    pub line: usize,
    pub part: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub path: Option<PathBuf>,
    pub name: Option<String>,
    pub pinned: bool,
    pub formatted: bool,
    pub encoding: String,
    pub line_ending: LineEnding,
    pub stamp: Option<DiskStamp>,
    /// The file with the unsaved text. `None` if the document is the same as its file.
    pub content: Option<String>,
    pub views: [SavedView; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub size: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
    pub maximized: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: [usize; 2],
    pub split: Option<String>,
    pub window: WindowState,
    /// The window was closed and nothing has to be restored after a crash.
    pub closed: bool,
}

const FILE: &str = "session.json";

/// The folder of this window.
pub struct Slot {
    pub folder: PathBuf,
    _lock: File,
}

fn lock(folder: &Path) -> Option<File> {
    fs::create_dir_all(folder).ok()?;
    let file = File::options().write(true).create(true).truncate(false).open(folder.join("lock")).ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock) => None,
        // Some network folders have no locks. One window is then assumed to be alone.
        Err(TryLockError::Error(_)) => Some(file),
    }
}

impl Slot {
    /// Takes a free folder and returns what the free folders hold. With `fresh` nothing is taken over.
    pub fn open(sessions: &Path, fresh: bool) -> io::Result<(Self, Vec<(PathBuf, Session)>)> {
        fs::create_dir_all(sessions)?;
        let mut free = Vec::new();
        let mut folders: Vec<PathBuf> =
            fs::read_dir(sessions)?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        folders.sort();
        for folder in folders {
            if let Some(lock) = lock(&folder) {
                free.push(Self { folder, _lock: lock });
            }
        }
        let read = |slot: &Self| -> Option<(PathBuf, Session)> {
            let bytes = fs::read(slot.folder.join(FILE)).ok()?;
            Some((slot.folder.clone(), serde_json::from_slice(&bytes).ok()?))
        };
        if fresh {
            // A window that starts empty must not take the documents of another one.
            if let Some(empty) = free.into_iter().find(|slot| read(slot).is_none_or(|(_, s)| s.tabs.is_empty())) {
                return Ok((empty, Vec::new()));
            }
        } else if !free.is_empty() {
            let sessions = free.iter().filter_map(read).collect();
            return Ok((free.swap_remove(0), sessions));
        }
        for i in 0.. {
            let folder = sessions.join(format!("{i:04}"));
            if !folder.join(FILE).exists()
                && let Some(lock) = lock(&folder)
            {
                return Ok((Self { folder, _lock: lock }, Vec::new()));
            }
        }
        unreachable!("there is always another number")
    }

    /// Removes the folders whose documents now belong to this window. Call it after the first save.
    pub fn adopt(&self, others: &[PathBuf]) {
        for folder in others.iter().filter(|f| **f != self.folder) {
            _ = fs::remove_dir_all(folder);
        }
    }
}

/// Size and place of the window that was used last.
pub fn last_window(sessions: &Path) -> Option<WindowState> {
    let files = fs::read_dir(sessions).ok()?.flatten().map(|e| e.path().join(FILE));
    let newest = files.max_by_key(|f| fs::metadata(f).and_then(|m| m.modified()).ok())?;
    serde_json::from_slice::<Session>(&fs::read(newest).ok()?).ok().map(|s| s.window)
}

/// The unsaved text of a tab.
pub fn read_content(folder: &Path, name: &str) -> io::Result<Rope> {
    // The name comes from a file that could have been changed.
    if name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid name"));
    }
    Rope::from_reader(io::BufReader::new(File::open(folder.join(name))?))
}

pub struct Snapshot {
    pub session: Session,
    /// Name and text of all unsaved documents. The name changes with the text.
    pub contents: Vec<(String, Rope)>,
}

/// Writes snapshots in the background, one after the other.
pub struct Writer {
    sender: Option<Sender<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn new(folder: PathBuf) -> Self {
        let (sender, receiver) = channel::<Snapshot>();
        let thread = thread::spawn(move || {
            while let Ok(mut snapshot) = receiver.recv() {
                // Only the newest state matters.
                while let Ok(newer) = receiver.try_recv() {
                    snapshot = newer;
                }
                if let Err(error) = write(&folder, &snapshot) {
                    log::error!("session: {error}");
                }
            }
        });
        Self { sender: Some(sender), thread: Some(thread) }
    }

    pub fn send(&self, snapshot: Snapshot) {
        if let Some(sender) = &self.sender {
            _ = sender.send(snapshot);
        }
    }

    /// Waits until everything is on disk.
    pub fn finish(&mut self) {
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.finish();
    }
}

fn write(folder: &Path, snapshot: &Snapshot) -> io::Result<()> {
    for (name, rope) in &snapshot.contents {
        let path = folder.join(name);
        if path.exists() {
            continue;
        }
        let temp = path.with_extension("tmp");
        let mut file = io::BufWriter::new(File::create(&temp)?);
        encoding::encode(rope, TextEncoding::UTF8, LineEnding::Lf, &mut file).map_err(io::Error::other)?;
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        fs::rename(&temp, &path)?;
    }
    write_atomic(&folder.join(FILE), &serde_json::to_vec_pretty(&snapshot.session)?)?;
    // The session no longer mentions older texts.
    for entry in fs::read_dir(folder)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = name.ends_with(".txt") || name.ends_with(".tmp");
        if old && !snapshot.contents.iter().any(|(n, _)| *n == name) {
            _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Files for a window that is already open

/// Asks a running window to open files. Returns `false` if there is none or if it does not react.
pub fn hand_over(sessions: &Path, files: &[PathBuf], line: Option<usize>) -> bool {
    let Ok(entries) = fs::read_dir(sessions) else { return false };
    // The window that was used last wrote its lock file last.
    let mut windows: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|folder| folder.join("lock").exists() && lock(folder).is_none())
        .collect();
    windows.sort_by_key(|f| fs::metadata(f.join("active")).and_then(|m| m.modified()).ok());
    let Some(folder) = windows.pop() else { return false };
    crate::platform::allow_foreground();
    let request = folder.join("inbox").join(format!("{}.json", std::process::id()));
    let content = serde_json::to_vec(&Request { files: files.to_vec(), line, quit: false }).unwrap_or_default();
    if write_atomic(&request, &content).is_err() {
        return false;
    }
    for _ in 0..150 {
        thread::sleep(std::time::Duration::from_millis(20));
        if !request.exists() {
            return true;
        }
    }
    // Whoever removes the file first has the job.
    fs::remove_file(&request).is_err()
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub files: Vec<PathBuf>,
    pub line: Option<usize>,
    /// Close the window.
    pub quit: bool,
}

/// Asks all other windows to close.
pub fn quit_others(sessions: &Path, own: &Path) {
    let Ok(entries) = fs::read_dir(sessions) else { return };
    for folder in entries.flatten().map(|e| e.path()).filter(|f| f != own) {
        if folder.join("lock").exists() && lock(&folder).is_none() {
            let request = Request { quit: true, ..Default::default() };
            let content = serde_json::to_vec(&request).unwrap_or_default();
            _ = write_atomic(&folder.join("inbox").join(format!("{}-quit.json", std::process::id())), &content);
        }
    }
}

pub fn inbox(folder: &Path) -> PathBuf {
    folder.join("inbox")
}

/// Takes the waiting requests.
pub fn receive(folder: &Path) -> Vec<Request> {
    let Ok(entries) = fs::read_dir(inbox(folder)) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let request = serde_json::from_slice(&fs::read(&path).ok()?).ok();
            fs::remove_file(&path).ok()?;
            request
        })
        .collect()
}

/// Remembers which window was used last.
pub fn mark_active(folder: &Path) {
    _ = fs::write(folder.join("active"), "");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(content: Option<&str>) -> SavedTab {
        SavedTab { content: content.map(Into::into), encoding: "utf-8".into(), ..Default::default() }
    }

    fn save(slot: &Slot, tabs: Vec<SavedTab>, contents: &[(&str, &str)]) {
        let mut writer = Writer::new(slot.folder.clone());
        let contents = contents.iter().map(|(n, t)| ((*n).into(), Rope::from_str(t))).collect();
        writer.send(Snapshot { session: Session { tabs, ..Default::default() }, contents });
        writer.finish();
    }

    #[test]
    fn unsaved_text_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let (slot, found) = Slot::open(dir.path(), false).unwrap();
        assert!(found.is_empty());
        save(&slot, vec![tab(Some("1-1.txt"))], &[("1-1.txt", "old")]);
        save(&slot, vec![tab(Some("1-2.txt"))], &[("1-2.txt", "grün\r\n")]);
        assert!(!slot.folder.join("1-1.txt").exists());
        drop(slot);
        let (_slot, found) = Slot::open(dir.path(), false).unwrap();
        let (folder, session) = &found[0];
        let name = session.tabs[0].content.as_deref().unwrap();
        assert_eq!(read_content(folder, name).unwrap().to_string(), "grün\r\n");
        assert!(read_content(folder, "../secret").is_err());
    }

    #[test]
    fn windows_do_not_share_a_folder_and_crashed_ones_are_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let (first, _) = Slot::open(dir.path(), false).unwrap();
        let (second, found) = Slot::open(dir.path(), false).unwrap();
        assert!(first.folder != second.folder && found.is_empty());
        save(&first, vec![tab(None)], &[]);
        save(&second, vec![tab(None), tab(None)], &[]);
        let folders = [first.folder.clone(), second.folder.clone()];
        drop((first, second));
        // A new empty window leaves both alone.
        let (fresh, found) = Slot::open(dir.path(), true).unwrap();
        assert!(found.is_empty() && !folders.contains(&fresh.folder));
        drop(fresh);
        let (slot, found) = Slot::open(dir.path(), false).unwrap();
        assert_eq!(found.iter().map(|(_, s)| s.tabs.len()).sum::<usize>(), 3);
        slot.adopt(&found.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>());
        assert_eq!(folders.iter().filter(|f| f.exists()).count(), 1);
    }

    #[test]
    fn files_are_handed_to_the_running_window() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![PathBuf::from("a b.txt")];
        assert!(!hand_over(dir.path(), &files, None));
        let (slot, _) = Slot::open(dir.path(), false).unwrap();
        let folder = slot.folder.clone();
        let window = thread::spawn(move || {
            for _ in 0..500 {
                let requests = receive(&folder);
                if !requests.is_empty() {
                    return requests;
                }
                thread::sleep(std::time::Duration::from_millis(5));
            }
            Vec::new()
        });
        assert!(hand_over(dir.path(), &files, Some(7)));
        assert_eq!(window.join().unwrap(), [Request { files, line: Some(7), quit: false }]);
    }

    #[test]
    fn a_damaged_session_does_not_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let (slot, _) = Slot::open(dir.path(), false).unwrap();
        fs::write(slot.folder.join(FILE), "{").unwrap();
        drop(slot);
        assert!(Slot::open(dir.path(), false).unwrap().1.is_empty());
    }
}
