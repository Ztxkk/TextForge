//! The formatting commands. They write Markdown into the text.

use std::ops::Range;

use ropey::Rope;
use serde::{Deserialize, Serialize};

use super::markdown::{MARKER, Markdown};
use super::table::{self, TableOp};
use crate::editor::buffer::{Edit, Selection, Selections, line_end, line_start, map_position, word_at};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FormatCommand {
    Bold,
    Italic,
    Strikethrough,
    Code,
    /// 1 to 6, or 0 for body text.
    Heading(u8),
    BulletList,
    NumberedList,
    TaskList,
    Quote,
    Link {
        text: String,
        url: String,
    },
    InsertTable {
        columns: usize,
        rows: usize,
    },
    Table(TableOp),
    /// Checks or unchecks the task at a char position.
    ToggleTask(usize),
    Clear,
}

/// The edits for a command and the selections in the new text.
pub fn run(rope: &Rope, selections: &Selections, command: &FormatCommand) -> (Vec<Edit>, Selections) {
    match command {
        FormatCommand::Bold => inline(rope, selections, "**"),
        FormatCommand::Italic => inline(rope, selections, "*"),
        FormatCommand::Strikethrough => inline(rope, selections, "~~"),
        FormatCommand::Code => inline(rope, selections, "`"),
        FormatCommand::Heading(level) => prefix(rope, selections, |lines| {
            let marker = "#".repeat(*level as usize) + if *level > 0 { " " } else { "" };
            let all_set = lines.iter().all(|l| heading_prefix(l) == marker);
            lines
                .iter()
                .map(|l| (heading_prefix(l).len(), if all_set { String::new() } else { marker.clone() }))
                .collect()
        }),
        FormatCommand::BulletList => list(rope, selections, |_| "- ".into()),
        FormatCommand::NumberedList => list(rope, selections, |i| format!("{}. ", i + 1)),
        FormatCommand::TaskList => list(rope, selections, |_| "- [ ] ".into()),
        FormatCommand::Quote => prefix(rope, selections, |lines| {
            let all_set = lines.iter().all(|l| l.starts_with("> "));
            lines.iter().map(|_| if all_set { (2, String::new()) } else { (0, "> ".into()) }).collect()
        }),
        FormatCommand::Link { text, url } => {
            let range = selections.primary().range();
            let url = if url.contains([' ', '(', ')']) { format!("<{url}>") } else { url.clone() };
            let link = format!("[{}]({url})", text.replace('[', "\\[").replace(']', "\\]"));
            let end = range.start + link.chars().count();
            (vec![Edit::new(range, link)], Selections::single(Selection::caret(end)))
        }
        FormatCommand::InsertTable { columns, rows } => insert_table(rope, selections, *columns, *rows),
        FormatCommand::Table(op) => table::run(rope, selections, *op),
        FormatCommand::ToggleTask(pos) => {
            let mark = pos + 1;
            let done = rope.get_char(mark).is_some_and(|c| c != ' ');
            (vec![Edit::new(mark..mark + 1, if done { " " } else { "x" })], selections.clone())
        }
        FormatCommand::Clear => clear(rope, selections),
    }
}

/// The list marker at the start of a line, with indentation and checkbox.
pub fn list_marker(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches([' ', '\t']);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let mark = match rest.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' if digits == 0 => 1,
        b'.' | b')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    let mut len = line.len() - rest.len() + mark;
    if !line[len..].starts_with([' ', '\t']) {
        return None;
    }
    len += 1;
    if let Some(task) = line[len..].get(..4)
        && matches!(task, "[ ] " | "[x] " | "[X] ")
    {
        len += 4;
    }
    Some(&line[..len])
}

/// The marker for the item after this one.
pub fn next_marker(marker: &str) -> String {
    let marker = marker.replace("[x]", "[ ]").replace("[X]", "[ ]");
    let digits: String = marker.chars().filter(char::is_ascii_digit).collect();
    match digits.parse::<u64>() {
        Ok(number) => marker.replacen(&digits, &(number + 1).to_string(), 1),
        Err(_) => marker,
    }
}

