//! Splits Markdown into styled segments for the formatted view.

use std::ops::Range;

pub use pulldown_cmark::Alignment;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// Larger documents are only shown as plain text, because every edit parses the text again.
pub const MAX_FORMATTED: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// 1 to 6, or 0 for body text.
    pub heading: u8,
    pub flags: u16,
}

pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 1 << 1;
pub const STRIKE: u16 = 1 << 2;
pub const CODE: u16 = 1 << 3;
pub const LINK: u16 = 1 << 4;
pub const QUOTE: u16 = 1 << 5;
/// Syntax that is only shown on the line that is being edited.
pub const MARKER: u16 = 1 << 6;
pub const CODE_BLOCK: u16 = 1 << 7;
pub const BULLET: u16 = 1 << 8;
pub const TASK: u16 = 1 << 9;
pub const TASK_DONE: u16 = 1 << 10;
pub const RULE: u16 = 1 << 11;
pub const TABLE: u16 = 1 << 12;

impl Style {
    pub fn has(self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    fn with(self, flag: u16) -> Self {
        Self { flags: self.flags | flag, ..self }
    }
}

/// Ranges are byte offsets into the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub range: Range<usize>,
    pub rows: Vec<Vec<Range<usize>>>,
    pub align: Vec<Alignment>,
}

#[derive(Clone, Debug, Default)]
pub struct Markdown {
    /// Sorted and without overlaps. Text between segments has no style.
    pub segments: Vec<Segment>,
    pub links: Vec<(Range<usize>, String)>,
    pub images: Vec<(Range<usize>, String)>,
    pub tables: Vec<Table>,
}

impl Markdown {
    pub fn parse(text: &str) -> Self {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut out = Builder { text, result: Self::default(), end: 0, stack: vec![Style::default()] };
        for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
            out.event(event, range);
        }
        out.result
    }

    /// The segments that touch a byte range.
    pub fn segments_in(&self, range: Range<usize>) -> &[Segment] {
        let first = self.segments.partition_point(|s| s.range.end <= range.start);
        let last = self.segments.partition_point(|s| s.range.start < range.end);
        &self.segments[first..last.max(first)]
    }

    pub fn table_at(&self, byte: usize) -> Option<(usize, &Table)> {
        let index = self.tables.partition_point(|t| t.range.end <= byte);
        self.tables.get(index).filter(|t| t.range.start <= byte).map(|t| (index, t))
    }

    pub fn link_at(&self, byte: usize) -> Option<&str> {
        self.links.iter().find(|(range, _)| range.contains(&byte)).map(|(_, target)| target.as_str())
    }
}

struct Builder<'a> {
    text: &'a str,
    result: Markdown,
    /// Everything before this offset has its segments.
    end: usize,
    stack: Vec<Style>,
}

