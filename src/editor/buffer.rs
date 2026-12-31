//! The text of a document with its undo history, plus the selections that point into it.
//!
//! Positions are `char` indices into the rope. Text is stored with `\n` line endings; only documents
//! with mixed line endings keep their original `\r` characters (see `encoding::LineEnding`).

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

/// Oldest undo steps are dropped beyond this number.
const MAX_UNDO: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// The horizontal position that up/down movement tries to keep.
    pub goal_x: Option<f32>,
}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal_x: None }
    }

    pub fn caret(pos: usize) -> Self {
        Self::new(pos, pos)
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// One or more selections, sorted by position and never overlapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Selections {
    list: Vec<Selection>,
    primary: usize,
}

impl Default for Selections {
    fn default() -> Self {
        Self::single(Selection::caret(0))
    }
}

impl Selections {
    pub fn single(selection: Selection) -> Self {
        Self { list: vec![selection], primary: 0 }
    }

    /// `primary` is an index into `list`, which must not be empty.
    pub fn many(list: Vec<Selection>, primary: usize) -> Self {
        let mut result = Self { list, primary };
        result.normalize();
        result
    }

    pub fn primary(&self) -> Selection {
        self.list[self.primary]
    }

    pub fn primary_index(&self) -> usize {
        self.primary
    }

    pub fn list(&self) -> &[Selection] {
        &self.list
    }

    pub fn is_multiple(&self) -> bool {
        self.list.len() > 1
    }

    pub fn has_text(&self) -> bool {
        self.list.iter().any(|s| !s.is_empty())
    }

    pub fn selected_chars(&self) -> usize {
        self.list.iter().map(|s| s.end() - s.start()).sum()
    }

    pub fn add(&mut self, selection: Selection) {
        self.list.push(selection);
        self.primary = self.list.len() - 1;
        self.normalize();
    }

    pub fn map(&self, mut f: impl FnMut(Selection) -> Selection) -> Self {
        Self::many(self.list.iter().map(|s| f(*s)).collect(), self.primary)
    }

    pub fn clamp(&mut self, len: usize) {
        for s in &mut self.list {
            s.anchor = s.anchor.min(len);
            s.head = s.head.min(len);
        }
        self.normalize();
    }

    fn normalize(&mut self) {
        if self.list.len() < 2 {
            return;
        }
        let primary = self.list[self.primary];
        self.list.sort_by_key(|s| (s.start(), s.end()));
        let mut merged: Vec<Selection> = Vec::with_capacity(self.list.len());
        for s in self.list.drain(..) {
            match merged.last_mut() {
                // Touching carets merge, touching selections stay separate.
                Some(last)
                    if s.start() < last.end() || (s.start() == last.end() && (s.is_empty() || last.is_empty())) =>
                {
                    let (start, end) = (last.start(), last.end().max(s.end()));
                    let forward = if last.is_empty() { s.head >= s.anchor } else { last.head >= last.anchor };
                    *last = if forward { Selection::new(start, end) } else { Selection::new(end, start) };
                }
                _ => merged.push(s),
            }
        }
        self.primary = merged
            .iter()
            .position(|s| s.start() <= primary.head && primary.head <= s.end())
            .unwrap_or(merged.len() - 1);
        self.list = merged;
    }
}

/// Replaces `range` with `text`.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self { range, text: text.into() }
    }

    pub fn insert(pos: usize, text: impl Into<String>) -> Self {
        Self::new(pos..pos, text)
    }
}

/// Where a position ends up after `edits`. A position at an insertion point stays in front of it.
pub fn map_position(pos: usize, edits: &[Edit]) -> usize {
    let (mut removed, mut inserted) = (0, 0);
    for edit in edits {
        if pos <= edit.range.start {
            break;
        }
        let new = edit.text.chars().count();
        if pos < edit.range.end {
            return edit.range.start - removed + inserted + new;
        }
        removed += edit.range.len();
        inserted += new;
    }
    pos - removed + inserted
}

/// Consecutive edits of the same kind become one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Deleting,
    Other,
}

// A rope clone shares its nodes with the original, so a snapshot only costs what an edit changed.
struct Snapshot {
    rope: Rope,
    revision: u64,
    selections: Selections,
}

pub struct Buffer {
    rope: Rope,
    revision: u64,
    next_revision: u64,
    saved_revision: Option<u64>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    open_group: Option<EditKind>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new(Rope::new())
    }
}

