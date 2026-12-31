//! Turns lines of text into rows on screen. Only the lines that are needed are ever laid out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use egui::text::{LayoutJob, LayoutSection, TextFormat};
use egui::{Align, Color32, Context, FontFamily, FontId, Galley, Stroke, epaint};
use ropey::Rope;

use super::buffer::{line_end, line_start};
use super::edit::Navigator;
use crate::formatting::markdown::{self as md, Alignment, Markdown, Style as MdStyle};
use crate::settings::CursorStyle;
use crate::themes::Colors;

/// Longer lines are shown in several parts, each with its own rows. That keeps files with huge lines usable.
pub const PART: usize = 4000;

/// Hidden syntax keeps its characters, so that positions stay the same, but takes no visible space.
const HIDDEN_SIZE: f32 = 0.01;

const HEADING_SCALE: [f32; 7] = [1.0, 1.8, 1.5, 1.3, 1.15, 1.05, 1.0];

/// The names of the font families, see `fonts`.
pub const EDITOR_FONTS: [&str; 4] = ["editor", "editor-bold", "editor-italic", "editor-bold-italic"];

#[derive(Clone, Debug)]
pub struct ViewStyle {
    pub colors: Colors,
    /// In points of egui.
    pub size: f32,
    pub row_height: f32,
    /// The width of a space.
    pub space: f32,
    pub wrap: bool,
    pub line_numbers: bool,
    pub current_line: bool,
    pub guides: bool,
    pub whitespace: bool,
    pub control_characters: bool,
    pub padding: f32,
    pub cursor: CursorStyle,
    pub blink: bool,
    pub scroll_speed: f32,
    pub scroll_past_end: bool,
    pub tab_width: usize,
    pub drag_text: bool,
}

/// One part of a line with its rows.
pub struct Block {
    pub galley: Arc<Galley>,
    pub line: usize,
    pub part: usize,
    /// The first character in the document, and the number of characters.
    pub start: usize,
    pub len: usize,
    pub height: f32,
    /// The position of the first byte in the document.
    pub byte: usize,
    pub decor: Decor,
}

/// What is painted besides the text.
#[derive(Clone, Debug, Default)]
pub struct Decor {
    pub code: bool,
    pub quote: bool,
    pub rule: bool,
    /// Char offsets of checkboxes and whether they are checked.
    pub tasks: Vec<(usize, bool)>,
    /// The borders of the columns, if this is a row of a table.
    pub table: Option<Rc<[f32]>>,
    pub table_rule: bool,
    /// The first line of a table.
    pub table_top: bool,
}

impl Block {
    pub fn end(&self) -> usize {
        self.start + self.len
    }

    /// Row and column of a character offset within the block. At a soft line break the next row wins.
    pub fn locate(&self, offset: usize) -> (usize, usize) {
        let mut rest = offset.min(self.len);
        let last = self.galley.rows.len().saturating_sub(1);
        for (i, row) in self.galley.rows.iter().enumerate() {
            let len = row.glyphs.len();
            if rest < len || i == last {
                return (i, rest.min(len));
            }
            rest -= len;
        }
        (0, 0)
    }

    pub fn row_start(&self, row: usize) -> usize {
        self.galley.rows[..row].iter().map(|r| r.glyphs.len()).sum()
    }

    pub fn rows(&self) -> usize {
        self.galley.rows.len()
    }

    /// The horizontal position in front of a column.
    pub fn x(&self, row: usize, column: usize) -> f32 {
        let Some(row) = self.galley.rows.get(row) else { return 0.0 };
        let glyphs = &row.glyphs;
        let x = match (column.checked_sub(1).and_then(|i| glyphs.get(i)), glyphs.get(column)) {
            // The space of a tab belongs to the tab, see `Layout::plain`.
            (Some(before), Some(glyph)) if glyph.chr == '\t' => before.max_x(),
            (None, Some(glyph)) if glyph.chr == '\t' => 0.0,
            (_, Some(glyph)) => glyph.pos.x,
            (Some(before), None) => before.max_x(),
            (None, None) => 0.0,
        };
        row.pos.x + x
    }

