//! Changing text: commands, search and replace, macros and spelling.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use egui::Context;

use super::{App, Done, MacroStep, PendingCorrection, Results, Source, Split};
use crate::documents::{SMALL, count_words};
use crate::editor::buffer::{Edit, EditKind, Selection, Selections, map_position, word_at};
use crate::editor::edit::{EditCommand, EditOptions, Editor, selected_text};
use crate::editor::lines::{LineOp, line_op};
use crate::editor::view::{Action, Content, Reveal, ViewState, checkable_words};
use crate::i18n::{t, tf};
use crate::search::{self, Matcher};

/// How many searches are remembered.
const MAX_HISTORY: usize = 30;

/// A macro that never reaches the end of the text stops here.
const MAX_REPEATS: usize = 1_000_000;

impl App {
    pub fn edit_options(&self, formatted: bool) -> EditOptions {
        let editing = &self.settings.editing;
        EditOptions {
            tab_width: editing.tab_width,
            insert_spaces: editing.insert_spaces,
            auto_indent: editing.auto_indent,
            continue_lists: formatted && editing.formatting,
            split_column: editing.split_column,
        }
    }

    /// Runs a change in one half of the window, with the rows as they are on screen.
    fn change(&mut self, ctx: &Context, pane: usize, f: impl FnOnce(&mut Editor) -> Vec<Edit>) {
        let index = self.active[pane].min(self.docs.len() - 1);
        let style = self.view_style(ctx);
        let options = self.edit_options(self.docs[index].formatted);
        let doc = &mut self.docs[index];
        if doc.loading.is_some() {
            return;
        }
        let rope = doc.buffer.rope().clone();
        let markdown = doc.markdown();
        let view = ViewState::with_cursors(doc.views[pane].cursors.clone());
        let content = Content {
            rope: &rope,
            revision: doc.buffer.revision(),
            markdown: markdown.as_deref(),
            matches: &[],
            current_match: None,
        };
        let layout = view.layout(ctx, self.pane_rects[pane], &style, &content, true);
        doc.edit(pane, &layout, &options, f);
    }

    /// Runs an edit command and records it if a macro is being recorded.
    pub fn execute(&mut self, ctx: &Context, command: EditCommand) {
        if let Some(steps) = &mut self.recording {
            steps.push(MacroStep::Edit(command.clone()));
        }
        self.execute_in(ctx, self.focus, &command);
    }

    fn execute_in(&mut self, ctx: &Context, pane: usize, command: &EditCommand) {
        if let EditCommand::Lines(op) = command
            && self.lines_in_background(pane, *op)
        {
            return;
        }
        self.change(ctx, pane, |editor| editor.run(command));
        self.find.current = None;
        if self.settings.writing.autocorrect && self.settings.writing.spell_check {
            let ends_word = match command {
                EditCommand::Insert(text) => text.chars().all(|c| !c.is_alphanumeric() && c != '\'' && c != '’'),
                EditCommand::Newline => true,
                _ => false,
            };
            if ends_word {
                self.correct_word_before(ctx, pane);
            }
        }
    }

    /// Sorting and similar work on a large text must not block the window.
    fn lines_in_background(&mut self, pane: usize, op: LineOp) -> bool {
        let index = self.active[pane].min(self.docs.len() - 1);
        let options = self.edit_options(false);
        let doc = &mut self.docs[index];
        let editor = Editor {
            buffer: &mut doc.buffer,
            cursors: &mut doc.views[pane].cursors,
            navigator: &crate::editor::edit::PlainNavigator,
            options: &options,
        };
        let range = editor.line_range(op);
        if range.len() < SMALL * 4 {
            return false;
        }
        let (rope, revision) = doc.snapshot();
        let (id, outbox) = (doc.id, self.outbox.clone());
        self.notice(t("notice.working"));
        thread::spawn(move || {
            let text = rope.slice(range.clone()).to_string();
            let text = line_op(op, &text, options.tab_width, options.split_column);
            outbox.send(Done::Lines { doc: id, revision, range, text });
        });
        true
    }

