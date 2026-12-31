//! Editing Markdown tables: rows and columns can be added and removed.

use std::ops::Range;

use ropey::Rope;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::editor::buffer::{Edit, Selection, Selections, line_end, line_start};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TableOp {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    DeleteTable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// A table around a position.
struct Found {
    range: Range<usize>,
    cells: Vec<Vec<String>>,
    align: Vec<Align>,
    /// Row and column of the position. The delimiter line counts as the header.
    row: usize,
    column: usize,
}

/// Splits a line at `|`, except at `\|`.
fn split(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in line.chars() {
        if c == '|' && !escaped {
            cells.push(String::new());
        } else if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
        escaped = c == '\\' && !escaped;
    }
    if cells.len() > 1 && cells.last().is_some_and(|c| c.trim().is_empty()) {
        cells.pop();
    }
    cells.iter().map(|c| c.trim().to_owned()).collect()
}

fn delimiter(line: &str) -> Option<Vec<Align>> {
    split(line)
        .iter()
        .map(|cell| {
            let dashes = cell.trim_matches(':');
            if dashes.is_empty() || dashes.bytes().any(|b| b != b'-') {
                return None;
            }
            Some(match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                _ => Align::None,
            })
        })
        .collect()
}

fn find(rope: &Rope, pos: usize) -> Option<Found> {
    let text = |line: usize| rope.slice(line_start(rope, line)..line_end(rope, line)).to_string();
    let line = rope.char_to_line(pos);
    if !text(line).contains('|') {
        return None;
    }
    let first = (0..=line).rev().take_while(|l| text(*l).contains('|')).last()?;
    let last = (line..rope.len_lines()).take_while(|l| text(*l).contains('|')).last()?;
    let align = delimiter(&text((first + 1).min(last)))?;
    let columns = align.len();
    let cells = (first..=last)
        .filter(|l| *l != first + 1)
        .map(|l| {
            let mut row = split(&text(l));
            row.resize(columns, String::new());
            row
        })
        .collect();
    let before: String = rope.slice(line_start(rope, line)..pos).to_string();
    let bars = before.trim_start().chars().filter(|c| *c == '|').count();
    let column = if text(line).trim_start().starts_with('|') { bars.saturating_sub(1) } else { bars };
    Some(Found {
        range: line_start(rope, first)..line_end(rope, last),
        cells,
        align,
        row: (line - first).saturating_sub((line > first) as usize),
        column: column.min(columns - 1),
    })
}

pub fn is_table(rope: &Rope, pos: usize) -> bool {
    find(rope, pos).is_some()
}

/// Writes a table with aligned columns. The first row is the header.
pub fn render(cells: &mut [Vec<String>], align: &[Align]) -> String {
    let width = |s: &str| s.graphemes(true).count();
    let widths: Vec<usize> =
        (0..align.len()).map(|c| cells.iter().map(|row| width(&row[c])).max().unwrap_or(0).max(3)).collect();
    let mut lines: Vec<String> = cells
        .iter()
        .map(|row| {
            let padded: Vec<String> =
                row.iter().zip(&widths).map(|(cell, w)| cell.clone() + &" ".repeat(w - width(cell))).collect();
            format!("| {} |", padded.join(" | "))
        })
        .collect();
    let rule: Vec<String> = align
        .iter()
        .zip(&widths)
        .map(|(align, w)| match align {
            Align::None => "-".repeat(*w),
            Align::Left => format!(":{}", "-".repeat(w - 1)),
            Align::Center => format!(":{}:", "-".repeat(w - 2)),
            Align::Right => format!("{}:", "-".repeat(w - 1)),
        })
        .collect();
    lines.insert(1, format!("| {} |", rule.join(" | ")));
    lines.join("\n")
}