fn heading_prefix(line: &str) -> &str {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&level) && line[level..].starts_with(' ') { &line[..level + 1] } else { "" }
}

/// The parts of a selection that a marker can enclose: one per line, without spaces at the edges.
fn inline_parts(rope: &Rope, selection: &Selection) -> Vec<Range<usize>> {
    let selected = if selection.is_empty() {
        let word = word_at(rope, selection.head);
        let is_word = rope.slice(word.clone()).chars().all(char::is_alphanumeric);
        if is_word { word } else { selection.range() }
    } else {
        selection.range()
    };
    let lines = rope.char_to_line(selected.start)..=rope.char_to_line(selected.end);
    lines
        .filter_map(|line| {
            let mut start = selected.start.max(line_start(rope, line));
            let mut end = selected.end.min(line_end(rope, line));
            while start < end && rope.char(start).is_whitespace() {
                start += 1;
            }
            while end > start && rope.char(end - 1).is_whitespace() {
                end -= 1;
            }
            (start < end || selected.is_empty()).then_some(start..end)
        })
        .collect()
}

/// How many `mark` characters stand directly around a range, on each side.
fn marks_around(rope: &Rope, range: &Range<usize>, mark: char) -> usize {
    let before = rope.chars_at(range.start).reversed().take_while(|c| *c == mark).count();
    let after = rope.chars_at(range.end).take_while(|c| *c == mark).count();
    before.min(after)
}

fn inline(rope: &Rope, selections: &Selections, marker: &str) -> (Vec<Edit>, Selections) {
    let mark = marker.chars().next().unwrap_or('*');
    let width = marker.len();
    let is_set = |range: &Range<usize>| {
        let count = marks_around(rope, range, mark);
        // `***` is bold and italic at once.
        if marker == "*" { count % 2 == 1 } else { count >= width }
    };
    let parts: Vec<Range<usize>> = selections
        .list()
        .iter()
        .flat_map(|s| inline_parts(rope, s))
        .map(|mut range| {
            // Markers that were selected along with the text count as outside.
            while range.len() >= 2 && rope.char(range.start) == mark && rope.char(range.end - 1) == mark {
                range = range.start + 1..range.end - 1;
            }
            range
        })
        .collect();
    let remove = !parts.is_empty() && parts.iter().all(is_set);
    let mut edits = Vec::new();
    for part in &parts {
        if remove {
            edits.push(Edit::new(part.start - width..part.start, ""));
            edits.push(Edit::new(part.end..part.end + width, ""));
        } else if !is_set(part) {
            edits.push(Edit::insert(part.start, marker));
            edits.push(Edit::insert(part.end, marker));
        }
    }
    let inside = |pos: usize| {
        let added = edits.iter().step_by(2).filter(|e| e.range.is_empty() && e.range.start == pos).count() * width;
        map_position(pos, &edits) + added
    };
    let selections = selections.map(|s| {
        if s.is_empty() {
            return Selection::caret(inside(s.head));
        }
        let (start, end) = (inside(s.start()), map_position(s.end(), &edits));
        if s.head >= s.anchor { Selection::new(start, end) } else { Selection::new(end, start) }
    });
    (edits, selections)
}

