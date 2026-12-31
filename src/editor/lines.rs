//! Operations on whole lines and on the case of text. They work on plain strings.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LineOp {
    SortAscending,
    SortDescending,
    Reverse,
    RemoveDuplicates,
    RemoveEmpty,
    TrimTrailing,
    Join,
    Split,
    TabsToSpaces,
    SpacesToTabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaseOp {
    Upper,
    Lower,
    Capitalize,
}

/// `text` consists of whole lines without the final line ending.
pub fn line_op(op: LineOp, text: &str, tab_width: usize, split_column: usize) -> String {
    let mut lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    match op {
        LineOp::SortAscending => lines.sort_by_cached_key(|l| sort_key(l)),
        LineOp::SortDescending => {
            lines.sort_by_cached_key(|l| sort_key(l));
            lines.reverse();
        }
        LineOp::Reverse => lines.reverse(),
        LineOp::RemoveDuplicates => {
            let mut seen = HashSet::new();
            lines.retain(|l| seen.insert(*l));
        }
        LineOp::RemoveEmpty => lines.retain(|l| !l.trim().is_empty()),
        LineOp::TrimTrailing => lines.iter_mut().for_each(|l| *l = l.trim_end()),
        LineOp::Join => {
            let first = lines[0].trim_end();
            let rest = lines[1..].iter().map(|l| l.trim()).filter(|l| !l.is_empty());
            return std::iter::once(first).chain(rest).collect::<Vec<_>>().join(" ");
        }
        LineOp::Split => return lines.iter().map(|l| split_line(l, split_column)).collect::<Vec<_>>().join("\n"),
        LineOp::TabsToSpaces => return lines.iter().map(|l| expand_tabs(l, tab_width)).collect::<Vec<_>>().join("\n"),
        LineOp::SpacesToTabs => return lines.iter().map(|l| indent_tabs(l, tab_width)).collect::<Vec<_>>().join("\n"),
    }
    lines.join("\n")
}

pub fn case_op(op: CaseOp, text: &str) -> String {
    match op {
        CaseOp::Upper => text.to_uppercase(),
        CaseOp::Lower => text.to_lowercase(),
        CaseOp::Capitalize => text
            .split_word_bounds()
            .map(|word| {
                let mut chars = word.chars();
                chars
                    .next()
                    .map_or_else(String::new, |c| c.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect())
            })
            .collect(),
    }
}

/// Sorts without regard to case and accents. The text itself decides between equal keys.
fn sort_key(line: &str) -> (String, &str) {
    let fold = |c: char| match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ś' | 'š' | 'ş' | 'ß' => 's',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    };
    (line.chars().flat_map(char::to_lowercase).map(fold).collect(), line)
}

/// Breaks a long line between words. A word that is longer than `column` stays whole.
fn split_line(line: &str, column: usize) -> String {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let (mut out, mut len) = (String::new(), 0);
    for word in line.split_whitespace() {
        let width = word.graphemes(true).count();
        if len == 0 {
            out += &indent;
            len = indent.chars().count();
        } else if len + 1 + width > column {
            out += "\n";
            out += &indent;
            len = indent.chars().count();
        } else {
            out.push(' ');
            len += 1;
        }
        out += word;
        len += width;
    }
    out
}

fn expand_tabs(line: &str, width: usize) -> String {
    let (mut out, mut column) = (String::with_capacity(line.len()), 0);
    for c in line.chars() {
        let step = if c == '\t' { width - column % width } else { 1 };
        if c == '\t' {
            out.extend(std::iter::repeat_n(' ', step))
        } else {
            out.push(c)
        }
        column += step;
    }
    out
}

/// Only the indentation becomes tabs, spaces between words stay.
fn indent_tabs(line: &str, width: usize) -> String {
    let rest = line.trim_start_matches([' ', '\t']);
    let columns = expand_tabs(&line[..line.len() - rest.len()], width).len();
    "\t".repeat(columns / width) + &" ".repeat(columns % width) + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(op: LineOp, text: &str) -> String {
        line_op(op, text, 4, 10)
    }

    #[test]
    fn sorting_ignores_case_and_accents() {
        assert_eq!(run(LineOp::SortAscending, "Zebra\nApfel\nöl\nBirne\napfel"), "Apfel\napfel\nBirne\nöl\nZebra");
        assert_eq!(run(LineOp::SortDescending, "a\nc\nb"), "c\nb\na");
    }

    #[test]
    fn filtering_and_trimming() {
        assert_eq!(run(LineOp::RemoveDuplicates, "a\nb\na\n\n"), "a\nb\n");
        assert_eq!(run(LineOp::RemoveEmpty, "a\n\n \t\nb"), "a\nb");
        assert_eq!(run(LineOp::TrimTrailing, "a  \n  b\t\r\nc"), "a\n  b\nc");
        assert_eq!(run(LineOp::Reverse, "1\n2\n3"), "3\n2\n1");
    }

    #[test]
    fn joining_and_splitting() {
        assert_eq!(run(LineOp::Join, "  a \n  b\n\nc"), "  a b c");
        assert_eq!(run(LineOp::Split, "one two three four"), "one two\nthree four");
        assert_eq!(run(LineOp::Split, "  a verylongword b"), "  a\n  verylongword\n  b");
        assert_eq!(run(LineOp::Split, ""), "");
    }

    #[test]
    fn tabs() {
        assert_eq!(run(LineOp::TabsToSpaces, "\ta\tb"), "    a   b");
        assert_eq!(run(LineOp::SpacesToTabs, "      a    b"), "\t  a    b");
    }

    #[test]
    fn case() {
        assert_eq!(case_op(CaseOp::Upper, "straße"), "STRASSE");
        assert_eq!(case_op(CaseOp::Capitalize, "hELLO wORLD, don't élan"), "Hello World, Don't Élan");
    }
}
