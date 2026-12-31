//! An open document: its text, its file and how it is shown.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ropey::Rope;

use crate::editor::buffer::{Buffer, Edit, line_end, line_start, map_position};
use crate::editor::edit::{EditCommand, EditOptions, Editor, Navigator};
use crate::editor::view::{Reveal, ViewState};
use crate::encoding::{LineEnding, TextEncoding};
use crate::file_io::{DiskStamp, Loaded};
use crate::formatting::markdown::{MAX_FORMATTED, Markdown};
use crate::i18n::t;

/// The file on disk is no longer the one that was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum External {
    #[default]
    Same,
    Changed,
    Deleted,
}

/// A file that is being read in the background.
#[derive(Clone)]
pub struct Loading {
    pub read: Arc<AtomicU64>,
    pub total: u64,
    pub cancel: Arc<AtomicBool>,
}

impl Loading {
    pub fn fraction(&self) -> f32 {
        (self.read.load(Ordering::Relaxed) as f32 / self.total.max(1) as f32).min(1.0)
    }
}

/// Values that are calculated from the text and stay valid until it changes.
struct Cached<T> {
    revision: Option<u64>,
    value: T,
}

impl<T: Default> Default for Cached<T> {
    fn default() -> Self {
        Self { revision: None, value: T::default() }
    }
}

pub struct Document {
    pub id: u64,
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    /// A name that the user gave the tab.
    pub name: Option<String>,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    /// Encoding and line ending of the file on disk.
    saved_format: (TextEncoding, LineEnding),
    pub stamp: Option<DiskStamp>,
    pub external: External,
    /// The file has bytes that do not fit its encoding. Saving would change them.
    pub lossy: bool,
    pub read_only: bool,
    pub pinned: bool,
    /// Shows Markdown formatted instead of as plain text.
    pub formatted: bool,
    /// One for each half of a split window.
    pub views: [ViewState; 2],
    pub loading: Option<Loading>,
    pub saving: bool,
    /// Matches of the current search, see `App`.
    pub matches: Matches,
    title: Cached<String>,
    markdown: Cached<Arc<Markdown>>,
    pub words: Words,
}

#[derive(Default)]
pub struct Matches {
    /// Which text and which search the ranges belong to.
    pub key: Option<(u64, u64)>,
    pub ranges: Vec<Range<usize>>,
    /// A search in the background, and how to stop it.
    pub running: Option<((u64, u64), Arc<AtomicBool>)>,
}

#[derive(Default)]
pub struct Words {
    pub revision: Option<u64>,
    pub count: usize,
    pub counting: bool,
}

/// Texts up to this size are handled at once, larger ones in the background.
pub const SMALL: usize = 512 * 1024;

