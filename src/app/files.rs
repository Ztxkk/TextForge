//! Opening, saving and closing documents, and the session.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{fs, thread};

use egui::{Context, ViewportCommand};

use super::{App, Done, History, Page, Picked, Split, describe};
use crate::cli::Launch;
use crate::documents::{Document, External, Loading, SMALL, is_markdown};
use crate::editor::buffer::{Buffer, Edit, EditKind, Selection, Selections, line_start};
use crate::editor::edit::Cursors;
use crate::editor::view::{Reveal, Scroll};
use crate::encoding::{EncodeError, TextEncoding};
use crate::file_io::{self, DiskStamp, SaveError};
use crate::i18n::{t, tf};
use crate::session::{self, SavedTab, SavedView, Session, Slot, Snapshot, Writer};
use crate::settings::{ExternalChange, StartMode};
use crate::ui::dialogs::Dialog;

/// Files above this size are read in the background.
const LOAD_AT_ONCE: u64 = 2 * 1024 * 1024;

/// More than this needs a lot of memory, so the user is asked first.
const VERY_LARGE: u64 = 1024 * 1024 * 1024;

const MAX_RECENT: usize = 20;
const MAX_CLOSED: usize = 20;

impl App {
    // -----------------------------------------------------------------------------------------
    // Opening