impl Builder<'_> {
    fn style(&self) -> Style {
        *self.stack.last().expect("the stack always holds the base style")
    }

    fn push(&mut self, range: Range<usize>, style: Style) {
        if range.start >= self.end && range.end > range.start {
            self.end = range.end;
            self.result.segments.push(Segment { range, style });
        }
    }

    /// Text that the parser skipped is syntax. Indentation stays visible.
    fn gap(&mut self, to: usize) {
        let style = self.style();
        while self.end < to {
            let start = self.end;
            let text = &self.text[start..to];
            let line = text.split_inclusive('\n').next().unwrap_or(text);
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            let is_blank = line.trim().is_empty();
            let visible = if is_blank { line.len() } else { indent };
            self.push(start..start + visible, style);
            self.push(start + visible..start + line.len(), style.with(MARKER));
        }
    }

    fn leaf(&mut self, range: Range<usize>, flag: u16) {
        self.gap(range.start);
        self.push(range, self.style().with(flag));
    }

    fn event(&mut self, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => {
                let end = match tag {
                    // The rest of a block, for example a closing fence.
                    TagEnd::CodeBlock | TagEnd::Heading(_) | TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow => {
                        range.start + self.text[range.clone()].trim_end_matches('\n').len()
                    }
                    TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image => {
                        range.end
                    }
                    _ => self.end,
                };
                self.gap(end);
                self.stack.pop();
            }
            Event::Text(_) | Event::Html(_) | Event::InlineHtml(_) => self.leaf(range, 0),
            Event::Code(_) => {
                let ticks = self.text[range.clone()].bytes().take_while(|b| *b == b'`').count();
                self.leaf(range.start..range.start + ticks, CODE | MARKER);
                self.push(range.start + ticks..range.end - ticks, self.style().with(CODE));
                self.push(range.end - ticks..range.end, self.style().with(CODE | MARKER));
            }
            Event::TaskListMarker(done) => self.leaf(range, if done { TASK | TASK_DONE } else { TASK }),
            Event::Rule => {
                let line = range.start + self.text[range.clone()].trim_end().len();
                self.leaf(range.start..line, RULE | MARKER);
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag, range: Range<usize>) {
        let style = self.style();
        let new = match tag {
            Tag::Heading { level, .. } => {
                self.gap(range.start);
                Style { heading: level as u8, ..style }.with(BOLD)
            }
            Tag::Emphasis => style.with(ITALIC),
            Tag::Strong => style.with(BOLD),
            Tag::Strikethrough => style.with(STRIKE),
            Tag::BlockQuote(_) => {
                self.gap(range.start);
                style.with(QUOTE)
            }
            Tag::CodeBlock(kind) => {
                self.gap(range.start);
                if matches!(kind, CodeBlockKind::Indented) {
                    // The indentation in front of the first line already belongs to the block.
                    self.end = self.end.min(range.start);
                }
                style.with(CODE_BLOCK)
            }
            Tag::Link { dest_url, .. } => {
                self.gap(range.start);
                self.result.links.push((range, dest_url.into_string()));
                style.with(LINK)
            }
            Tag::Image { dest_url, .. } => {
                self.gap(range.start);
                self.result.images.push((range, dest_url.into_string()));
                style.with(LINK)
            }
            Tag::Item => {
                self.gap(range.start);
                if let Some(marker) = super::commands::list_marker(&self.text[range.clone()]) {
                    // The checkbox has its own event.
                    let len = marker.find('[').unwrap_or(marker.len());
                    let bullet = marker.starts_with(['-', '*', '+']);
                    self.push(range.start..range.start + 1, style.with(if bullet { BULLET } else { 0 }));
                    self.push(range.start + 1..range.start + len, style);
                }
                style
            }
            Tag::Table(align) => {
                self.gap(range.start);
                self.result.tables.push(Table { range, rows: Vec::new(), align });
                style.with(TABLE)
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = self.result.tables.last_mut() {
                    table.rows.push(Vec::new());
                }
                if matches!(tag, Tag::TableHead) { style.with(BOLD) } else { style }
            }
            Tag::TableCell => {
                if let Some(row) = self.result.tables.last_mut().and_then(|t| t.rows.last_mut()) {
                    let text = &self.text[range.clone()];
                    let start = range.start + (text.len() - text.trim_start().len());
                    row.push(start..(range.start + text.trim_end().len()).max(start));
                }
                style
            }
            _ => style,
        };
        self.stack.push(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with markers removed, and the style of one part of it.
    fn visible(text: &str) -> String {
        let markdown = Markdown::parse(text);
        let mut out = String::new();
        let mut end = 0;
        for segment in &markdown.segments {
            out += &text[end..segment.range.start];
            if !segment.style.has(MARKER) {
                out += &text[segment.range.clone()];
            }
            end = segment.range.end;
        }
        out + &text[end..]
    }

    fn style_of(text: &str, part: &str) -> Style {
        let at = text.find(part).unwrap();
        Markdown::parse(text).segments.iter().find(|s| s.range.contains(&at)).map(|s| s.style).unwrap_or_default()
    }

    #[test]
    fn syntax_is_separated_from_text() {
        assert_eq!(visible("# Title **bold**\n\ntext *it* ~~no~~ `code`"), "Title bold\n\ntext it no code");
        assert_eq!(visible("see [here](https://a.b) or <https://c.d>"), "see here or https://c.d");
        assert_eq!(visible("> quote\n> more"), "quote\nmore");
        assert_eq!(visible("- one\n  - two\n1. three"), "- one\n  - two\n1. three");
        assert_eq!(visible("a \\* b"), "a * b");
        assert_eq!(visible("```rs\nlet x;\n```\nend"), "let x;\n\nend");
        assert_eq!(visible("plain\n\n    code"), "plain\n\n    code");
    }

    #[test]
    fn styles() {
        assert_eq!(style_of("## A ***b***", "b"), Style { heading: 2, flags: BOLD | ITALIC });
        assert!(style_of("- [x] done", "[x]").has(TASK_DONE));
        assert!(style_of("- [ ] open", "-").has(BULLET));
        assert!(style_of("a\n\n---\n\nb", "---").has(RULE));
        assert!(style_of("> *q*", "q").has(QUOTE | ITALIC));
    }

    #[test]
    fn links_and_tables_are_listed() {
        let markdown = Markdown::parse("[a](b) ![c](d.png)\n\n| x | y |\n|---|---|\n| 1 |  |\n");
        assert_eq!(markdown.link_at(1), Some("b"));
        assert_eq!(markdown.images[0].1, "d.png");
        let table = &markdown.tables[0];
        assert_eq!(table.rows.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        assert!(markdown.table_at(table.range.start).is_some());
        assert!(markdown.table_at(0).is_none());
    }

    #[test]
    fn segments_are_sorted_and_do_not_overlap() {
        for text in [
            "# a\n\n* b\n\n  c **d *e* f**\n\n> - g `h` ``i ` j``\n\n| *k* | l\\|m |\n|:-:|--|\n| n | [o](p \"q\") |\n\n<b>r</b> &amp; \\\\ s  \nt\n",
            "1) a\n   1) b\n\n\ttab\n~~~\nx\n~~~\n***\nSetext\n===\n",
            "[ref]\n\n[ref]: http://x.y\n\n- [ ] a\n- [X] b\n\n\n",
        ] {
            let markdown = Markdown::parse(text);
            assert!(markdown.segments.windows(2).all(|w| w[0].range.end <= w[1].range.start), "{text}");
            assert!(markdown.segments.iter().all(|s| text.get(s.range.clone()).is_some()), "{text}");
        }
    }
}