/// Changes the start of every selected line. `f` returns how much to remove and what to put there instead.
fn prefix(
    rope: &Rope,
    selections: &Selections,
    f: impl Fn(&[String]) -> Vec<(usize, String)>,
) -> (Vec<Edit>, Selections) {
    let mut lines: Vec<usize> = Vec::new();
    for s in selections.list() {
        let (first, last) = (rope.char_to_line(s.start()), rope.char_to_line(s.end()));
        let last = if last > first && line_start(rope, last) == s.end() { last - 1 } else { last };
        lines.extend(first..=last);
    }
    lines.dedup();
    if lines.len() > 1 {
        lines.retain(|l| line_start(rope, *l) < line_end(rope, *l));
    }
    let texts: Vec<String> =
        lines.iter().map(|l| rope.slice(line_start(rope, *l)..line_end(rope, *l)).to_string()).collect();
    let mut edits = Vec::new();
    for (line, (remove, insert)) in lines.iter().zip(f(&texts)) {
        let start = line_start(rope, *line);
        edits.push(Edit::new(start..start + remove, insert));
    }
    let after = |pos: usize| {
        // A position at the start of the line, or inside the old marker, goes behind the new marker.
        let hit = edits.iter().find(|e| e.range.start <= pos && pos <= e.range.end);
        match hit {
            Some(edit) => map_position(edit.range.start, &edits) + edit.text.chars().count(),
            None => map_position(pos, &edits),
        }
    };
    let selections = selections.map(|s| {
        if s.is_empty() {
            return Selection::caret(after(s.head));
        }
        let (start, end) = (map_position(s.start(), &edits), after(s.end()));
        if s.head >= s.anchor { Selection::new(start, end) } else { Selection::new(end, start) }
    });
    (edits, selections)
}

fn list(rope: &Rope, selections: &Selections, marker: impl Fn(usize) -> String) -> (Vec<Edit>, Selections) {
    prefix(rope, selections, |lines| {
        let kind = |m: &str| (m.contains('['), m.trim_start().starts_with(|c: char| c.is_ascii_digit()));
        let all_set = lines.iter().all(|l| list_marker(l).is_some_and(|m| kind(m) == kind(&marker(0))));
        lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let old = list_marker(line).unwrap_or(&line[..line.len() - line.trim_start().len()]);
                let indent: String = old.chars().take_while(|c| c.is_whitespace()).collect();
                (old.len(), if all_set { indent } else { indent + &marker(i) })
            })
            .collect()
    })
}

fn insert_table(rope: &Rope, selections: &Selections, columns: usize, rows: usize) -> (Vec<Edit>, Selections) {
    let pos = selections.primary().end();
    let line = rope.char_to_line(pos);
    let (start, end) = (line_start(rope, line), line_end(rope, line));
    // A table needs an empty line around it.
    let on_empty_line = start == end;
    let line_before_is_empty = line == 0 || line_start(rope, line - 1) == line_end(rope, line - 1);
    let before = match (on_empty_line, line_before_is_empty) {
        (true, true) => "",
        (true, false) => "\n",
        _ => "\n\n",
    };
    let line_after_is_empty = line + 1 >= rope.len_lines() || line_start(rope, line + 1) == line_end(rope, line + 1);
    let after = if line_after_is_empty { "\n" } else { "\n\n" };
    let mut cells = vec![vec![String::new(); columns.max(1)]; rows.max(1) + 1];
    let text = table::render(&mut cells, &vec![table::Align::None; columns.max(1)]);
    let caret = end + before.chars().count() + 2;
    (vec![Edit::insert(end, format!("{before}{text}{after}"))], Selections::single(Selection::caret(caret)))
}