impl Buffer {
    /// A buffer whose content counts as saved.
    pub fn new(rope: Rope) -> Self {
        Self {
            rope,
            revision: 0,
            next_revision: 1,
            saved_revision: Some(0),
            undo: Vec::new(),
            redo: Vec::new(),
            open_group: None,
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Changes with every edit and returns to its old value on undo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_modified(&self) -> bool {
        self.saved_revision != Some(self.revision)
    }

    pub fn mark_saved(&mut self, revision: u64) {
        self.saved_revision = Some(revision);
        self.open_group = None;
    }

    /// For content that exists nowhere on disk, or differs from the file it came from.
    pub fn mark_unsaved(&mut self) {
        self.saved_revision = None;
    }

    /// `edits` must be sorted and must not overlap. `selections` are those before the edit.
    pub fn apply(&mut self, edits: &[Edit], kind: EditKind, selections: &Selections) {
        if edits.iter().all(|e| e.range.is_empty() && e.text.is_empty()) {
            return;
        }
        debug_assert!(edits.windows(2).all(|w| w[0].range.end <= w[1].range.start));
        self.begin_step(kind, selections);
        for edit in edits.iter().rev() {
            self.rope.remove(edit.range.clone());
            self.rope.insert(edit.range.start, &edit.text);
        }
    }

    /// Replaces the whole text as one undo step.
    pub fn replace_all(&mut self, rope: Rope, selections: &Selections) {
        self.begin_step(EditKind::Other, selections);
        self.rope = rope;
    }

    fn begin_step(&mut self, kind: EditKind, selections: &Selections) {
        let continues = kind != EditKind::Other && self.open_group == Some(kind);
        // The saved state must stay reachable by undo.
        if !continues || self.saved_revision == Some(self.revision) {
            if self.undo.len() == MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(Snapshot {
                rope: self.rope.clone(),
                revision: self.revision,
                selections: selections.clone(),
            });
        }
        self.open_group = Some(kind);
        self.redo.clear();
        self.revision = self.next_revision;
        self.next_revision += 1;
    }

    /// The next edit starts a new undo step.
    pub fn end_group(&mut self) {
        self.open_group = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns the selections to restore.
    pub fn undo(&mut self, selections: &Selections) -> Option<Selections> {
        let target = self.undo.pop()?;
        let current = self.swap(target, selections);
        self.redo.push(current.0);
        Some(current.1)
    }

    pub fn redo(&mut self, selections: &Selections) -> Option<Selections> {
        let target = self.redo.pop()?;
        let current = self.swap(target, selections);
        self.undo.push(current.0);
        Some(current.1)
    }

    fn swap(&mut self, target: Snapshot, selections: &Selections) -> (Snapshot, Selections) {
        self.open_group = None;
        let current = Snapshot {
            rope: std::mem::replace(&mut self.rope, target.rope),
            revision: std::mem::replace(&mut self.revision, target.revision),
            selections: selections.clone(),
        };
        (current, target.selections)
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope.slice(range).to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Positions in a rope

pub fn line_start(rope: &Rope, line: usize) -> usize {
    rope.line_to_char(line.min(rope.len_lines()))
}

/// The end of the text of a line, in front of its line ending.
pub fn line_end(rope: &Rope, line: usize) -> usize {
    let start = line_start(rope, line);
    if line + 1 >= rope.len_lines() {
        return rope.len_chars();
    }
    let end = rope.line_to_char(line + 1) - 1;
    if end > start && rope.char(end - 1) == '\r' { end - 1 } else { end }
}

/// How many characters a single step may look at, so that huge lines stay fast.
const WINDOW: usize = 1024;

pub fn next_grapheme(rope: &Rope, pos: usize) -> usize {
    let len = rope.len_chars();
    if pos >= len {
        return len;
    }
    let text = rope.slice(pos..(pos + 64).min(len)).to_string();
    pos + text.graphemes(true).next().map_or(1, |g| g.chars().count())
}

pub fn prev_grapheme(rope: &Rope, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let text = rope.slice(pos.saturating_sub(64)..pos).to_string();
    pos - text.graphemes(true).next_back().map_or(1, |g| g.chars().count())
}

#[derive(PartialEq, Clone, Copy)]
enum Class {
    Space,
    Newline,
    Word,
    Other,
}

fn class(c: char) -> Class {
    match c {
        '\n' | '\r' => Class::Newline,
        c if c.is_whitespace() => Class::Space,
        c if is_word_char(c) => Class::Word,
        _ => Class::Other,
    }
}

pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36f}').contains(&c)
}

/// The start of the next word, like Ctrl+Right in most Windows editors.
pub fn next_word(rope: &Rope, pos: usize) -> usize {
    let mut chars = rope.chars_at(pos.min(rope.len_chars())).take(WINDOW).map(class).peekable();
    let Some(first) = chars.next() else { return pos };
    let mut end = pos + 1;
    if first == Class::Newline {
        return next_grapheme(rope, pos);
    }
    while chars.next_if_eq(&first).is_some() {
        end += 1;
    }
    while chars.next_if_eq(&Class::Space).is_some() {
        end += 1;
    }
    end
}

pub fn prev_word(rope: &Rope, pos: usize) -> usize {
    let mut chars = rope.chars_at(pos).reversed().take(WINDOW).map(class).peekable();
    let mut start = pos;
    while chars.next_if_eq(&Class::Space).is_some() {
        start -= 1;
    }
    let Some(first) = chars.next() else { return start };
    if first == Class::Newline {
        return if start == pos { prev_grapheme(rope, pos) } else { start };
    }
    start -= 1;
    while chars.next_if_eq(&first).is_some() {
        start -= 1;
    }
    start
}

/// The word (or run of spaces or symbols) around a position, for double clicks.
pub fn word_at(rope: &Rope, pos: usize) -> Range<usize> {
    let after = rope.chars_at(pos).next().map(class).filter(|c| *c != Class::Newline);
    let before = (pos > 0).then(|| class(rope.char(pos - 1))).filter(|c| *c != Class::Newline);
    let kind = match (before, after) {
        (Some(Class::Word), Some(Class::Space | Class::Other) | None) => Class::Word,
        (_, Some(after)) => after,
        (Some(before), None) => before,
        (None, None) => return pos..pos,
    };
    let left = rope.chars_at(pos).reversed().take(WINDOW).take_while(|c| class(*c) == kind).count();
    let right = rope.chars_at(pos).take(WINDOW).take_while(|c| class(*c) == kind).count();
    pos - left..pos + right
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(pos: usize) -> Selections {
        Selections::single(Selection::caret(pos))
    }

    #[test]
    fn undo_and_redo_restore_text_selection_and_saved_state() {
        let mut b = Buffer::new(Rope::from_str("ab"));
        b.apply(&[Edit::insert(2, "c")], EditKind::Typing, &caret(2));
        b.apply(&[Edit::insert(3, "d")], EditKind::Typing, &caret(3));
        assert_eq!(b.rope().to_string(), "abcd");
        assert!(b.is_modified());
        let restored = b.undo(&caret(4)).unwrap();
        assert_eq!((b.rope().to_string().as_str(), restored.primary().head), ("ab", 2));
        assert!(!b.is_modified());
        assert_eq!(b.redo(&restored).unwrap().primary().head, 4);
        assert_eq!(b.rope().to_string(), "abcd");
        assert!(b.redo(&caret(0)).is_none());
    }

    #[test]
    fn saving_in_the_middle_of_typing_keeps_the_saved_state_reachable() {
        let mut b = Buffer::default();
        b.apply(&[Edit::insert(0, "a")], EditKind::Typing, &caret(0));
        b.mark_saved(b.revision());
        b.apply(&[Edit::insert(1, "b")], EditKind::Typing, &caret(1));
        assert!(b.is_modified());
        b.undo(&caret(2));
        assert_eq!(b.rope().to_string(), "a");
        assert!(!b.is_modified());
    }

    #[test]
    fn a_new_edit_drops_redo_and_multiple_edits_are_one_step() {
        let mut b = Buffer::new(Rope::from_str("a b c"));
        b.apply(&[Edit::new(0..1, "xx"), Edit::new(4..5, "")], EditKind::Other, &caret(0));
        assert_eq!(b.rope().to_string(), "xx b ");
        b.undo(&caret(0));
        assert_eq!(b.rope().to_string(), "a b c");
        b.apply(&[Edit::insert(0, "!")], EditKind::Other, &caret(0));
        assert!(!b.can_redo());
    }

    #[test]
    fn positions_follow_edits() {
        let edits = [Edit::new(2..4, "xyz"), Edit::insert(6, "--")];
        assert_eq!([0, 2, 3, 4, 6, 7].map(|p| map_position(p, &edits)), [0, 2, 5, 5, 7, 10]);
    }

    #[test]
    fn selections_merge_when_they_overlap() {
        let s = Selections::many(vec![Selection::new(5, 8), Selection::new(1, 3), Selection::new(2, 6)], 2);
        assert_eq!(s.list(), [Selection::new(1, 8)]);
        let s = Selections::many(vec![Selection::new(0, 3), Selection::new(3, 6)], 1);
        assert_eq!(s.list().len(), 2);
        assert_eq!(s.primary().head, 6);
    }

    #[test]
    fn graphemes_move_as_one() {
        let rope = Rope::from_str("e\u{301}👨‍👩‍👧x\r\ny");
        assert_eq!(next_grapheme(&rope, 0), 2);
        assert_eq!(next_grapheme(&rope, 2), 7);
        assert_eq!(prev_grapheme(&rope, 7), 2);
        assert_eq!(next_grapheme(&rope, 8), 10);
        assert_eq!(line_end(&rope, 0), 8);
    }

    #[test]
    fn words() {
        let rope = Rope::from_str("one  two,three\nfour");
        assert_eq!(next_word(&rope, 0), 5);
        assert_eq!(next_word(&rope, 5), 8);
        assert_eq!(next_word(&rope, 14), 15);
        assert_eq!(prev_word(&rope, 5), 0);
        assert_eq!(prev_word(&rope, 15), 14);
        assert_eq!(word_at(&rope, 3), 0..3);
        assert_eq!(word_at(&rope, 6), 5..8);
        assert_eq!(word_at(&rope, 14), 9..14);
    }
}