    /// Opens a file in a new tab, or shows the tab that already has it.
    pub fn open_path(&mut self, path: &Path, line: Option<usize>) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        if let Some(index) = self.docs.iter().position(|d| d.path.as_deref().is_some_and(|p| same_file(p, &path))) {
            self.activate(index);
            if let Some(line) = line {
                self.go_to(index, line, 0, 0);
            }
            return;
        }
        match fs::metadata(&path) {
            Ok(meta) if meta.len() > VERY_LARGE => {
                self.dialog = Some(Dialog::LargeFile { path, size: meta.len(), line });
            }
            Ok(_) => self.load_new(path, line),
            Err(error) => self.notice_error(tf("notice.cannot-open", &[&path.display(), &describe(&error)])),
        }
    }

    pub fn load_new(&mut self, path: PathBuf, line: Option<usize>) {
        let current = self.current_index();
        let index = if self.docs.get(current).is_some_and(Document::is_blank) { current } else { self.new_tab() };
        self.activate(index);
        self.docs[index].path = Some(path.clone());
        self.docs[index].forget_cached();
        let doc = self.docs[index].id;
        self.load(doc, path, line, None, false);
    }

    /// Reads a file into a document. `reload` keeps the undo history.
    fn load(&mut self, doc: u64, path: PathBuf, line: Option<usize>, forced: Option<TextEncoding>, reload: bool) {
        let fallback = self.settings.legacy_encoding();
        let size = fs::metadata(&path).map_or(0, |m| m.len());
        if size <= LOAD_AT_ONCE {
            let result = file_io::load(&path, forced, fallback, &mut |_| true);
            self.loaded(doc, path, line, reload, result);
            return;
        }
        let loading =
            Loading { read: Arc::new(AtomicU64::new(0)), total: size, cancel: Arc::new(AtomicBool::new(false)) };
        if let Some(d) = self.doc(doc) {
            d.loading = Some(loading.clone());
        }
        let outbox = self.outbox.clone();
        thread::spawn(move || {
            let mut shown = 0;
            let result = file_io::load(&path, forced, fallback, &mut |read| {
                loading.read.store(read, Ordering::Relaxed);
                if read.abs_diff(shown) > size / 50 {
                    shown = read;
                    outbox.ctx.request_repaint();
                }
                !loading.cancel.load(Ordering::Relaxed)
            });
            outbox.send(Done::Loaded { doc, path, line, reload, result });
        });
    }

    pub(super) fn loaded(
        &mut self,
        doc: u64,
        path: PathBuf,
        line: Option<usize>,
        reload: bool,
        result: std::io::Result<file_io::Loaded>,
    ) {
        let open_formatted = self.settings.editing.formatting && self.settings.editing.open_formatted;
        let Some(index) = self.index_of(doc) else { return };
        let d = &mut self.docs[index];
        d.loading = None;
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                if !reload {
                    self.remove_tab(index);
                }
                if error.kind() != std::io::ErrorKind::Interrupted {
                    self.notice_error(tf("notice.cannot-open", &[&path.display(), &describe(&error)]));
                }
                return;
            }
        };
        if reload {
            d.reload(loaded);
        } else {
            d.set_loaded(path.clone(), loaded);
            d.formatted = open_formatted && is_markdown(&path) && d.can_be_formatted();
            self.append_log_time(index);
            self.remember(&path);
        }
        if let Some(line) = line {
            self.go_to(index, line.saturating_sub(1), 0, 0);
        }
    }

    /// Files that start with `.LOG` get the current time at the end, like in Notepad.
    fn append_log_time(&mut self, index: usize) {
        let time = self.date_time();
        let doc = &mut self.docs[index];
        let rope = doc.buffer.rope();
        if rope.len_lines() == 0 || rope.line(0).to_string().trim_end_matches(['\r', '\n']) != ".LOG" {
            return;
        }
        let end = rope.len_chars();
        let starts_line = rope.chars_at(end).reversed().next() == Some('\n');
        let text = format!("{}{time}\n", if starts_line { "" } else { "\n" });
        let len = text.chars().count();
        doc.buffer.apply(&[Edit::insert(end, text)], EditKind::Other, &Selections::default());
        doc.views[0].cursors.set(Selection::caret(end + len));
        doc.views[0].show_cursor(Reveal::Nearest);
    }

    fn remember(&mut self, path: &Path) {
        if self.settings.files.recent_files {
            self.history.recent.retain(|p| p != path);
            self.history.recent.insert(0, path.to_owned());
            self.history.recent.truncate(MAX_RECENT);
        }
    }

    /// Reads the file of a document again, with another encoding if one is given.
    pub fn reload(&mut self, doc: u64, encoding: Option<TextEncoding>) {
        if let Some(path) = self.doc(doc).and_then(|d| d.path.clone()) {
            self.load(doc, path, None, encoding, true);
        }
    }

    /// Moves the cursor of a document. `line` and `column` count from zero.
    pub fn go_to(&mut self, index: usize, line: usize, column: usize, len: usize) {
        let view = self.focus;
        let doc = &mut self.docs[index];
        let rope = doc.buffer.rope();
        let start = (line_start(rope, line.min(rope.len_lines() - 1)) + column).min(rope.len_chars());
        let end = (start + len).min(rope.len_chars());
        doc.views[view].cursors.set(Selection::new(start, end));
        doc.views[view].show_cursor(Reveal::Center);
        self.refocus = true;
    }

    /// Opens files that another TextForge handed over.
    pub(super) fn receive_files(&mut self, ctx: &Context) {
        let Some(slot) = &self.slot else { return };
        for request in session::receive(&slot.folder) {
            if request.quit {
                self.run_exit(ctx);
                continue;
            }
            for (i, path) in request.files.iter().enumerate() {
                self.open_path(path, if i == 0 { request.line } else { None });
            }
            if request.files.is_empty() {
                self.new_tab();
            }
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Changes by other programs

    pub(super) fn files_changed(&mut self, paths: &[PathBuf]) {
        let touched = self
            .docs
            .iter()
            .any(|d| d.path.as_ref().is_some_and(|p| paths.iter().any(|q| p.file_name() == q.file_name())));
        if touched {
            self.check_files();
        }
    }

    /// Compares all open files with their state on disk.
    pub(super) fn check_files(&mut self) {
        let mut reload = Vec::new();
        for doc in &mut self.docs {
            let (Some(path), Some(stamp)) = (&doc.path, doc.stamp) else { continue };
            if doc.loading.is_some() || doc.saving {
                continue;
            }
            let state = match DiskStamp::of(path) {
                Ok(now) if now == stamp => External::Same,
                Ok(_) => External::Changed,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => External::Deleted,
                Err(_) => continue,
            };
            if state == External::Changed && !doc.is_modified() {
                // Saving a file twice in a row, or restoring it, does not change the text.
                if self.settings.files.external_change == ExternalChange::Reload {
                    reload.push(doc.id);
                    continue;
                }
            }
            doc.external = state;
        }
        for id in reload {
            self.reload(id, None);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Saving

    /// Saves a document. Asks for a name or for confirmation where that is needed.
    pub fn save(&mut self, doc: u64, frame: Option<&eframe::Frame>) {
        let Some(d) = self.doc(doc) else { return };
        let Some(path) = d.path.clone() else { return self.pick_save_path(doc, frame) };
        if d.loading.is_some() || d.saving {
            return;
        }
        if d.lossy && d.buffer.is_modified() {
            self.dialog = Some(Dialog::Lossy { doc });
            return;
        }
        let on_disk = DiskStamp::of(&path).ok();
        if on_disk.is_some() && on_disk != d.stamp {
            d.external = External::Changed;
            self.dialog = Some(Dialog::Overwrite { doc });
            return;
        }
        self.save_to(doc, path);
    }

    pub fn pick_save_path(&mut self, doc: u64, frame: Option<&eframe::Frame>) {
        let Some(d) = self.doc(doc) else { return };
        let folder = d.path.as_ref().and_then(|p| p.parent()).map(Path::to_owned);
        let name = d.file_name().unwrap_or_else(|| {
            let title: String =
                d.title().chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { ' ' } else { c }).collect();
            let extension = if d.formatted { "md" } else { "txt" };
            format!("{}.{extension}", title.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.'))
        });
        let mut dialog = rfd::FileDialog::new().set_file_name(&name).set_title(t("command.save-as"));
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        let text = (t("filter.text"), &["txt"][..]);
        let markdown = (t("filter.markdown"), &["md", "markdown"][..]);
        let first = if name.ends_with(".md") { [markdown, text] } else { [text, markdown] };
        for (label, extensions) in first {
            dialog = dialog.add_filter(label, extensions);
        }
        dialog = dialog.add_filter(t("filter.all"), &["*"]);
        self.pick(Picked::SaveAs(doc), dialog, frame);
    }

    /// Writes a document to a path without any further questions.
    pub fn save_to(&mut self, doc: u64, path: PathBuf) {
        let backup = self.settings.backup.clone();
        let outbox = self.outbox.clone();
        let Some(d) = self.doc(doc) else { return };
        let (rope, revision) = d.snapshot();
        let format = (d.encoding, d.line_ending);
        d.saving = true;
        if rope.len_bytes() <= SMALL * 4 {
            let result = file_io::save(&path, &rope, format.0, format.1, &backup);
            self.saved(doc, path, revision, format, result);
        } else {
            thread::spawn(move || {
                let result = file_io::save(&path, &rope, format.0, format.1, &backup);
                outbox.send(Done::Saved { doc, path, revision, format, result });
            });
        }
    }

    pub(super) fn saved(
        &mut self,
        doc: u64,
        path: PathBuf,
        revision: u64,
        format: (TextEncoding, crate::encoding::LineEnding),
        result: Result<DiskStamp, SaveError>,
    ) {
        let Some(d) = self.doc(doc) else { return };
        d.saving = false;
        match result {
            Ok(stamp) => {
                d.mark_saved(path.clone(), revision, format, stamp);
                d.read_only = false;
                self.remember(&path);
                self.closing_saved(doc);
            }
            Err(error) => {
                self.stop_closing();
                match error {
                    SaveError::Encode(EncodeError::Unmappable { character, position }) => {
                        self.dialog = Some(Dialog::Unmappable { doc, path, character, position });
                    }
                    SaveError::Encode(EncodeError::Io(e)) | SaveError::Io(e) => {
                        self.dialog = Some(Dialog::Message {
                            title: t("dialog.save-failed").into(),
                            text: format!("{}\n\n{}", path.display(), describe(&e)),
                        });
                    }
                    SaveError::Backup(e) => {
                        self.dialog = Some(Dialog::Message {
                            title: t("dialog.save-failed").into(),
                            text: tf("dialog.backup-failed", &[&describe(&e)]),
                        });
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Dialogs of the system

    /// Shows a file dialog without blocking the window.
    pub fn pick(&mut self, purpose: Picked, mut dialog: rfd::FileDialog, frame: Option<&eframe::Frame>) {
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let outbox = self.outbox.clone();
        thread::spawn(move || {
            let paths = match purpose {
                Picked::Open => dialog.pick_files(),
                Picked::SaveAs(_) | Picked::ExportTheme(_) => dialog.save_file().map(|p| vec![p]),
                Picked::SearchFolder | Picked::BackupFolder => dialog.pick_folder().map(|p| vec![p]),
                Picked::ImportTheme => dialog.pick_file().map(|p| vec![p]),
            };
            outbox.send(Done::Picked(purpose, paths.unwrap_or_default()));
        });
    }

    pub fn picked(&mut self, purpose: Picked, paths: Vec<PathBuf>) {
        self.refocus = true;
        let Some(first) = paths.first().cloned() else {
            if matches!(purpose, Picked::SaveAs(_)) {
                self.stop_closing();
            }
            return;
        };
        match purpose {
            Picked::Open => paths.iter().for_each(|path| self.open_path(path, None)),
            Picked::SaveAs(doc) => {
                if self.docs.iter().any(|d| d.id != doc && d.path.as_deref().is_some_and(|p| same_file(p, &first))) {
                    self.stop_closing();
                    self.notice_error(t("notice.open-elsewhere"));
                    return;
                }
                self.save_to(doc, first);
            }
            Picked::SearchFolder => self.history.folder = Some(first),
            Picked::BackupFolder => self.settings.backup.folder = Some(first),
            Picked::ImportTheme => match self.themes.import(&first) {
                Ok(id) => {
                    self.settings.appearance.theme = id;
                    self.notice(t("notice.theme-imported"));
                }
                Err(error) => self.notice_error(tf("notice.theme-invalid", &[&error])),
            },
            Picked::ExportTheme(theme) => match fs::write(&first, theme.to_toml()) {
                Ok(()) => self.notice(t("notice.theme-exported")),
                Err(error) => self.notice_error(describe(&error)),
            },
        }
    }

    // -----------------------------------------------------------------------------------------
    // Closing

    /// Closes tabs one after the other and asks about unsaved changes.
    pub fn start_closing(&mut self, mut docs: Vec<u64>) {
        docs.reverse();
        self.closing = docs;
        self.continue_closing();
    }

    pub fn close_tabs(&mut self, filter: impl Fn(usize, &Document) -> bool) {
        let docs = self.docs.iter().enumerate().filter(|(i, d)| filter(*i, d)).map(|(_, d)| d.id).collect();
        self.exit_after_closing = false;
        self.start_closing(docs);
    }

    pub fn stop_closing(&mut self) {
        self.closing.clear();
        self.exit_after_closing = false;
    }

    fn continue_closing(&mut self) {
        while let Some(&id) = self.closing.last() {
            let Some(index) = self.index_of(id) else {
                self.closing.pop();
                continue;
            };
            if self.docs[index].needs_saving() {
                self.activate(index);
                self.dialog = Some(Dialog::SaveChanges { doc: id });
                return;
            }
            self.discard(id);
        }
        if std::mem::take(&mut self.exit_after_closing) {
            self.allow_exit = true;
            self.outbox.ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Closes a tab without saving. It can still be brought back.
    pub fn discard(&mut self, id: u64) {
        self.closing.retain(|i| *i != id);
        if self.exit_after_closing {
            // The window closes in a moment, the tabs may stay until then.
            if let Some(d) = self.doc(id) {
                d.buffer.mark_saved(d.buffer.revision());
            }
            return;
        }
        if let Some(index) = self.index_of(id) {
            let mut doc = self.remove_tab(index);
            if let Some(loading) = &doc.loading {
                loading.cancel.store(true, Ordering::Relaxed);
                return;
            }
            if doc.is_blank() {
                return;
            }
            if !doc.is_modified() && doc.path.is_some() {
                // The file has the text, so it does not have to stay in memory.
                doc.buffer = Buffer::default();
                doc.forget_cached();
            }
            self.closed.push(doc);
            if self.closed.len() > MAX_CLOSED {
                self.closed.remove(0);
            }
        }
    }

    pub fn discard_and_continue(&mut self, id: u64) {
        self.discard(id);
        self.continue_closing();
    }

    fn closing_saved(&mut self, doc: u64) {
        if self.closing.last() == Some(&doc) {
            self.continue_closing();
        }
    }

    pub fn reopen_closed(&mut self) {
        let Some(mut doc) = self.closed.pop() else { return };
        if let Some(path) = doc.path.clone().filter(|_| !doc.is_modified()) {
            return self.open_path(&path, None);
        }
        doc.id = self.new_id();
        self.docs.push(doc);
        self.activate(self.docs.len() - 1);
    }

    // -----------------------------------------------------------------------------------------
    // Session

    pub(super) fn restore(&mut self, launch: &Launch) {
        let continues = self.settings.files.start == StartMode::Continue;
        let (slot, found) = match Slot::open(&self.paths.sessions(), launch.new_window) {
            Ok(result) => result,
            Err(error) => {
                log::error!("sessions: {error}");
                self.notice_error(tf("notice.no-session", &[&describe(&error)]));
                return;
            }
        };
        _ = fs::create_dir_all(session::inbox(&slot.folder));
        session::mark_active(&slot.folder);
        for (folder, session) in &found {
            self.adopted.push(folder.clone());
            // A window that was closed on purpose only comes back if the user wants that.
            if session.closed && !continues {
                continue;
            }
            let first = self.docs.len();
            for tab in &session.tabs {
                // Without the setting only text comes back that a crash would have destroyed.
                if continues || tab.content.is_some() {
                    self.restore_tab(folder, tab);
                }
            }
            let last = self.docs.len().saturating_sub(1);
            if self.docs.len() > first {
                self.active = session.active.map(|i| (first + i).min(last));
                self.split = match session.split.as_deref() {
                    Some("right") => Some(Split::Right),
                    Some("down") => Some(Split::Down),
                    _ => None,
                };
            }
        }
        self.writer = Some(Writer::new(slot.folder.clone()));
        self.slot = Some(slot);
    }

    fn restore_tab(&mut self, folder: &Path, tab: &SavedTab) {
        let id = self.new_id();
        let mut doc = Document::new(id, TextEncoding::from_id(&tab.encoding).unwrap_or_default(), tab.line_ending);
        if let Some(name) = &tab.content {
            let rope = match session::read_content(folder, name) {
                Ok(rope) => rope,
                Err(error) => {
                    let title = tab.path.as_ref().map_or_else(|| name.clone(), |p| p.display().to_string());
                    return self.notice_error(tf("notice.cannot-restore", &[&title, &describe(&error)]));
                }
            };
            doc.buffer = Buffer::new(rope);
            doc.buffer.mark_unsaved();
            doc.path = tab.path.clone();
            doc.stamp = tab.stamp;
        } else if let Some(path) = &tab.path {
            if !path.exists() {
                return self.notice_error(tf("notice.cannot-open", &[&path.display(), &t("error.not-found")]));
            }
            doc.path = Some(path.clone());
        }
        doc.name = tab.name.clone();
        doc.pinned = tab.pinned;
        self.docs.push(doc);
        let index = self.docs.len() - 1;
        if let (None, Some(path)) = (&tab.content, &tab.path) {
            let encoding = TextEncoding::from_id(&tab.encoding);
            self.load(id, path.clone(), None, encoding, false);
        }
        // Loading may have failed and removed the tab again.
        let Some(doc) = self.docs.get_mut(index).filter(|d| d.id == id) else { return };
        doc.formatted = tab.formatted;
        let len = doc.buffer.len();
        for (view, saved) in doc.views.iter_mut().zip(&tab.views) {
            let mut cursors = Cursors::default();
            // Text that is still loading gets its cursor as soon as it is there.
            cursors.set(Selection::new(saved.anchor, saved.head));
            if doc.loading.is_none() {
                cursors.selections.clamp(len);
            }
            view.cursors = cursors;
            view.scroll = Scroll { line: saved.line, part: saved.part, offset: 0.0 };
        }
    }

    fn session(&mut self) -> Snapshot {
        let mut contents = Vec::new();
        let mut tabs = Vec::new();
        for doc in &self.docs {
            let content = (doc.needs_saving() && doc.loading.is_none()).then(|| {
                let (rope, revision) = doc.snapshot();
                let name = format!("{}-{}-{revision}.txt", std::process::id(), doc.id);
                contents.push((name.clone(), rope));
                name
            });
            let views = [0, 1].map(|i| {
                let view = &doc.views[i];
                let s = view.cursors.selections.primary();
                SavedView { anchor: s.anchor, head: s.head, line: view.scroll.line, part: view.scroll.part }
            });
            tabs.push(SavedTab {
                path: doc.path.clone(),
                name: doc.name.clone(),
                pinned: doc.pinned,
                formatted: doc.formatted,
                encoding: doc.encoding.id(),
                line_ending: doc.line_ending,
                stamp: doc.stamp,
                content,
                views,
            });
        }
        let split = self.split.map(|s| if s == Split::Right { "right" } else { "down" }.to_owned());
        let closed = self.exiting;
        Snapshot {
            session: Session { tabs, active: self.active, split, window: self.window.clone(), closed },
            contents,
        }
    }

    /// Writes the session a moment after the last change.
    pub(super) fn save_session(&mut self, ctx: &Context, now: bool) {
        let Some(writer) = self.writer.take() else { return };
        let snapshot = self.session();
        self.writer = Some(writer);
        if self.saved_session.as_ref() == Some(&snapshot.session) {
            self.session_due = None;
            return;
        }
        // Large documents take longer to write, so they are written less often.
        let size: usize = snapshot.contents.iter().map(|(_, r)| r.len_bytes()).sum();
        let delay = Duration::from_millis(1000 + (size / (1024 * 1024)) as u64 * 200);
        let due = *self.session_due.get_or_insert_with(|| Instant::now() + delay);
        if !now && Instant::now() < due {
            ctx.request_repaint_after(due - Instant::now() + Duration::from_millis(10));
            return;
        }
        self.session_due = None;
        self.saved_session = Some(snapshot.session.clone());
        if let Some(writer) = &mut self.writer {
            writer.send(snapshot);
            if !self.adopted.is_empty() {
                // The folders of other windows may only go once their documents are safe here.
                writer.finish();
                if let Some(slot) = &self.slot {
                    slot.adopt(&std::mem::take(&mut self.adopted));
                    self.writer = Some(Writer::new(slot.folder.clone()));
                }
            }
        }
    }

    pub fn clear_history(&mut self) {
        self.history = History { macros: self.history.macros.clone(), ..Default::default() };
        self.notice(t("notice.history-cleared"));
    }

    pub(super) fn run_exit(&mut self, ctx: &Context) {
        self.page = Page::Editor;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Asks every window to close.
    pub(super) fn exit_all(&mut self, ctx: &Context) {
        if let Some(slot) = &self.slot {
            session::quit_others(&self.paths.sessions(), &slot.folder);
        }
        self.run_exit(ctx);
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || (a.file_name().map(|n| n.to_ascii_lowercase()) == b.file_name().map(|n| n.to_ascii_lowercase())
            && matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b))
}