pub fn run(rope: &Rope, selections: &Selections, op: TableOp) -> (Vec<Edit>, Selections) {
    let Some(mut table) = find(rope, selections.primary().head) else { return (Vec::new(), selections.clone()) };
    let columns = table.align.len();
    match op {
        // Nothing can be above the header.
        TableOp::RowAbove => {
            table.row = table.row.max(1);
            table.cells.insert(table.row, vec![String::new(); columns]);
        }
        TableOp::RowBelow => {
            table.row += 1;
            table.cells.insert(table.row, vec![String::new(); columns]);
        }
        TableOp::ColumnLeft | TableOp::ColumnRight => {
            table.column += (op == TableOp::ColumnRight) as usize;
            table.cells.iter_mut().for_each(|row| row.insert(table.column, String::new()));
            table.align.insert(table.column, Align::None);
        }
        TableOp::DeleteRow if table.row > 0 => {
            table.cells.remove(table.row);
            table.row = table.row.min(table.cells.len() - 1);
        }
        TableOp::DeleteColumn if columns > 1 => {
            table.cells.iter_mut().for_each(|row| drop(row.remove(table.column)));
            table.align.remove(table.column);
            table.column = table.column.min(columns - 2);
        }
        TableOp::DeleteRow | TableOp::DeleteColumn | TableOp::DeleteTable => {
            let caret = Selections::single(Selection::caret(table.range.start));
            return (vec![Edit::new(table.range, "")], caret);
        }
    }
    let text = render(&mut table.cells, &table.align);
    let line = table.row + (table.row > 0) as usize;
    let before: usize = text.lines().take(line).map(|l| l.chars().count() + 1).sum();
    let row = text.lines().nth(line).unwrap_or_default();
    let bar = row.chars().enumerate().filter(|(_, c)| *c == '|').nth(table.column).map_or(0, |(i, _)| i);
    let caret = table.range.start + before + bar + 2;
    (vec![Edit::new(table.range, text)], Selections::single(Selection::caret(caret)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(text: &str, at: &str, op: TableOp) -> (String, usize) {
        let mut rope = Rope::from_str(text);
        let pos = text[..text.find(at).unwrap()].chars().count();
        let (edits, after) = run(&rope, &Selections::single(Selection::caret(pos)), op);
        for edit in edits {
            rope.remove(edit.range.clone());
            rope.insert(edit.range.start, &edit.text);
        }
        (rope.to_string(), after.primary().head)
    }

    const TABLE: &str = "x\n\n|a|b|\n|:-|-:|\n|1|2|\n\ny";

    #[test]
    fn rows() {
        let (text, caret) = edit(TABLE, "1", TableOp::RowBelow);
        assert_eq!(text, "x\n\n| a   | b   |\n| :-- | --: |\n| 1   | 2   |\n|     |     |\n\ny");
        assert_eq!(caret, 3 + 14 * 3 + 2);
        assert!(edit(TABLE, "a", TableOp::RowAbove).0.contains("--: |\n|     |     |\n| 1"));
        assert_eq!(edit(TABLE, "2", TableOp::DeleteRow).0, "x\n\n| a   | b   |\n| :-- | --: |\n\ny");
    }

    #[test]
    fn columns() {
        assert_eq!(
            edit(TABLE, "2", TableOp::ColumnLeft).0,
            "x\n\n| a   |     | b   |\n| :-- | --- | --: |\n| 1   |     | 2   |\n\ny"
        );
        assert_eq!(edit(TABLE, "b", TableOp::DeleteColumn).0, "x\n\n| a   |\n| :-- |\n| 1   |\n\ny");
        assert_eq!(edit(TABLE, "b", TableOp::DeleteTable).0, "x\n\n\n\ny");
    }

    #[test]
    fn text_without_a_table_stays_unchanged() {
        assert_eq!(edit("a | b\nc", "b", TableOp::RowBelow).0, "a | b\nc");
        assert_eq!(split(r"| a \| b | c |"), [r"a \| b", "c"]);
    }
}