    /// The column in a row that is closest to a horizontal position.
    pub fn column(&self, row: usize, x: f32) -> usize {
        let Some(len) = self.galley.rows.get(row).map(|r| r.glyphs.len()) else { return 0 };
        // Positions grow from left to right.
        let (mut low, mut high) = (0, len);
        while low < high {
            let middle = (low + high) / 2;
            if (self.x(row, middle) + self.x(row, middle + 1)) / 2.0 <= x { low = middle + 1 } else { high = middle }
        }
        // At the end of a wrapped row the cursor would show up in the next row.
        if low == len && row + 1 < self.rows() { len.saturating_sub(1) } else { low }
    }

    /// Top and bottom of a row relative to the block.
    pub fn row_span(&self, row: usize) -> (f32, f32) {
        match self.galley.rows.get(row) {
            Some(r) if !r.glyphs.is_empty() => (r.min_y(), r.max_y()),
            Some(r) => (r.min_y(), r.min_y() + self.height),
            None => (0.0, self.height),
        }
    }
}

type TableColumns = Rc<[f32]>;

/// The width of table columns stays valid until the text or the font changes.
#[derive(Default)]
pub struct TableCache {
    key: (u64, u32),
    columns: HashMap<usize, TableColumns>,
}

pub struct Layout<'a> {
    pub ctx: &'a Context,
    pub rope: &'a Rope,
    pub revision: u64,
    pub style: &'a ViewStyle,
    pub markdown: Option<&'a Markdown>,
    pub wrap_width: f32,
    pub height: f32,
    /// Lines that show their Markdown syntax.
    pub open_lines: Range<usize>,
    pub tables: &'a RefCell<TableCache>,
}