fn clear(rope: &Rope, selections: &Selections) -> (Vec<Edit>, Selections) {
    let mut edits: Vec<Edit> = Vec::new();
    for s in selections.list() {
        let lines = rope.char_to_line(s.start())..=rope.char_to_line(s.end());
        for line in lines {
            let start = line_start(rope, line);
            let whole = s.is_empty() || (s.start() <= start && line_end(rope, line) <= s.end());
            let text = rope.slice(start..line_end(rope, line)).to_string();
            let marker = list_marker(&text).map_or(0, str::len);
            if whole && marker > 0 {
                edits.push(Edit::new(start..start + marker, ""));
            }
            let body = &text[if whole { marker } else { 0 }..];
            let mut chars = start + text[..text.len() - body.len()].chars().count();
            let mut byte = 0;
            for segment in &Markdown::parse(body).segments {
                chars += body[byte..segment.range.start].chars().count();
                let len = body[segment.range.clone()].chars().count();
                if segment.style.has(MARKER) && (whole || (s.start() <= chars + len && chars <= s.end())) {
                    edits.push(Edit::new(chars..chars + len, ""));
                }
                chars += len;
                byte = segment.range.end;
            }
        }
    }
    edits.dedup();
    let selections = selections.map(|s| Selection::new(map_position(s.anchor, &edits), map_position(s.head, &edits)));
    (edits, selections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::buffer::{Buffer, EditKind};

    /// Runs a command on the text between `[` and `]` (or at `^`) and marks the selection in the result.
    fn format(marked: &str, command: FormatCommand) -> String {
        let anchor = marked.find(['«', '^']).unwrap();
        let start = marked[..anchor].chars().count();
        let end = marked.find('»').map_or(start, |i| marked[..i].chars().count() - 1);
        let plain = marked.replace(['«', '»', '^'], "");
        let selections = Selections::single(Selection::new(start, end));
        let mut buffer = Buffer::new(Rope::from_str(&plain));
        let (edits, after) = run(buffer.rope(), &selections, &command);
        buffer.apply(&edits, EditKind::Other, &selections);
        let mut chars: Vec<String> = buffer.rope().chars().map(String::from).collect();
        chars.push(String::new());
        let s = after.primary();
        if s.is_empty() {
            chars[s.head].insert(0, '^');
        } else {
            chars[s.end()].insert(0, '»');
            chars[s.start()].insert(0, '«');
        }
        chars.concat()
    }

    #[test]
    fn inline_markers_toggle() {
        use FormatCommand::*;
        assert_eq!(format("a «b c» d", Bold), "a **«b c»** d");
        assert_eq!(format("a **«b c»** d", Bold), "a «b c» d");
        assert_eq!(format("a «**b**» d", Bold), "a «b» d");
        assert_eq!(format("a **«b»** d", Italic), "a ***«b»*** d");
        assert_eq!(format("a ***«b»*** d", Italic), "a **«b»** d");
        assert_eq!(format("wo^rd", Italic), "*wo^rd*");
        assert_eq!(format("a ^", Bold), "a **^**");
        assert_eq!(format("«a \nb»", Strikethrough), "~~«a~~ \n~~b»~~");
    }

    #[test]
    fn line_markers_toggle_and_replace_each_other() {
        use FormatCommand::*;
        assert_eq!(format("a^", Heading(2)), "## a^");
        assert_eq!(format("## a^", Heading(2)), "a^");
        assert_eq!(format("## a^", Heading(1)), "# a^");
        assert_eq!(format("### ^a", Heading(0)), "^a");
        assert_eq!(format("«a\n\nb»", NumberedList), "«1. a\n\n2. b»");
        assert_eq!(format("«1. a\n2. b»", BulletList), "«- a\n- b»");
        assert_eq!(format("«- a\n- b»", BulletList), "«a\nb»");
        assert_eq!(format("- a^", TaskList), "- [ ] a^");
        assert_eq!(format("a^", Quote), "> a^");
    }

    #[test]
    fn links_tables_and_tasks() {
        let link = FormatCommand::Link { text: "x".into(), url: "a b".into() };
        assert_eq!(format("«x» y", link), "[x](<a b>)^ y");
        let table = FormatCommand::InsertTable { columns: 2, rows: 1 };
        assert_eq!(format("a^", table), "a\n\n| ^    |     |\n| --- | --- |\n|     |     |\n");
        assert_eq!(format("- [ ] a^", FormatCommand::ToggleTask(2)), "- [x] a^");
    }

    #[test]
    fn clearing_removes_every_marker() {
        assert_eq!(format("«# a **b**\n- [c](d) ~~e~~»", FormatCommand::Clear), "«a b\nc e»");
        assert_eq!(format("1. *a*^", FormatCommand::Clear), "a^");
    }

    #[test]
    fn markers_of_lists() {
        assert_eq!(list_marker("  - [x] a"), Some("  - [x] "));
        assert_eq!(list_marker("12) a"), Some("12) "));
        assert_eq!(list_marker("-a"), None);
        assert_eq!(list_marker("2024 a"), None);
        assert_eq!(next_marker(" 9. "), " 10. ");
        assert_eq!(next_marker("- [x] "), "- [ ] ");
    }
}