    /// Applies edits that were calculated for a revision of a document. Newer text wins.
    pub fn apply_edits(&mut self, ctx: &Context, id: u64, revision: u64, edits: Vec<Edit>) {
        let Some(index) = self.index_of(id) else { return };
        if self.docs[index].buffer.revision() != revision {
            return self.notice_error(t("notice.text-changed"));
        }
        let pane = if self.active[self.focus] == index { self.focus } else { 0 };
        let previous = std::mem::replace(&mut self.active[pane], index);
        self.change(ctx, pane, |editor| {
            let selections = editor.cursors.selections.map(|s| {
                // Thousands of edits would take long to follow for every cursor.
                if edits.len() > 100_000 { Selection::caret(0) } else { Selection::caret(map_position(s.head, &edits)) }
            });
            editor.apply_with(edits, EditKind::Other, selections)
        });
        self.active[pane] = previous;
    }

    pub(super) fn finish(&mut self, ctx: &Context, done: Done) {
        match done {
            Done::Picked(purpose, paths) => self.picked(purpose, paths),
            Done::Loaded { doc, path, line, reload, result } => self.loaded(doc, path, line, reload, result),
            Done::Saved { doc, path, revision, format, result } => self.saved(doc, path, revision, format, result),
            Done::Words { doc, revision, count } => {
                if let Some(doc) = self.doc(doc) {
                    doc.words = crate::documents::Words { revision: Some(revision), count, counting: false };
                }
            }
            Done::Matches { doc, key, ranges } => {
                if let Some(doc) = self.doc(doc) {
                    doc.matches.running = None;
                    doc.matches.key = Some(key);
                    doc.matches.ranges = ranges;
                }
            }
            Done::Edits { doc, revision, edits } => {
                let count = edits.len();
                if count > 0 {
                    self.apply_edits(ctx, doc, revision, edits);
                }
                self.notice(tf("notice.replaced", &[&count]));
            }
            Done::Lines { doc, revision, range, text } => {
                let Some(index) = self.index_of(doc) else { return };
                if self.docs[index].buffer.revision() != revision {
                    return self.notice_error(t("notice.text-changed"));
                }
                let pane = if self.active[1] == index && self.focus == 1 { 1 } else { 0 };
                let options = self.edit_options(false);
                let navigator = &crate::editor::edit::PlainNavigator;
                self.docs[index].edit(pane, navigator, &options, |e| e.replace_lines(range, false, text));
                self.notice(t("notice.done"));
            }
            Done::Hits { cancel, group } => {
                let Some(results) = self.results.as_mut().filter(|r| Arc::ptr_eq(&r.cancel, &cancel)) else { return };
                match group {
                    Some((path, hits)) => results.groups.push((Source::File(path), hits)),
                    None => results.running = false,
                }
            }
            Done::FilesChanged(paths) => self.files_changed(&paths),
            Done::Printed(Ok(true)) => self.notice(t("notice.printed")),
            Done::Printed(Ok(false)) => {}
            Done::Printed(Err(error)) => self.notice_error(tf("notice.not-printed", &[&error])),
        }
    }

    /// What the editor widget asked for.
    pub fn act(&mut self, ctx: &Context, pane: usize, action: Action) {
        if self.focus != pane {
            self.focus = pane;
            self.find.current = None;
        }
        match action {
            Action::Edit(command) => self.execute(ctx, command),
            Action::Copy => self.copy(ctx, false),
            Action::Cut => self.copy(ctx, true),
            Action::Drop { to, copy } => self.change(ctx, pane, |editor| editor.drop_selection(to, copy)),
            Action::OpenLink(link) => self.open_link(ctx, &link),
            Action::ToggleTask(at) => {
                self.execute(ctx, EditCommand::Format(crate::formatting::commands::FormatCommand::ToggleTask(at)));
            }
            Action::ContextMenu => {}
        }
    }