impl Layout<'_> {
    pub fn lines(&self) -> usize {
        self.rope.len_lines()
    }

    fn line_len(&self, line: usize) -> usize {
        line_end(self.rope, line) - line_start(self.rope, line)
    }

    pub fn parts(&self, line: usize) -> usize {
        self.line_len(line).div_ceil(PART).max(1)
    }

    pub fn part_of(&self, pos: usize) -> (usize, usize) {
        let line = self.rope.char_to_line(pos);
        let part = (pos - line_start(self.rope, line)) / PART;
        (line, part.min(self.parts(line) - 1))
    }

    pub fn next(&self, line: usize, part: usize) -> Option<(usize, usize)> {
        if part + 1 < self.parts(line) {
            Some((line, part + 1))
        } else {
            (line + 1 < self.lines()).then_some((line + 1, 0))
        }
    }

    pub fn previous(&self, line: usize, part: usize) -> Option<(usize, usize)> {
        if part > 0 {
            return Some((line, part - 1));
        }
        let line = line.checked_sub(1)?;
        Some((line, self.parts(line) - 1))
    }

    pub fn block(&self, line: usize, part: usize) -> Block {
        let start = line_start(self.rope, line) + part * PART;
        let end = (start + PART).min(line_end(self.rope, line)).max(start);
        let text = self.rope.slice(start..end).to_string();
        let byte = self.rope.char_to_byte(start);
        let mut decor = Decor::default();
        let job = match self.markdown {
            Some(markdown) => self.formatted(markdown, line, &text, byte, &mut decor),
            None => self.plain(&text),
        };
        let galley = self.ctx.fonts_mut(|f| f.layout_job(job));
        let height = if galley.rows.is_empty() { self.style.row_height } else { galley.size().y };
        Block { galley, line, part, start, len: end - start, height: height.max(1.0), byte, decor }
    }

    fn format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::new(self.style.size, FontFamily::Name(EDITOR_FONTS[0].into())),
            color,
            line_height: Some(self.style.row_height),
            valign: Align::Center,
            ..Default::default()
        }
    }

    fn job(&self) -> LayoutJob {
        let mut job = LayoutJob { break_on_newline: false, keep_trailing_whitespace: true, ..Default::default() };
        if self.style.wrap {
            job.wrap.max_width = self.wrap_width.max(self.style.space * 4.0);
        }
        job
    }

    fn plain(&self, text: &str) -> LayoutJob {
        let mut job = self.job();
        let mut column = 0;
        self.append(&mut job, text, &self.format(self.style.colors.editor_text), 0.0, &mut column);
        if job.sections.is_empty() {
            job.sections.push(LayoutSection::new((0..0).into_range(), self.format(self.style.colors.editor_text)));
        }
        job
    }

    /// Adds text and gives tabs and control characters their own look. The number of characters never changes.
    fn append(&self, job: &mut LayoutJob, text: &str, format: &TextFormat, mut lead: f32, column: &mut usize) {
        let mut rest = text;
        while !rest.is_empty() {
            let special = |c: char| c == '\t' || c.is_control() || (self.style.control_characters && is_invisible(c));
            let end = rest.find(special).unwrap_or(rest.len());
            if end > 0 {
                job.append(&rest[..end], lead, format.clone());
                *column += rest[..end].chars().count();
                lead = 0.0;
            }
            let Some(c) = rest[end..].chars().next() else { break };
            if c == '\t' {
                // The glyph of a tab is one space wide, the way to the tab stop goes in front of it.
                let width = self.style.tab_width - *column % self.style.tab_width;
                job.append("\t", lead + (width - 1) as f32 * self.style.space, format.clone());
                *column += width;
            } else {
                let symbol = match c {
                    '\0'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or('·'),
                    '\u{7f}' => '␡',
                    _ => '◊',
                };
                let color = self.style.colors.whitespace;
                job.append(symbol.encode_utf8(&mut [0; 4]), lead, TextFormat { color, ..format.clone() });
                *column += 1;
            }
            lead = 0.0;
            rest = &rest[end + c.len_utf8()..];
        }
    }

    fn md_format(&self, style: MdStyle, open: bool) -> TextFormat {
        let colors = &self.style.colors;
        let marker = style.has(md::MARKER) && !style.has(md::RULE);
        let hidden = (style.has(md::MARKER) && !open) || (style.has(md::TASK) && !open);
        let color = if hidden {
            Color32::TRANSPARENT
        } else if marker {
            colors.text_muted
        } else if style.heading > 0 {
            colors.heading
        } else if style.has(md::LINK) {
            colors.link
        } else if style.has(md::CODE | md::CODE_BLOCK) {
            colors.code
        } else if style.has(md::QUOTE) {
            colors.quote
        } else {
            colors.editor_text
        };
        let mut format = self.format(color);
        let family = style.has(md::BOLD) as usize + 2 * style.has(md::ITALIC) as usize;
        format.font_id.family = FontFamily::Name(EDITOR_FONTS[family].into());
        let scale = HEADING_SCALE[style.heading.min(6) as usize];
        format.font_id.size *= scale;
        format.line_height = Some((self.style.row_height * scale).round());
        // A checkbox is painted in the space of its characters.
        if hidden && !style.has(md::TASK) {
            format.font_id.size = HIDDEN_SIZE;
            return format;
        }
        if style.has(md::CODE) && !style.has(md::CODE_BLOCK) {
            format.background = colors.code_background;
        }
        if style.has(md::LINK) && !marker {
            format.underline = Stroke::new(1.0, color);
        }
        if style.has(md::STRIKE) && !marker {
            format.strikethrough = Stroke::new(1.0, color);
        }
        format
    }

    /// Adds a part of the document with its styles. `range` is in bytes and lies within one line.
    fn append_styled(
        &self,
        job: &mut LayoutJob,
        markdown: &Markdown,
        line_text: &str,
        line_byte: usize,
        range: Range<usize>,
        open: bool,
        mut lead: f32,
    ) {
        let mut column = job.text.chars().count();
        let mut at = range.start;
        let is_task = markdown.segments_in(range.clone()).iter().any(|s| s.style.has(md::TASK));
        let mut add = |job: &mut LayoutJob, piece: Range<usize>, style: MdStyle| {
            if piece.is_empty() {
                return;
            }
            let text = &line_text[piece.start - line_byte..piece.end - line_byte];
            let format = self.md_format(style, open);
            let is_bullet = style.has(md::BULLET) && !open;
            // The space goes in front of the first visible character.
            let used = if format.font_id.size == HIDDEN_SIZE { 0.0 } else { std::mem::take(&mut lead) };
            // The checkbox of a task takes the place of the bullet.
            let text = if !is_bullet {
                text
            } else if is_task {
                " "
            } else {
                "•"
            };
            self.append(job, text, &format, used, &mut column);
        };
        for segment in markdown.segments_in(range.clone()) {
            let (start, end) = (segment.range.start.max(range.start), segment.range.end.min(range.end));
            if start > at {
                add(job, at..start, MdStyle::default());
            }
            if end > start {
                add(job, start..end, segment.style);
                at = end;
            }
        }
        add(job, at..range.end, MdStyle::default());
    }

    fn formatted(&self, markdown: &Markdown, line: usize, text: &str, byte: usize, decor: &mut Decor) -> LayoutJob {
        let range = byte..byte + text.len();
        // The line ending counts, so that empty lines inside of a block belong to it.
        let segments = markdown.segments_in(byte..byte + text.len() + 1);
        decor.code = segments.iter().any(|s| s.style.has(md::CODE_BLOCK));
        decor.quote = segments.iter().any(|s| s.style.has(md::QUOTE));
        let open = self.open_lines.contains(&line);
        decor.rule = !open && segments.iter().any(|s| s.style.has(md::RULE));
        let mut job = self.job();
        if let Some((index, table)) = markdown.table_at(byte).filter(|_| !text.is_empty()) {
            let columns = self.table_columns(markdown, index);
            job.wrap.max_width = f32::INFINITY;
            let cells = table.rows.iter().find(|row| row.first().is_some_and(|c| range.contains(&c.start)));
            decor.table = Some(columns.clone());
            decor.table_rule = cells.is_none();
            decor.table_top = range.contains(&table.range.start);
            if open {
                self.append_styled(&mut job, markdown, text, byte, range.clone(), true, 0.0);
            } else if let Some(cells) = cells {
                let (mut at, mut x) = (range.start, 0.0);
                for (i, cell) in cells.iter().enumerate().take(columns.len() - 1) {
                    let (start, end) = (cell.start.max(at), cell.end.min(range.end).max(cell.start.max(at)));
                    self.append_hidden(&mut job, &text[at - byte..start - byte]);
                    let width = if end > start { self.measure(markdown, start..end) } else { 0.0 };
                    let free = (columns[i + 1] - columns[i] - self.style.space * 2.0 - width).max(0.0);
                    let shift = match table.align.get(i) {
                        Some(Alignment::Right) => free,
                        Some(Alignment::Center) => free / 2.0,
                        _ => 0.0,
                    };
                    let left = columns[i] + self.style.space + shift;
                    self.append_styled(&mut job, markdown, text, byte, start..end, false, left - x);
                    if end > start {
                        x = left + width;
                    }
                    at = end;
                }
                self.append_hidden(&mut job, &text[at - byte..]);
            } else {
                self.append_hidden(&mut job, text);
                for section in &mut job.sections {
                    section.format.line_height = Some(self.style.space.max(4.0).round());
                }
            }
        } else {
            let lead = if decor.quote { self.style.space * 2.0 } else { 0.0 };
            self.append_styled(&mut job, markdown, text, byte, range.clone(), open, lead);
            for segment in segments.iter().filter(|s| !open && s.style.has(md::TASK) && s.range.start >= byte) {
                let offset = text[..segment.range.start - byte].chars().count();
                decor.tasks.push((offset, segment.style.has(md::TASK_DONE)));
            }
            // Wrapped rows of a list item start below its text.
            if let Some(marker) = crate::formatting::commands::list_marker(text)
                && !decor.code
            {
                let indent = marker.chars().map(|c| if c == '\t' { self.style.tab_width } else { 1 }).sum::<usize>();
                job.sections[0].wrap_indent = indent as f32 * self.style.space;
            } else {
                job.sections.iter_mut().take(1).for_each(|s| s.wrap_indent = lead);
            }
        }
        if job.sections.is_empty() {
            job.sections.push(LayoutSection::new((0..0).into_range(), self.format(self.style.colors.editor_text)));
        }
        job
    }

    fn append_hidden(&self, job: &mut LayoutJob, text: &str) {
        if !text.is_empty() {
            let mut format = self.format(Color32::TRANSPARENT);
            format.font_id.size = HIDDEN_SIZE;
            // Tabs would keep their size.
            job.append(&text.replace('\t', " "), 0.0, format);
        }
    }

    fn measure(&self, markdown: &Markdown, bytes: Range<usize>) -> f32 {
        let text = self.rope.byte_slice(bytes.clone()).to_string();
        let mut job = LayoutJob { break_on_newline: false, keep_trailing_whitespace: true, ..Default::default() };
        self.append_styled(&mut job, markdown, &text, bytes.start, bytes, false, 0.0);
        self.ctx.fonts_mut(|f| f.layout_job(job)).size().x
    }

    /// Where each column of a table starts, and where the last one ends.
    fn table_columns(&self, markdown: &Markdown, index: usize) -> TableColumns {
        let key = (self.revision, self.style.size.to_bits());
        let mut cache = self.tables.borrow_mut();
        if cache.key != key {
            *cache = TableCache { key, columns: HashMap::new() };
        }
        if let Some(columns) = cache.columns.get(&index) {
            return columns.clone();
        }
        let rows = &markdown.tables[index].rows;
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![self.style.space * 3.0; count];
        for (i, cell) in rows.iter().flat_map(|row| row.iter().enumerate()) {
            if !cell.is_empty() {
                widths[i] = widths[i].max(self.measure(markdown, cell.clone()));
            }
        }
        let mut x = 0.0;
        let mut columns = vec![0.0];
        for width in widths {
            x += width + self.style.space * 2.0;
            columns.push(x);
        }
        let columns: TableColumns = columns.into();
        cache.columns.insert(index, columns.clone());
        columns
    }
}

