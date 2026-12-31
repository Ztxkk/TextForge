//! Every change to text and selections is an `EditCommand`, so that macros can record and repeat it.

use std::ops::Range;

use ropey::Rope;
use serde::{Deserialize, Serialize};

use super::buffer::{
    Buffer, Edit, EditKind, Selection, Selections, line_end, line_start, next_grapheme, next_word, prev_grapheme,
    prev_word, word_at,
};
use super::lines::{CaseOp, LineOp, case_op, line_op};
use crate::formatting::commands::{self as format, FormatCommand};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp,
    PageDown,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EditCommand {
    Move(Motion),
    Extend(Motion),
    ExtendColumn(Motion),
    SelectAll,
    SelectLine,
    AddCaretAbove,
    AddCaretBelow,
    SelectNextOccurrence,
    SelectAllOccurrences,
    SingleCaret,
    Insert(String),
    Paste(String),
    Newline,
    Tab,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    Indent,
    Outdent,
    DuplicateLine,
    DeleteLine,
    MoveLineUp,
    MoveLineDown,
    Lines(LineOp),
    Case(CaseOp),
    Format(FormatCommand),
    Undo,
    Redo,
}

#[derive(Clone, Debug)]
pub struct EditOptions {
    pub tab_width: usize,
    pub insert_spaces: bool,
    pub auto_indent: bool,
    /// Enter continues a Markdown list.
    pub continue_lists: bool,
    pub split_column: usize,
}

impl Default for EditOptions {
    fn default() -> Self {
        Self { tab_width: 4, insert_spaces: false, auto_indent: false, continue_lists: false, split_column: 80 }
    }
}

/// Knows how the text is broken into rows on screen.
pub trait Navigator {
    /// The position `rows` below `pos`, and the horizontal position to keep.
    fn vertical(&self, rope: &Rope, pos: usize, goal_x: Option<f32>, rows: isize) -> (usize, f32);
    /// The part of the line that is on the same row as `pos`.
    fn row(&self, rope: &Rope, pos: usize) -> Range<usize>;
    fn page_rows(&self) -> isize;
}

/// Treats every line as one row of equally wide characters.
pub struct PlainNavigator;

impl Navigator for PlainNavigator {
    fn vertical(&self, rope: &Rope, pos: usize, goal_x: Option<f32>, rows: isize) -> (usize, f32) {
        let line = rope.char_to_line(pos);
        let x = goal_x.unwrap_or((pos - line_start(rope, line)) as f32);
        match line.checked_add_signed(rows) {
            None => (0, x),
            Some(target) if target >= rope.len_lines() => (rope.len_chars(), x),
            Some(target) => ((line_start(rope, target) + x as usize).min(line_end(rope, target)), x),
        }
    }

    fn row(&self, rope: &Rope, pos: usize) -> Range<usize> {
        let line = rope.char_to_line(pos);
        line_start(rope, line)..line_end(rope, line)
    }

    fn page_rows(&self) -> isize {
        20
    }
}

/// A line and a column, which may lie beyond the end of that line.
pub type Cell = (usize, usize);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cursors {
    pub selections: Selections,
    /// Start and end of a rectangular selection.
    pub column: Option<(Cell, Cell)>,
}

impl Cursors {
    pub fn set(&mut self, selection: Selection) {
        *self = Self { selections: Selections::single(selection), column: None };
    }

    pub fn set_column(&mut self, rope: &Rope, anchor: Cell, head: Cell) {
        let (first, last) = (anchor.0.min(head.0), anchor.0.max(head.0));
        let at = |line: usize, column: usize| (line_start(rope, line) + column).min(line_end(rope, line));
        let list = (first..=last).map(|line| Selection::new(at(line, anchor.1), at(line, head.1))).collect();
        self.selections = Selections::many(list, if head.0 >= anchor.0 { last - first } else { 0 });
        self.column = Some((anchor, head));
    }
}

pub struct Editor<'a> {
    pub buffer: &'a mut Buffer,
    pub cursors: &'a mut Cursors,
    pub navigator: &'a dyn Navigator,
    pub options: &'a EditOptions,
}