    /// Without a selection the whole line is copied.
    pub fn copy(&mut self, ctx: &Context, cut: bool) {
        let pane = self.focus;
        let doc = self.current();
        let selections = &doc.views[pane].cursors.selections;
        let rope = doc.buffer.rope();
        if selections.has_text() {
            let text = selected_text(rope, selections);
            ctx.copy_text(self.for_clipboard(text));
            if cut {
                self.execute(ctx, EditCommand::Delete);
            }
        } else {
            let line = rope.char_to_line(selections.primary().head);
            let text = rope.line(line).to_string().trim_end_matches(['\r', '\n']).to_owned() + "\n";
            ctx.copy_text(self.for_clipboard(text));
            if cut {
                self.execute(ctx, EditCommand::DeleteLine);
            }
        }
    }

    /// Other Windows programs expect Windows line endings.
    fn for_clipboard(&self, text: String) -> String {
        if cfg!(windows) { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text }
    }

    pub fn open_link(&mut self, ctx: &Context, link: &str) {
        let scheme = link.split_once(':').map(|(s, _)| s.to_lowercase());
        match scheme.as_deref() {
            Some("http" | "https" | "mailto") => ctx.open_url(egui::OpenUrl::new_tab(link)),
            // Other schemes could start programs. A path next to the document opens as text.
            _ => {
                let folder = self.current().path.as_ref().and_then(|p| p.parent()).map(PathBuf::from);
                let target = link.split('#').next().unwrap_or_default().replace("%20", " ");
                let path = folder.unwrap_or_default().join(&target);
                if !target.is_empty() && path.is_file() {
                    self.open_path(&path, None);
                } else {
                    self.notice_error(tf("notice.link-not-supported", &[&link]));
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Search

    /// Builds the matcher again after the query has changed.
    pub fn query_changed(&mut self) {
        self.find.generation += 1;
        self.find.current = None;
        self.find.not_found = false;
        self.find.error = None;
        self.find.matcher = None;
        if !self.find.query.text.is_empty() {
            match Matcher::new(&self.find.query) {
                Ok(matcher) => self.find.matcher = Some(Arc::new(matcher)),
                Err(error) => self.find.error = Some(error),
            }
        }
    }

    pub fn open_find(&mut self, replace: bool) {
        let pane = self.focus;
        let doc = self.current();
        let selection = doc.views[pane].cursors.selections.primary();
        let rope = doc.buffer.rope();
        let one_line = rope.char_to_line(selection.start()) == rope.char_to_line(selection.end());
        let text = (!selection.is_empty() && one_line && selection.range().len() < 1000)
            .then(|| rope.slice(selection.range()).to_string());
        // A selection over several lines is a place to search in, not a text to search for.
        self.find.in_selection = (!selection.is_empty() && !one_line && self.find.open).then(|| selection.range());
        if let Some(text) = text {
            self.find.query.text = if self.find.query.regex { regex::escape(&text) } else { text };
            self.query_changed();
        }
        self.find.replace = replace || (self.find.replace && self.find.open);
        self.find.open = true;
        self.find.focus = true;
        self.page = super::Page::Editor;
    }

    pub fn close_find(&mut self) {
        self.find.open = false;
        self.find.in_selection = None;
        self.find.not_found = false;
        self.refocus = true;
    }

    fn remember_search(&mut self) {
        let text = self.find.query.text.clone();
        push_history(&mut self.history.searches, text);
    }

    /// Selects the next or previous match. Continues at the other end of the text.
    pub fn find_step(&mut self, forward: bool) -> bool {
        self.remember_search();
        if let Some(steps) = &mut self.recording {
            steps.push(MacroStep::Find { query: self.find.query.clone(), forward });
        }
        let Some(matcher) = self.find.matcher.clone() else { return false };
        let pane = self.focus;
        let within = self.find.in_selection.clone();
        let doc = self.current();
        let selection = doc.views[pane].cursors.selections.primary();
        let rope = doc.buffer.rope();
        let inside = |r: &Range<usize>| within.as_ref().is_none_or(|w| w.start <= r.start && r.end <= w.end);
        let (first, last) = within.clone().map_or((0, rope.len_chars()), |w| (w.start, w.end));
        let found = if forward {
            // An empty match at the cursor would be found again and again.
            let from = if selection.is_empty() { selection.end() } else { selection.end().max(selection.start() + 1) };
            let next = |from: usize| matcher.next(rope, from.min(rope.len_chars())).filter(|r| inside(r));
            match next(from) {
                Some(r) if r.is_empty() && r.start == selection.head => next(from + 1),
                other => other,
            }
            .or_else(|| next(first))
        } else {
            matcher
                .previous(rope, selection.start())
                .filter(|r| inside(r))
                .or_else(|| matcher.previous(rope, last))
                .filter(|r| inside(r))
        };
        let Some(range) = found else {
            self.find.not_found = true;
            return false;
        };
        doc.views[pane].cursors.set(Selection::new(range.start, range.end));
        doc.views[pane].show_cursor(Reveal::Center);
        self.find.current = Some(range);
        self.find.not_found = false;
        true
    }

    /// Shows the first match from the cursor on while the user types the query.
    pub fn find_while_typing(&mut self) {
        let Some(matcher) = self.find.matcher.clone() else { return };
        let pane = self.focus;
        let within = self.find.in_selection.clone();
        let doc = self.current();
        let start = within.as_ref().map_or(doc.views[pane].cursors.selections.primary().start(), |w| w.start);
        let rope = doc.buffer.rope();
        let found = matcher
            .next(rope, start)
            .or_else(|| matcher.next(rope, 0))
            .filter(|r| within.as_ref().is_none_or(|w| w.start <= r.start && r.end <= w.end));
        if let Some(range) = found {
            doc.views[pane].cursors.set(Selection::new(range.start, range.end));
            doc.views[pane].show_cursor(Reveal::Center);
            self.find.current = Some(range);
        } else {
            self.find.not_found = true;
        }
    }

    /// Replaces the selected match and goes on to the next one.
    pub fn replace_step(&mut self, ctx: &Context) {
        let Some(matcher) = self.find.matcher.clone() else { return };
        push_history(&mut self.history.replacements, self.find.replacement.clone());
        let pane = self.focus;
        let replacement = self.find.replacement.clone();
        let doc = self.current();
        let selection = doc.views[pane].cursors.selections.primary();
        if let Some(edit) = matcher.replace_one(doc.buffer.rope(), selection.range(), &replacement) {
            let end = edit.range.start + edit.text.chars().count();
            let grown = end as isize - edit.range.end as isize;
            self.change(ctx, pane, |editor| {
                editor.apply_with(vec![edit], EditKind::Other, Selections::single(Selection::caret(end)))
            });
            if let Some(within) = &mut self.find.in_selection {
                within.end = within.end.saturating_add_signed(grown);
            }
        }
        self.find_step(true);
    }

    /// Replaces every match, in this document or in all of them.
    pub fn replace_all(&mut self, ctx: &Context, everywhere: bool) {
        let Some(matcher) = self.find.matcher.clone() else { return };
        self.remember_search();
        push_history(&mut self.history.replacements, self.find.replacement.clone());
        let replacement = self.find.replacement.clone();
        let current = self.current().id;
        let within = self.find.in_selection.clone();
        let docs: Vec<u64> = if everywhere { self.docs.iter().map(|d| d.id).collect() } else { vec![current] };
        let mut count = 0;
        let mut later = false;
        for id in docs {
            let outbox = self.outbox.clone();
            let Some(doc) = self.doc(id) else { continue };
            let (rope, revision) = doc.snapshot();
            let within = within.clone().filter(|_| !everywhere).unwrap_or(0..rope.len_chars());
            if rope.len_bytes() > SMALL * 4 {
                later = true;
                let (matcher, replacement) = (matcher.clone(), replacement.clone());
                thread::spawn(move || {
                    let edits = matcher.replace_all(&rope, within, &replacement, &|| false).unwrap_or_default();
                    outbox.send(Done::Edits { doc: id, revision, edits });
                });
                continue;
            }
            let edits = matcher.replace_all(&rope, within, &replacement, &|| false).unwrap_or_default();
            if !edits.is_empty() {
                count += edits.len();
                self.apply_edits(ctx, id, revision, edits);
            }
        }
        self.find.current = None;
        self.find.in_selection = None;
        if later && count == 0 {
            self.notice(t("notice.working"));
        } else {
            self.notice(tf("notice.replaced", &[&count]));
        }
    }

    /// Brings the highlighted matches of a visible document up to date.
    pub fn update_matches(&mut self, index: usize) {
        let Some(matcher) = self.find.matcher.clone().filter(|_| self.find.open) else { return };
        let generation = self.find.generation;
        let outbox = self.outbox.clone();
        let doc = &mut self.docs[index];
        let key = (doc.buffer.revision(), generation);
        if doc.matches.key == Some(key) || doc.matches.running.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        if let Some((_, cancel)) = doc.matches.running.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let rope = doc.buffer.rope().clone();
        if rope.len_bytes() <= SMALL {
            doc.matches.ranges = matcher.find_all(&rope, 0..rope.len_chars(), &|| false).unwrap_or_default();
            doc.matches.key = Some(key);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        doc.matches.running = Some((key, cancel.clone()));
        let id = doc.id;
        thread::spawn(move || {
            let all = matcher.find_all(&rope, 0..rope.len_chars(), &|| cancel.load(Ordering::Relaxed));
            if let Some(ranges) = all {
                outbox.send(Done::Matches { doc: id, key, ranges });
            }
        });
    }

    /// Lists the matches of all open documents.
    pub fn find_in_tabs(&mut self) {
        let Some(matcher) = self.find.matcher.clone() else { return };
        self.remember_search();
        let groups = self
            .docs
            .iter()
            .map(|d| (Source::Document(d.id), search::hits(&matcher, d.buffer.rope())))
            .filter(|(_, hits)| !hits.is_empty())
            .collect();
        self.show_results(groups, false);
    }

    fn show_results(&mut self, groups: Vec<(Source, Vec<search::Hit>)>, running: bool) -> Arc<AtomicBool> {
        if let Some(old) = &self.results {
            old.cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let query = self.find.query.text.clone();
        self.results = Some(Results { query, groups, running, cancel: cancel.clone() });
        cancel
    }

    pub fn find_in_folder(&mut self, folder: PathBuf, filter: String, recursive: bool) {
        let Some(matcher) = self.find.matcher.clone() else { return };
        self.remember_search();
        let cancel = self.show_results(Vec::new(), true);
        let outbox = self.outbox.clone();
        thread::spawn(move || {
            let stop = || cancel.load(Ordering::Relaxed);
            search::search_folder(&folder, &filter, recursive, &matcher, &stop, &mut |path, hits| {
                outbox.send(Done::Hits { cancel: cancel.clone(), group: Some((path, hits)) });
            });
            outbox.send(Done::Hits { cancel: cancel.clone(), group: None });
        });
    }

    /// Goes to a match in the list of results.
    pub fn show_hit(&mut self, source: &Source, line: usize, column: usize, len: usize) {
        let index = match source {
            Source::Document(id) => self.index_of(*id),
            Source::File(path) => {
                self.open_path(path, None);
                let index = self.current_index();
                (self.docs[index].path.as_ref() == Some(path)).then_some(index)
            }
        };
        if let Some(index) = index {
            self.activate(index);
            if self.docs[index].loading.is_some() {
                // The text is not there yet, the line is enough then.
                self.docs[index].views[self.focus].scroll.line = line;
            } else {
                self.go_to(index, line, column, len);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Macros

    pub fn toggle_recording(&mut self) {
        match self.recording.take() {
            Some(steps) if steps.is_empty() => self.notice(t("notice.macro-empty")),
            Some(steps) => {
                self.notice(tf("notice.macro-recorded", &[&steps.len()]));
                self.last_macro = steps;
            }
            None => self.recording = Some(Vec::new()),
        }
    }

    /// Plays a macro. Without a number of times it runs until the cursor stops getting closer to the end.
    pub fn play(&mut self, ctx: &Context, steps: &[MacroStep], times: Option<usize>) {
        if self.recording.is_some() || steps.is_empty() {
            return;
        }
        let pane = self.focus;
        let query = self.find.query.clone();
        let distance = |app: &mut Self| {
            let doc = app.current();
            doc.buffer.len() - doc.views[pane].cursors.selections.primary().head.min(doc.buffer.len())
        };
        'repeat: for _ in 0..times.unwrap_or(MAX_REPEATS) {
            let before = distance(self);
            for step in steps {
                match step {
                    MacroStep::Edit(command) => self.execute_in(ctx, pane, command),
                    MacroStep::Find { query, forward } => {
                        if self.find.query != *query {
                            self.find.query = query.clone();
                            self.query_changed();
                        }
                        let from = self.current().views[pane].cursors.selections.primary().start();
                        let found = self.find_step(*forward);
                        // Starting again at the top would never end.
                        let wrapped = self.current().views[pane].cursors.selections.primary().start() < from;
                        if !found || (times.is_none() && *forward && wrapped) {
                            break 'repeat;
                        }
                    }
                }
            }
            if times.is_none() && distance(self) >= before {
                break;
            }
        }
        if self.find.query != query {
            self.find.query = query;
            self.query_changed();
        }
    }

    // -----------------------------------------------------------------------------------------
    // Spelling

    pub fn is_spell_checked(&self, index: usize) -> bool {
        let writing = &self.settings.writing;
        let extension = self.docs[index].path.as_ref().and_then(|p| p.extension());
        writing.spell_check && extension.is_none_or(|e| writing.extensions.iter().any(|w| e.eq_ignore_ascii_case(w)))
    }

    fn correct_word_before(&mut self, ctx: &Context, pane: usize) {
        let index = self.active[pane].min(self.docs.len() - 1);
        if !self.is_spell_checked(index) {
            return;
        }
        let doc = &self.docs[index];
        let rope = doc.buffer.rope();
        let mut end = doc.views[pane].cursors.selections.primary().head;
        while end > 0 && !rope.char(end - 1).is_alphanumeric() {
            end -= 1;
            // Only the word right in front of the typed character is new.
            if doc.views[pane].cursors.selections.primary().head - end > 8 {
                return;
            }
        }
        let range = word_at(rope, end.saturating_sub(1));
        let word = rope.slice(range.clone()).to_string();
        if range.end != end || word.is_empty() {
            return;
        }
        self.correction = Some(PendingCorrection { doc: doc.id, range, word });
        self.apply_correction(ctx);
        self.spell.flush();
    }

    /// Corrects a word as soon as the spell checker has an answer for it.
    pub(super) fn apply_correction(&mut self, ctx: &Context) {
        let Some(pending) = &self.correction else { return };
        let Some(answer) = self.spell.correction(&pending.word) else { return };
        let Some(PendingCorrection { doc, range, word }) = self.correction.take() else { return };
        let Some(right) = answer else { return };
        let Some(d) = self.doc(doc) else { return };
        if range.end <= d.buffer.len() && d.buffer.slice(range.clone()) == word {
            let revision = d.buffer.revision();
            self.apply_edits(ctx, doc, revision, vec![Edit::new(range, right)]);
        }
    }

    /// Selects the next misspelled word. Words that are not checked yet are looked at again later.
    pub(super) fn find_misspelled(&mut self, ctx: &Context) {
        /// Enough text for one step.
        const STEP: usize = 20_000;
        let Some((id, from, wrapped)) = self.spelling.take() else { return };
        let pane = self.focus;
        if self.current().id != id {
            return;
        }
        if !self.spell.ready {
            self.spelling = Some((id, from, wrapped));
            return;
        }
        if self.spell.language.is_none() {
            return self.notice_error(t("notice.no-dictionary"));
        }
        let rope = self.current().buffer.rope().clone();
        let end = (from + STEP).min(rope.len_chars());
        let text = rope.slice(from..end).to_string();
        let mut unknown = false;
        for word in checkable_words(&text).collect::<Vec<_>>() {
            // The last word may be cut off.
            if word.end == text.len() && end < rope.len_chars() {
                break;
            }
            let content = &text[word.clone()];
            if self.spell.is_misspelled(content) {
                if unknown {
                    break;
                }
                let start = from + text[..word.start].chars().count();
                let doc = self.current();
                doc.views[pane].cursors.set(Selection::new(start, start + content.chars().count()));
                doc.views[pane].show_cursor(Reveal::Center);
                self.refocus = true;
                return;
            }
            unknown |= self.spell.correction(content).is_none();
        }
        self.spell.flush();
        self.spelling = if unknown {
            Some((id, from, wrapped))
        } else if end < rope.len_chars() {
            ctx.request_repaint();
            // Words must not be cut in two.
            let cut = (from..end).rev().find(|i| rope.char(*i).is_whitespace()).filter(|i| *i > from).unwrap_or(end);
            Some((id, cut, wrapped))
        } else if !wrapped {
            ctx.request_repaint();
            Some((id, 0, true))
        } else {
            self.notice(t("notice.no-misspelling"));
            None
        };
    }

    pub fn replace_word(&mut self, ctx: &Context, range: Range<usize>, text: &str) {
        let revision = self.current().buffer.revision();
        let id = self.current().id;
        self.apply_edits(ctx, id, revision, vec![Edit::new(range, text)]);
        self.refocus = true;
    }

    // -----------------------------------------------------------------------------------------
    // Values for the status bar

    /// The number of words. Large texts are counted in the background.
    pub fn word_count(&mut self, index: usize) -> Option<usize> {
        let outbox = self.outbox.clone();
        let doc = &mut self.docs[index];
        let revision = doc.buffer.revision();
        if doc.words.revision == Some(revision) {
            return Some(doc.words.count);
        }
        let rope = doc.buffer.rope();
        if rope.len_bytes() <= SMALL {
            doc.words.count = count_words(rope);
            doc.words.revision = Some(revision);
        } else if !doc.words.counting {
            doc.words.counting = true;
            let (rope, id) = (rope.clone(), doc.id);
            thread::spawn(move || outbox.send(Done::Words { doc: id, revision, count: count_words(&rope) }));
        }
        doc.words.revision.map(|_| doc.words.count)
    }

    pub fn date_time(&self) -> String {
        let now = chrono::Local::now();
        let format = &self.settings.editing.date_format;
        let locale = chrono_locale();
        let text = |format: &str| {
            use std::fmt::Write;
            let mut out = String::new();
            // A wrong pattern makes the formatter fail instead of the program.
            write!(out, "{}", now.format_localized(format, locale)).map(|()| out).ok()
        };
        if format.is_empty() { text("%H:%M %x") } else { text(format) }
            .unwrap_or_else(|| now.format("%H:%M %Y-%m-%d").to_string())
    }

    pub fn is_split(&self) -> bool {
        self.split.is_some()
    }

    pub fn set_split(&mut self, split: Option<Split>) {
        if split.is_some() && self.split.is_none() {
            // The same document appears twice, from where it is now.
            let index = self.current_index();
            self.active = [index, index];
            let doc = &mut self.docs[index];
            let (cursors, scroll) = (doc.views[0].cursors.clone(), doc.views[0].scroll);
            doc.views[1].cursors = cursors;
            doc.views[1].scroll = scroll;
        }
        if split.is_none() {
            let index = self.current_index();
            if self.focus == 1 {
                self.docs[index].views.swap(0, 1);
            }
            self.active[0] = index;
            self.focus = 0;
        }
        self.split = split;
        self.refocus = true;
    }
}

/// The date format of the system language.
pub fn chrono_locale() -> chrono::Locale {
    let id = crate::i18n::system_locale().replace('-', "_");
    let id = id.split('.').next().unwrap_or_default();
    chrono::Locale::try_from(id).unwrap_or(chrono::Locale::en_US)
}

pub fn push_history(list: &mut Vec<String>, text: String) {
    if text.is_empty() || list.first() == Some(&text) {
        return;
    }
    list.retain(|t| *t != text);
    list.insert(0, text);
    list.truncate(MAX_HISTORY);
}