/// Characters that change the text without being visible.
pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

trait IntoByteRange {
    fn into_range(self) -> epaint::text::ByteRange;
}

impl IntoByteRange for Range<usize> {
    fn into_range(self) -> epaint::text::ByteRange {
        epaint::text::ByteIndex(self.start)..epaint::text::ByteIndex(self.end)
    }
}

impl Navigator for Layout<'_> {
    fn vertical(&self, _: &Rope, pos: usize, goal_x: Option<f32>, rows: isize) -> (usize, f32) {
        let (mut line, mut part) = self.part_of(pos);
        let mut block = self.block(line, part);
        let (mut row, column) = block.locate(pos - block.start);
        let x = goal_x.unwrap_or_else(|| block.x(row, column));
        for _ in 0..rows.unsigned_abs() {
            if rows > 0 {
                if row + 1 < block.rows() {
                    row += 1;
                } else if let Some(next) = self.next(line, part) {
                    (line, part) = next;
                    block = self.block(line, part);
                    row = 0;
                } else {
                    return (block.end(), x);
                }
            } else if row > 0 {
                row -= 1;
            } else if let Some(previous) = self.previous(line, part) {
                (line, part) = previous;
                block = self.block(line, part);
                row = block.rows().saturating_sub(1);
            } else {
                return (block.start, x);
            }
        }
        (block.start + block.row_start(row) + block.column(row, x), x)
    }

    fn row(&self, _: &Rope, pos: usize) -> Range<usize> {
        let (line, part) = self.part_of(pos);
        let block = self.block(line, part);
        let (row, _) = block.locate(pos - block.start);
        let start = block.start + block.row_start(row);
        let len = block.galley.rows.get(row).map_or(0, |r| r.glyphs.len());
        // The end of a wrapped row belongs to the next row.
        let end = if row + 1 < block.rows() { start + len.saturating_sub(1) } else { start + len };
        start..end
    }

    fn page_rows(&self) -> isize {
        ((self.height / self.style.row_height) as isize - 1).max(1)
    }
}