impl Editor<'_> {
    /// Returns the edits that were made, so that other views of the text can follow.
    pub fn run(&mut self, command: &EditCommand) -> Vec<Edit> {
        if !matches!(command, EditCommand::ExtendColumn(_)) {
            self.cursors.column = None;
        }
        match command {
            EditCommand::Move(motion) => self.move_all(*motion, false),
            EditCommand::Extend(motion) => self.move_all(*motion, true),
            EditCommand::ExtendColumn(motion) => self.extend_column(*motion),
            EditCommand::SelectAll => self.select(Selections::single(Selection::new(0, self.buffer.len()))),
            EditCommand::SelectLine => {
                let rope = self.buffer.rope();
                let selections = self.cursors.selections.map(|s| {
                    let last = rope.char_to_line(s.end());
                    let end = if last + 1 < rope.len_lines() { line_start(rope, last + 1) } else { rope.len_chars() };
                    Selection::new(line_start(rope, rope.char_to_line(s.start())), end)
                });
                self.select(selections);
            }
            EditCommand::AddCaretAbove => self.add_caret(-1),
            EditCommand::AddCaretBelow => self.add_caret(1),
            EditCommand::SelectNextOccurrence => self.select_occurrence(false),
            EditCommand::SelectAllOccurrences => self.select_occurrence(true),
            EditCommand::SingleCaret => {
                let primary = self.cursors.selections.primary();
                let single =
                    if self.cursors.selections.is_multiple() { primary } else { Selection::caret(primary.head) };
                self.select(Selections::single(single));
            }
            EditCommand::Insert(text) => {
                let kind = if text.chars().all(char::is_whitespace) { EditKind::Other } else { EditKind::Typing };
                return self.replace_each(kind, |_, s| (s.range(), text.clone()));
            }
            EditCommand::Paste(text) => return self.paste(text),
            EditCommand::Newline => return self.newline(),
            EditCommand::Tab => return self.tab(),
            EditCommand::Backspace => return self.delete(prev_grapheme),
            EditCommand::Delete => {
                return self.delete(|rope, pos| {
                    // Both characters of a line ending go at once.
                    let line = rope.char_to_line(pos);
                    if pos == line_end(rope, line) && line + 1 < rope.len_lines() {
                        line_start(rope, line + 1)
                    } else {
                        next_grapheme(rope, pos)
                    }
                });
            }
            EditCommand::DeleteWordLeft => return self.delete(prev_word),
            EditCommand::DeleteWordRight => return self.delete(next_word),
            EditCommand::Indent => return self.indent(true),
            EditCommand::Outdent => return self.indent(false),
            EditCommand::DuplicateLine => return self.duplicate(),
            EditCommand::DeleteLine => return self.delete_lines(),
            EditCommand::MoveLineUp => return self.move_lines(true),
            EditCommand::MoveLineDown => return self.move_lines(false),
            EditCommand::Lines(op) => return self.lines(*op),
            EditCommand::Case(op) => return self.case(*op),
            EditCommand::Format(command) => {
                let (edits, selections) = format::run(self.buffer.rope(), &self.cursors.selections, command);
                return self.apply_with(edits, EditKind::Other, selections);
            }
            EditCommand::Undo => {
                if let Some(selections) = self.buffer.undo(&self.cursors.selections) {
                    self.cursors.selections = selections;
                }
            }
            EditCommand::Redo => {
                if let Some(selections) = self.buffer.redo(&self.cursors.selections) {
                    self.cursors.selections = selections;
                }
            }
        }
        Vec::new()
    }

    fn select(&mut self, selections: Selections) {
        self.buffer.end_group();
        self.cursors.selections = selections;
    }

    /// Applies edits and puts the given selections, which refer to the new text.
    pub fn apply_with(&mut self, edits: Vec<Edit>, kind: EditKind, selections: Selections) -> Vec<Edit> {
        self.buffer.apply(&edits, kind, &self.cursors.selections);
        self.cursors.selections = selections;
        self.cursors.selections.clamp(self.buffer.len());
        edits
    }

    /// Replaces something at every selection and leaves a caret behind each new text.
    fn replace_each(&mut self, kind: EditKind, f: impl Fn(usize, &Selection) -> (Range<usize>, String)) -> Vec<Edit> {
        let mut edits: Vec<Edit> = Vec::new();
        for (i, selection) in self.cursors.selections.list().iter().enumerate() {
            let (mut range, text) = f(i, selection);
            range.start = range.start.max(edits.last().map_or(0, |e| e.range.end));
            range.end = range.end.max(range.start);
            edits.push(Edit::new(range, text));
        }
        let mut shift = 0isize;
        let carets = edits
            .iter()
            .map(|e| {
                let len = e.text.chars().count();
                let pos = (e.range.start as isize + shift) as usize + len;
                shift += len as isize - e.range.len() as isize;
                Selection::caret(pos)
            })
            .collect();
        let selections = Selections::many(carets, self.cursors.selections.primary_index());
        self.apply_with(edits, kind, selections)
    }

    fn target(&self, motion: Motion, s: &Selection) -> (usize, Option<f32>) {
        let rope = self.buffer.rope();
        let vertical = |rows| {
            let (pos, x) = self.navigator.vertical(rope, s.head, s.goal_x, rows);
            (pos, Some(x))
        };
        let pos = match motion {
            Motion::Left => prev_grapheme(rope, s.head),
            Motion::Right => next_grapheme(rope, s.head),
            Motion::WordLeft => prev_word(rope, s.head),
            Motion::WordRight => next_word(rope, s.head),
            Motion::Up => return vertical(-1),
            Motion::Down => return vertical(1),
            Motion::PageUp => return vertical(-self.navigator.page_rows()),
            Motion::PageDown => return vertical(self.navigator.page_rows()),
            Motion::LineStart => self.navigator.row(rope, s.head).start,
            Motion::LineEnd => self.navigator.row(rope, s.head).end,
            Motion::DocumentStart => 0,
            Motion::DocumentEnd => rope.len_chars(),
        };
        (pos, None)
    }

    fn move_all(&mut self, motion: Motion, extend: bool) {
        let selections = self.cursors.selections.map(|s| {
            // Left and right first leave a selection at its edge.
            if !extend && !s.is_empty() {
                match motion {
                    Motion::Left => return Selection::caret(s.start()),
                    Motion::Right => return Selection::caret(s.end()),
                    _ => {}
                }
            }
            let (head, goal_x) = self.target(motion, &s);
            Selection { anchor: if extend { s.anchor } else { head }, head, goal_x }
        });
        self.select(selections);
    }

    fn extend_column(&mut self, motion: Motion) {
        let rope = self.buffer.rope();
        let cell = |pos: usize| {
            let line = rope.char_to_line(pos);
            (line, pos - line_start(rope, line))
        };
        let primary = self.cursors.selections.primary();
        let (anchor, mut head) = self.cursors.column.unwrap_or_else(|| (cell(primary.anchor), cell(primary.head)));
        match motion {
            Motion::Up | Motion::PageUp => head.0 = head.0.saturating_sub(1),
            Motion::Down | Motion::PageDown => head.0 = (head.0 + 1).min(rope.len_lines() - 1),
            Motion::Left | Motion::WordLeft => head.1 = head.1.saturating_sub(1),
            Motion::Right | Motion::WordRight => head.1 += 1,
            Motion::LineStart | Motion::DocumentStart => head.1 = 0,
            Motion::LineEnd | Motion::DocumentEnd => {
                let lines = anchor.0.min(head.0)..=anchor.0.max(head.0);
                head.1 = lines.map(|l| line_end(rope, l) - line_start(rope, l)).max().unwrap_or(0);
            }
        }
        let rope = rope.clone();
        self.buffer.end_group();
        self.cursors.set_column(&rope, anchor, head);
    }

    fn add_caret(&mut self, rows: isize) {
        let list = self.cursors.selections.list();
        let edge = if rows < 0 { list[0] } else { list[list.len() - 1] };
        let (pos, x) = self.navigator.vertical(self.buffer.rope(), edge.head, edge.goal_x, rows);
        self.cursors.selections.add(Selection { anchor: pos, head: pos, goal_x: Some(x) });
        self.buffer.end_group();
    }

    fn select_occurrence(&mut self, all: bool) {
        let rope = self.buffer.rope();
        let primary = self.cursors.selections.primary();
        let word = if primary.is_empty() { word_at(rope, primary.head) } else { primary.range() };
        if word.is_empty() {
            return;
        }
        let query = crate::search::Query {
            text: rope.slice(word.clone()).to_string(),
            case_sensitive: true,
            ..Default::default()
        };
        let Ok(matcher) = crate::search::Matcher::new(&query) else { return };
        let selections = if all {
            let found = matcher.find_all(rope, 0..rope.len_chars(), &|| false).unwrap_or_default();
            let current = found.iter().position(|r| *r == word).unwrap_or(0);
            Selections::many(found.iter().map(|r| Selection::new(r.start, r.end)).collect(), current)
        } else if primary.is_empty() {
            Selections::single(Selection::new(word.start, word.end))
        } else {
            let mut selections = self.cursors.selections.clone();
            if let Some(next) = matcher.next(rope, primary.end()).or_else(|| matcher.next(rope, 0)) {
                selections.add(Selection::new(next.start, next.end));
            }
            selections
        };
        self.select(selections);
    }

    fn paste(&mut self, text: &str) -> Vec<Edit> {
        let text = crate::encoding::normalize_newlines(text);
        let count = self.cursors.selections.list().len();
        let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
        self.replace_each(EditKind::Other, |i, s| {
            // One copied line for each caret, for example from a column selection.
            let part = if count > 1 && lines.len() == count { lines[i] } else { &text };
            (s.range(), part.to_owned())
        })
    }

    fn newline(&mut self) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let (auto_indent, lists) = (self.options.auto_indent, self.options.continue_lists);
        self.replace_each(EditKind::Other, |_, s| {
            let line = rope.char_to_line(s.start());
            let start = line_start(&rope, line);
            let before = rope.slice(start..s.start()).to_string();
            if lists && let Some(marker) = format::list_marker(&before) {
                if before[marker.len()..].trim().is_empty() && s.start() == line_end(&rope, line) {
                    // Enter in an empty item ends the list.
                    return (start..s.end(), String::new());
                }
                return (s.range(), format!("\n{}", format::next_marker(marker)));
            }
            let indent: String = if auto_indent {
                before.chars().take_while(|c| matches!(c, ' ' | '\t')).collect()
            } else {
                String::new()
            };
            (s.range(), format!("\n{indent}"))
        })
    }

    fn tab(&mut self) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let selections = &self.cursors.selections;
        let several_lines =
            selections.list().iter().any(|s| rope.char_to_line(s.start()) != rope.char_to_line(s.end()));
        let on_empty_item = self.options.continue_lists && !selections.has_text() && {
            let head = selections.primary().head;
            let line = line_start(&rope, rope.char_to_line(head))..head;
            let before = rope.slice(line).to_string();
            format::list_marker(&before).is_some_and(|m| m.len() == before.len())
        };
        if several_lines || on_empty_item {
            return self.indent(true);
        }
        let (width, spaces) = (self.options.tab_width, self.options.insert_spaces);
        self.replace_each(EditKind::Typing, |_, s| {
            let column = s.start() - line_start(&rope, rope.char_to_line(s.start()));
            (s.range(), if spaces { " ".repeat(width - column % width) } else { "\t".into() })
        })
    }

    fn delete(&mut self, to: impl Fn(&Rope, usize) -> usize) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let kind = if self.cursors.selections.has_text() { EditKind::Other } else { EditKind::Deleting };
        self.replace_each(kind, |_, s| {
            if !s.is_empty() {
                return (s.range(), String::new());
            }
            let other = to(&rope, s.head);
            (s.head.min(other)..s.head.max(other), String::new())
        })
    }

    /// The lines that the selections touch, as separate blocks.
    fn blocks(&self) -> Vec<Range<usize>> {
        let rope = self.buffer.rope();
        let mut blocks: Vec<Range<usize>> = Vec::new();
        for s in self.cursors.selections.list() {
            let first = rope.char_to_line(s.start());
            let mut last = rope.char_to_line(s.end());
            // A selection that ends at the start of a line does not include that line.
            if last > first && s.end() == line_start(rope, last) {
                last -= 1;
            }
            match blocks.last_mut() {
                Some(block) if first <= block.end => block.end = block.end.max(last + 1),
                _ => blocks.push(first..last + 1),
            }
        }
        blocks
    }

    fn indent(&mut self, more: bool) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let width = self.options.tab_width;
        let unit = if self.options.insert_spaces { " ".repeat(width) } else { "\t".into() };
        let mut edits = Vec::new();
        for line in self.blocks().into_iter().flatten() {
            let start = line_start(&rope, line);
            if more {
                if start < line_end(&rope, line) || self.cursors.selections.primary().is_empty() {
                    edits.push(Edit::insert(start, unit.clone()));
                }
            } else {
                let indent = rope.chars_at(start).take(width).take_while(|c| *c == ' ').count();
                let remove = if rope.chars_at(start).next() == Some('\t') { 1 } else { indent };
                if remove > 0 {
                    edits.push(Edit::new(start..start + remove, ""));
                }
            }
        }
        // A caret at the very start of an indented line moves along with the text.
        let map = |pos: usize| {
            let at_insert = edits.iter().any(|e| e.range.is_empty() && e.range.start == pos);
            super::buffer::map_position(pos, &edits) + if at_insert { unit.chars().count() } else { 0 }
        };
        let selections = self.cursors.selections.map(|s| {
            if s.is_empty() {
                return Selection::caret(map(s.head));
            }
            let (start, end) = (super::buffer::map_position(s.start(), &edits), map(s.end()));
            if s.head >= s.anchor { Selection::new(start, end) } else { Selection::new(end, start) }
        });
        self.apply_with(edits, EditKind::Other, selections)
    }

    fn duplicate(&mut self) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let one_line = |s: &Selection| !s.is_empty() && rope.char_to_line(s.start()) == rope.char_to_line(s.end());
        let mut edits = Vec::new();
        if self.cursors.selections.list().iter().all(one_line) {
            for s in self.cursors.selections.list() {
                edits.push(Edit::insert(s.start(), rope.slice(s.range()).to_string()));
            }
        } else {
            for block in self.blocks() {
                let (start, end) = (line_start(&rope, block.start), line_end(&rope, block.end - 1));
                edits.push(Edit::insert(start, rope.slice(start..end).to_string() + "\n"));
            }
        }
        // The copy goes in front, so the selection has to move with the original text.
        let shifted = |pos: usize| {
            let added: usize = edits.iter().filter(|e| e.range.start <= pos).map(|e| e.text.chars().count()).sum();
            pos + added
        };
        let selections = self.cursors.selections.map(|s| Selection::new(shifted(s.anchor), shifted(s.head)));
        self.apply_with(edits, EditKind::Other, selections)
    }

    fn delete_lines(&mut self) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let edits: Vec<Edit> = self
            .blocks()
            .into_iter()
            .map(|block| {
                let start = line_start(&rope, block.start);
                if block.end < rope.len_lines() {
                    Edit::new(start..line_start(&rope, block.end), "")
                } else {
                    // The last line takes the line ending in front of it along.
                    let start = if block.start > 0 { line_end(&rope, block.start - 1) } else { start };
                    Edit::new(start..rope.len_chars(), "")
                }
            })
            .collect();
        let selections =
            self.cursors.selections.map(|s| Selection::caret(super::buffer::map_position(s.start(), &edits)));
        self.apply_with(edits, EditKind::Other, selections)
    }

    fn move_lines(&mut self, up: bool) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let blocks = self.blocks();
        let at_edge = if up { blocks[0].start == 0 } else { blocks[blocks.len() - 1].end >= rope.len_lines() };
        if at_edge {
            return Vec::new();
        }
        let text = |line: usize| rope.slice(line_start(&rope, line)..line_end(&rope, line)).to_string();
        let mut edits: Vec<Edit> = Vec::new();
        let mut moves: Vec<(Range<usize>, isize)> = Vec::new();
        for block in &blocks {
            let (start, end) = (line_start(&rope, block.start), line_end(&rope, block.end - 1));
            let body = rope.slice(start..end).to_string();
            let neighbour = if up { block.start - 1 } else { block.end };
            let other = text(neighbour);
            let shift = other.chars().count() as isize + 1;
            if up {
                edits.push(Edit::new(line_start(&rope, neighbour)..end, format!("{body}\n{other}")));
                moves.push((start..end, -shift));
            } else {
                edits.push(Edit::new(start..line_end(&rope, neighbour), format!("{other}\n{body}")));
                moves.push((start..end, shift));
            }
        }
        // Neighbouring blocks would swap with the same line.
        if edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
            return Vec::new();
        }
        let map = |pos: usize| {
            let shift = moves.iter().find(|(r, _)| r.start <= pos && pos <= r.end).map_or(0, |(_, shift)| *shift);
            pos.saturating_add_signed(shift)
        };
        let selections = self.cursors.selections.map(|s| {
            // The end of the selection may be the start of the line behind the block.
            let end_is_outside = !s.is_empty() && !moves.iter().any(|(r, _)| r.start <= s.end() && s.end() <= r.end);
            let start = map(s.start());
            let end = if end_is_outside { start + (s.end() - s.start()) } else { map(s.end()) };
            if s.head >= s.anchor { Selection::new(start, end) } else { Selection::new(end, start) }
        });
        self.apply_with(edits, EditKind::Other, selections)
    }

    /// The range that a line operation works on: the selected lines, or everything.
    pub fn line_range(&self, op: LineOp) -> Range<usize> {
        let rope = self.buffer.rope();
        let selections = &self.cursors.selections;
        if !selections.has_text() {
            let line = rope.char_to_line(selections.primary().head);
            return match op {
                LineOp::Join => line_start(rope, line)..line_end(rope, (line + 1).min(rope.len_lines() - 1)),
                LineOp::Split => line_start(rope, line)..line_end(rope, line),
                // An empty last line is the end of the text, not a line to sort.
                _ if rope.len_lines() > 1 && line_start(rope, rope.len_lines() - 1) == rope.len_chars() => {
                    0..line_end(rope, rope.len_lines() - 2)
                }
                _ => 0..rope.len_chars(),
            };
        }
        let blocks = self.blocks();
        line_start(rope, blocks[0].start)..line_end(rope, blocks[blocks.len() - 1].end - 1)
    }

    fn lines(&mut self, op: LineOp) -> Vec<Edit> {
        let range = self.line_range(op);
        let text = self.buffer.slice(range.clone());
        let new = line_op(op, &text, self.options.tab_width, self.options.split_column);
        self.replace_lines(range, text == new, new)
    }

    /// Puts the result of a line operation in place and selects it if there was a selection.
    pub fn replace_lines(&mut self, range: Range<usize>, unchanged: bool, new: String) -> Vec<Edit> {
        if unchanged {
            return Vec::new();
        }
        let selections = if self.cursors.selections.has_text() {
            Selections::single(Selection::new(range.start, range.start + new.chars().count()))
        } else {
            self.cursors.selections.clone()
        };
        self.apply_with(vec![Edit::new(range, new)], EditKind::Other, selections)
    }

    fn case(&mut self, op: CaseOp) -> Vec<Edit> {
        let rope = self.buffer.rope().clone();
        let mut edits = Vec::new();
        let (mut list, mut shift) = (Vec::new(), 0isize);
        for s in self.cursors.selections.list() {
            let range = if s.is_empty() { word_at(&rope, s.head) } else { s.range() };
            let text = case_op(op, &rope.slice(range.clone()).to_string());
            let start = (range.start as isize + shift) as usize;
            let len = text.chars().count();
            list.push(if s.is_empty() {
                Selection::caret(start + (s.head - range.start).min(len))
            } else {
                Selection::new(start, start + len)
            });
            shift += len as isize - range.len() as isize;
            edits.push(Edit::new(range, text));
        }
        if edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
            return Vec::new();
        }
        let selections = Selections::many(list, self.cursors.selections.primary_index());
        self.apply_with(edits, EditKind::Other, selections)
    }

    /// Moves or copies the selected text to another place, for drag and drop.
    pub fn drop_selection(&mut self, to: usize, copy: bool) -> Vec<Edit> {
        let source = self.cursors.selections.primary().range();
        if source.is_empty() || (source.start <= to && to <= source.end) {
            return Vec::new();
        }
        let text = self.buffer.slice(source.clone());
        let len = source.len();
        let mut edits = vec![Edit::insert(to, text)];
        if !copy {
            edits.push(Edit::new(source.clone(), ""));
            edits.sort_by_key(|e| e.range.start);
        }
        let start = if !copy && to > source.end { to - len } else { to };
        self.apply_with(edits, EditKind::Other, Selections::single(Selection::new(start, start + len)))
    }
}