pub fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["md", "markdown", "mdown", "mkd"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

impl Document {
    pub fn new(id: u64, encoding: TextEncoding, line_ending: LineEnding) -> Self {
        Self {
            id,
            buffer: Buffer::default(),
            path: None,
            name: None,
            encoding,
            line_ending,
            saved_format: (encoding, line_ending),
            stamp: None,
            external: External::Same,
            lossy: false,
            read_only: false,
            pinned: false,
            formatted: false,
            views: Default::default(),
            loading: None,
            saving: false,
            matches: Matches::default(),
            title: Cached::default(),
            markdown: Cached::default(),
            words: Words::default(),
        }
    }

    /// Takes over the content of a file.
    pub fn set_loaded(&mut self, path: PathBuf, loaded: Loaded) {
        self.buffer = Buffer::new(loaded.text.rope);
        self.path = Some(path);
        self.encoding = loaded.text.encoding;
        self.line_ending = loaded.text.line_ending;
        self.saved_format = (self.encoding, self.line_ending);
        self.lossy = loaded.text.lossy;
        self.read_only = loaded.read_only;
        self.stamp = Some(loaded.stamp);
        self.external = External::Same;
        self.loading = None;
        self.forget_cached();
        let len = self.buffer.len();
        for view in &mut self.views {
            view.cursors.selections.clamp(len);
        }
    }

    /// Takes over the content of a file that has changed, as a step that can be undone.
    pub fn reload(&mut self, loaded: Loaded) {
        let selections = self.views[0].cursors.selections.clone();
        self.buffer.replace_all(loaded.text.rope, &selections);
        self.buffer.mark_saved(self.buffer.revision());
        self.encoding = loaded.text.encoding;
        self.line_ending = loaded.text.line_ending;
        self.saved_format = (self.encoding, self.line_ending);
        self.lossy = loaded.text.lossy;
        self.read_only = loaded.read_only;
        self.stamp = Some(loaded.stamp);
        self.external = External::Same;
        self.loading = None;
        let len = self.buffer.len();
        for view in &mut self.views {
            view.cursors.selections.clamp(len);
        }
    }

    /// A new buffer starts counting revisions again, so cached values have to go.
    pub fn forget_cached(&mut self) {
        self.title = Cached::default();
        self.markdown = Cached::default();
        self.words = Words::default();
        self.matches = Matches::default();
    }

    pub fn mark_saved(&mut self, path: PathBuf, revision: u64, format: (TextEncoding, LineEnding), stamp: DiskStamp) {
        self.buffer.mark_saved(revision);
        self.path = Some(path);
        self.saved_format = format;
        self.stamp = Some(stamp);
        self.external = External::Same;
        self.lossy = false;
        self.saving = false;
        self.title = Cached::default();
    }

    pub fn is_modified(&self) -> bool {
        self.buffer.is_modified() || (self.path.is_some() && (self.encoding, self.line_ending) != self.saved_format)
    }

    /// Whether closing would lose something.
    pub fn needs_saving(&self) -> bool {
        self.is_modified() && !(self.path.is_none() && self.buffer.is_empty())
    }

    /// An empty tab that a file may take over.
    pub fn is_blank(&self) -> bool {
        self.path.is_none() && self.buffer.is_empty() && self.name.is_none() && !self.pinned && self.loading.is_none()
    }

    pub fn file_name(&self) -> Option<String> {
        Some(self.path.as_ref()?.file_name()?.to_string_lossy().into_owned())
    }

    /// The name of the tab: the file, or the first line of a text that was never saved.
    pub fn title(&mut self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let revision = Some(self.buffer.revision());
        if self.title.revision != revision {
            let title = self.file_name().unwrap_or_else(|| {
                let rope = self.buffer.rope();
                let first = (0..rope.len_lines().min(20))
                    .map(|l| {
                        rope.slice(line_start(rope, l)..line_end(rope, l).min(line_start(rope, l) + 60)).to_string()
                    })
                    .find(|l| !l.trim().is_empty());
                let text = first.unwrap_or_default();
                let text = text.trim_start_matches(['#', ' ', '\t']).trim_end();
                if text.is_empty() { t("tab.untitled").to_owned() } else { text.chars().take(40).collect() }
            });
            self.title = Cached { revision, value: title };
        }
        self.title.value.clone()
    }

    pub fn can_be_formatted(&self) -> bool {
        self.buffer.rope().len_bytes() <= MAX_FORMATTED
    }

    /// The styles of the text, if it is shown formatted.
    pub fn markdown(&mut self) -> Option<Arc<Markdown>> {
        if !self.formatted || !self.can_be_formatted() {
            return None;
        }
        let revision = Some(self.buffer.revision());
        if self.markdown.revision != revision {
            let value = Arc::new(Markdown::parse(&self.buffer.rope().to_string()));
            self.markdown = Cached { revision, value };
        }
        Some(self.markdown.value.clone())
    }

    /// Runs a command in one of the views. The other view follows the change.
    pub fn run(&mut self, view: usize, command: &EditCommand, navigator: &dyn Navigator, options: &EditOptions) {
        let mut cursors = std::mem::take(&mut self.views[view].cursors);
        let before = self.buffer.revision();
        let edits = Editor { buffer: &mut self.buffer, cursors: &mut cursors, navigator, options }.run(command);
        self.views[view].cursors = cursors;
        self.after_edit(view, before, &edits);
    }

    /// Like `run`, for changes that are not commands.
    pub fn edit(
        &mut self,
        view: usize,
        navigator: &dyn Navigator,
        options: &EditOptions,
        f: impl FnOnce(&mut Editor) -> Vec<Edit>,
    ) {
        let mut cursors = std::mem::take(&mut self.views[view].cursors);
        let before = self.buffer.revision();
        let edits = f(&mut Editor { buffer: &mut self.buffer, cursors: &mut cursors, navigator, options });
        self.views[view].cursors = cursors;
        self.after_edit(view, before, &edits);
    }

    fn after_edit(&mut self, view: usize, before: u64, edits: &[Edit]) {
        self.views[view].show_cursor(Reveal::Nearest);
        if self.buffer.revision() == before {
            return;
        }
        let len = self.buffer.len();
        let other = &mut self.views[1 - view];
        // Many edits at once would take long to follow one by one.
        if edits.len() < 1000 {
            other.cursors.selections = other.cursors.selections.map(|s| {
                crate::editor::buffer::Selection::new(map_position(s.anchor, edits), map_position(s.head, edits))
            });
        }
        other.cursors.column = None;
        other.cursors.selections.clamp(len);
    }

    /// Replaces the line endings that a mixed file came with.
    pub fn convert_line_endings(&mut self, to: LineEnding) {
        if self.line_ending == LineEnding::Mixed {
            let rope = crate::encoding::unify(self.buffer.rope());
            let selections = self.views[0].cursors.selections.clone();
            self.buffer.replace_all(rope, &selections);
            let len = self.buffer.len();
            self.views.iter_mut().for_each(|v| v.cursors.selections.clamp(len));
        }
        self.line_ending = to;
    }

    pub fn snapshot(&self) -> (Rope, u64) {
        (self.buffer.rope().clone(), self.buffer.revision())
    }
}

/// Words are separated by spaces, as in the word count of Notepad.
pub fn count_words(rope: &Rope) -> usize {
    let (mut count, mut inside) = (0, false);
    for chunk in rope.chunks() {
        for c in chunk.chars() {
            let space = c.is_whitespace();
            count += (!space && !inside) as usize;
            inside = !space;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::buffer::Selection;
    use crate::editor::edit::PlainNavigator;

    fn document(text: &str) -> Document {
        let mut d = Document::new(1, TextEncoding::UTF8, LineEnding::Lf);
        d.buffer = Buffer::new(Rope::from_str(text));
        d
    }

    #[test]
    fn titles_come_from_the_file_or_the_first_line() {
        let mut d = document("\n  # Shopping list\nmilk");
        assert_eq!(d.title(), "Shopping list");
        d.path = Some("/a/b.txt".into());
        d.forget_cached();
        assert_eq!(d.title(), "b.txt");
        d.name = Some("mine".into());
        assert_eq!(d.title(), "mine");
    }

    #[test]
    fn the_other_view_follows_edits() {
        let mut d = document("one\ntwo");
        d.views[1].cursors.set(Selection::caret(5));
        d.run(0, &EditCommand::Insert("abc".into()), &PlainNavigator, &EditOptions::default());
        assert_eq!(d.views[0].cursors.selections.primary().head, 3);
        assert_eq!(d.views[1].cursors.selections.primary().head, 8);
        d.run(1, &EditCommand::Undo, &PlainNavigator, &EditOptions::default());
        assert_eq!(d.buffer.rope().to_string(), "one\ntwo");
    }

    #[test]
    fn a_new_encoding_or_line_ending_counts_as_a_change() {
        let mut d = document("a");
        d.path = Some("a.txt".into());
        assert!(!d.is_modified());
        d.line_ending = LineEnding::Crlf;
        assert!(d.is_modified());
        d.line_ending = LineEnding::Lf;
        d.encoding = TextEncoding::UTF16_LE;
        assert!(d.is_modified());
    }

    #[test]
    fn mixed_line_endings_are_converted_on_request() {
        let mut d = document("a\r\nb\nc");
        d.line_ending = LineEnding::Mixed;
        d.convert_line_endings(LineEnding::Crlf);
        assert_eq!((d.buffer.rope().to_string().as_str(), d.line_ending), ("a\nb\nc", LineEnding::Crlf));
    }

    #[test]
    fn counting_words() {
        assert_eq!(count_words(&Rope::from_str("one two\n three-four  ")), 3);
        assert_eq!(count_words(&Rope::from_str(&"word ".repeat(10_000))), 10_000);
    }
}