/// The selected text. Several selections become one line each.
pub fn selected_text(rope: &Rope, selections: &Selections) -> String {
    selections.list().iter().map(|s| rope.slice(s.range()).to_string()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use EditCommand::*;

    struct Text {
        buffer: Buffer,
        cursors: Cursors,
        options: EditOptions,
    }

    /// `|` marks a caret, `[` and `]` mark a selection.
    fn text(marked: &str) -> Text {
        let (mut plain, mut list, mut anchor) = (String::new(), Vec::new(), 0);
        for c in marked.chars() {
            let pos = plain.chars().count();
            match c {
                '|' => list.push(Selection::caret(pos)),
                '[' => anchor = pos,
                ']' => list.push(Selection::new(anchor, pos)),
                c => plain.push(c),
            }
        }
        let primary = list.len() - 1;
        Text {
            buffer: Buffer::new(Rope::from_str(&plain)),
            cursors: Cursors { selections: Selections::many(list, primary), column: None },
            options: EditOptions::default(),
        }
    }

    impl Text {
        fn run(&mut self, commands: &[EditCommand]) -> String {
            for command in commands {
                Editor {
                    buffer: &mut self.buffer,
                    cursors: &mut self.cursors,
                    navigator: &PlainNavigator,
                    options: &self.options,
                }
                .run(command);
            }
            let mut chars: Vec<String> = self.buffer.rope().chars().map(String::from).collect();
            chars.push(String::new());
            for s in self.cursors.selections.list().iter().rev() {
                if s.is_empty() {
                    chars[s.head].insert(0, '|');
                } else {
                    chars[s.end()].insert(0, ']');
                    chars[s.start()].insert(0, '[');
                }
            }
            chars.concat()
        }
    }

    fn run(marked: &str, commands: &[EditCommand]) -> String {
        text(marked).run(commands)
    }

    #[test]
    fn typing_replaces_selections_at_every_caret() {
        assert_eq!(run("a|b\n[cd]e", &[Insert("X".into())]), "aX|b\nX|e");
        assert_eq!(run("a|b", &[Newline]), "a\n|b");
        assert_eq!(run("a|b", &[Tab]), "a\t|b");
    }

    #[test]
    fn deleting() {
        assert_eq!(run("ae\u{301}|b", &[Backspace]), "a|b");
        assert_eq!(run("a|\nb", &[Delete]), "a|b");
        assert_eq!(run("a|\r\nb", &[Delete]), "a|b");
        assert_eq!(run("one two|", &[DeleteWordLeft]), "one |");
        assert_eq!(run("|one two", &[DeleteWordRight]), "|two");
        assert_eq!(run("a[bc]d", &[Delete]), "a|d");
        assert_eq!(run("|", &[Backspace, Delete]), "|");
        assert_eq!(run("a|b|c", &[Backspace]), "|c");
    }

    #[test]
    fn moving_and_extending() {
        use Motion::*;
        assert_eq!(run("a[bc]d", &[Move(Left)]), "a|bcd");
        assert_eq!(run("abc\nd\nef|g", &[Move(Up), Move(Up)]), "ab|c\nd\nefg");
        assert_eq!(run("ab|c", &[Extend(LineStart)]), "[ab]c");
        assert_eq!(run("|abc\nd", &[Extend(DocumentEnd)]), "[abc\nd]");
        assert_eq!(run("a|b\nc", &[SelectLine]), "[ab\n]c");
    }

    #[test]
    fn column_selection_keeps_its_width_over_short_lines() {
        use Motion::*;
        let mut t = text("ab|cd\n\nabcd");
        assert_eq!(t.run(&[ExtendColumn(Down), ExtendColumn(Down), ExtendColumn(Right)]), "ab[c]d\n|\nab[c]d");
        assert_eq!(selected_text(t.buffer.rope(), &t.cursors.selections), "c\n\nc");
        assert_eq!(t.run(&[Insert("-".into())]), "ab-|d\n-|\nab-|d");
    }

    #[test]
    fn several_carets() {
        assert_eq!(run("a|b\ncd", &[AddCaretBelow, Insert("x".into())]), "ax|b\ncx|d");
        assert_eq!(run("f|oo bar foo", &[SelectNextOccurrence, SelectNextOccurrence]), "[foo] bar [foo]");
        assert_eq!(run("f|oo bar foo", &[SelectAllOccurrences, SingleCaret]), "[foo] bar foo");
        assert_eq!(run("|a\n|b", &[Paste("1\r\n2".into())]), "1|a\n2|b");
        assert_eq!(run("|a\n|b", &[Paste("1".into())]), "1|a\n1|b");
    }

    #[test]
    fn whole_lines() {
        assert_eq!(run("a\nb|c\nd", &[DuplicateLine]), "a\nbc\nb|c\nd");
        assert_eq!(run("a[b]", &[DuplicateLine]), "ab[b]");
        assert_eq!(run("a\nb|c\nd", &[DeleteLine]), "a\n|d");
        assert_eq!(run("a\nb|", &[DeleteLine]), "a|");
        assert_eq!(run("a\nb|c\nd", &[MoveLineUp]), "b|c\na\nd");
        assert_eq!(run("a\nb|c\nd", &[MoveLineDown]), "a\nd\nb|c");
        assert_eq!(run("a|\nb", &[MoveLineUp]), "a|\nb");
        assert_eq!(run("x\n[a\nb\n]c", &[MoveLineDown]), "x\nc\n[a\nb]");
        assert_eq!(run("x\n[a\nb]\nc", &[MoveLineUp]), "[a\nb]\nx\nc");
    }

    #[test]
    fn indentation() {
        assert_eq!(run("[a\nb]\nc", &[Tab]), "[\ta\n\tb]\nc");
        assert_eq!(run("[\ta\n    b]", &[Outdent]), "[a\nb]");
        let mut t = text("ab|");
        t.options.insert_spaces = true;
        assert_eq!(t.run(&[Tab]), "ab  |");
        t.options.auto_indent = true;
        assert_eq!(text("  a|").run(&[Newline]), "  a\n|");
        let mut t = text("  a|");
        t.options.auto_indent = true;
        assert_eq!(t.run(&[Newline]), "  a\n  |");
    }

    #[test]
    fn line_operations_use_the_selection_or_everything() {
        assert_eq!(run("c\n[b\na]\n", &[Lines(LineOp::SortAscending)]), "c\n[a\nb]\n");
        assert_eq!(run("c\nb|\na\n", &[Lines(LineOp::SortAscending)]), "a\nb|\nc\n");
        assert_eq!(run("a|\n  b\nc", &[Lines(LineOp::Join)]), "a| b\nc");
        assert_eq!(run("wo|rd x", &[Case(CaseOp::Upper)]), "WO|RD x");
    }

    #[test]
    fn lists_continue_and_end() {
        let mut t = text("1. one|");
        t.options.continue_lists = true;
        assert_eq!(t.run(&[Newline]), "1. one\n2. |");
        assert_eq!(t.run(&[Tab]), "1. one\n\t2. |");
        assert_eq!(t.run(&[Newline]), "1. one\n|");
    }

    #[test]
    fn dragging_text() {
        let drag = |marked: &str, to, copy| {
            let mut t = text(marked);
            Editor { buffer: &mut t.buffer, cursors: &mut t.cursors, navigator: &PlainNavigator, options: &t.options }
                .drop_selection(to, copy);
            t.run(&[])
        };
        assert_eq!(drag("[ab]cd", 4, false), "cd[ab]");
        assert_eq!(drag("ab[cd]", 0, false), "[cd]ab");
        assert_eq!(drag("[ab]cd", 4, true), "abcd[ab]");
        assert_eq!(drag("[ab]cd", 1, false), "[ab]cd");
    }

    #[test]
    fn typing_is_undone_word_by_word() {
        let mut t = text("|");
        for c in "ab cd".chars() {
            t.run(&[Insert(c.into())]);
        }
        assert_eq!(t.run(&[Undo]), "ab |");
        assert_eq!(t.run(&[Undo, Undo]), "|");
        assert_eq!(t.run(&[Redo, Redo, Redo]), "ab cd|");
    }
}
