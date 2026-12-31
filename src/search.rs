//! Finding and replacing in documents and files.

use std::fs;
use std::ops::{ControlFlow, Range};
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use regex_syntax::ParserBuilder;
use regex_syntax::hir::{Class, Hir, HirKind, Look};
use ropey::Rope;

use crate::editor::buffer::Edit;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Query {
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

pub struct Matcher {
    regex: Regex,
    /// A match can reach beyond the end of a line, so the text has to be searched in one piece.
    spans_lines: bool,
    is_regex: bool,
}

/// Text is searched in pieces of about this size, cut at line ends.
const PIECE: usize = 512 * 1024;

impl Matcher {
    pub fn new(query: &Query) -> Result<Self, String> {
        let mut pattern = if query.regex { query.text.clone() } else { regex::escape(&query.text) };
        if query.whole_word {
            pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}");
        }
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!query.case_sensitive)
            .multi_line(true)
            .crlf(true)
            .build()
            .map_err(|e| match e {
                regex::Error::Syntax(message) => message.lines().last().unwrap_or_default().replace("error: ", ""),
                other => other.to_string(),
            })?;
        let hir =
            ParserBuilder::new().multi_line(true).crlf(true).build().parse(&pattern).map_err(|e| e.to_string())?;
        Ok(Self { regex, spans_lines: spans_lines(&hir), is_regex: query.regex })
    }

    /// Calls `found` with the char range of every match that lies within `within`.
    fn for_each(
        &self,
        rope: &Rope,
        within: Range<usize>,
        mut found: impl FnMut(Range<usize>, &str, Range<usize>) -> ControlFlow<()>,
    ) {
        for piece in self.pieces(rope, &within) {
            let text = rope.slice(piece.clone()).to_string();
            let (mut byte, mut char) = (0, piece.start);
            for m in self.regex.find_iter(&text) {
                let start = char + text[byte..m.start()].chars().count();
                let end = start + m.as_str().chars().count();
                (byte, char) = (m.start(), start);
                if end > within.end {
                    return;
                }
                if start >= within.start && found(start..end, &text, m.range()).is_break() {
                    return;
                }
            }
        }
    }

    /// Whole lines without the final line ending, so that `^` and `$` mean the same as in the full text.
    fn pieces<'a>(
        &self,
        rope: &'a Rope,
        within: &Range<usize>,
    ) -> Box<dyn DoubleEndedIterator<Item = Range<usize>> + 'a> {
        if self.spans_lines {
            return Box::new(std::iter::once(0..rope.len_chars()));
        }
        let first = rope.char_to_line(within.start);
        let mut pieces = Vec::new();
        let mut start = rope.line_to_char(first);
        while start <= within.end {
            let target = (start + PIECE).min(rope.len_chars());
            let line = rope.char_to_line(target);
            let is_last = line + 1 >= rope.len_lines();
            let end = if is_last { rope.len_chars() } else { rope.line_to_char(line + 1) - 1 };
            pieces.push(start..end);
            if is_last {
                break;
            }
            start = end + 1;
        }
        Box::new(pieces.into_iter())
    }

    /// Every match, or `None` if `cancelled` returned true.
    pub fn find_all(
        &self,
        rope: &Rope,
        within: Range<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<Range<usize>>> {
        let mut matches = Vec::new();
        let mut stopped = false;
        self.for_each(rope, within, |range, _, _| {
            matches.push(range);
            stopped = matches.len() % 4096 == 0 && cancelled();
            if stopped { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        });
        (!stopped).then_some(matches)
    }

    /// The first match that starts at `from` or later.
    pub fn next(&self, rope: &Rope, from: usize) -> Option<Range<usize>> {
        let mut result = None;
        self.for_each(rope, from..rope.len_chars(), |range, _, _| {
            result = Some(range);
            ControlFlow::Break(())
        });
        result
    }

    /// The last match that ends at `until` or earlier.
    pub fn previous(&self, rope: &Rope, until: usize) -> Option<Range<usize>> {
        self.pieces(rope, &(0..until)).rev().find_map(|piece| {
            let mut last = None;
            self.for_each(rope, piece.start..until.min(piece.end), |range, _, _| {
                last = Some(range);
                ControlFlow::Continue(())
            });
            last
        })
    }

    /// The edits that replace every match.
    pub fn replace_all(
        &self,
        rope: &Rope,
        within: Range<usize>,
        replacement: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<Edit>> {
        let template = if self.is_regex { unescape(replacement) } else { replacement.to_owned() };
        let mut edits = Vec::new();
        let mut stopped = false;
        self.for_each(rope, within, |range, text, bytes| {
            edits.push(Edit::new(range, self.expand(text, bytes, &template)));
            stopped = edits.len() % 4096 == 0 && cancelled();
            if stopped { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        });
        (!stopped).then_some(edits)
    }

    /// The edit for a single match, if `range` is one.
    pub fn replace_one(&self, rope: &Rope, range: Range<usize>, replacement: &str) -> Option<Edit> {
        let template = if self.is_regex { unescape(replacement) } else { replacement.to_owned() };
        let mut edit = None;
        self.for_each(rope, range.start..rope.len_chars(), |found, text, bytes| {
            if found == range {
                edit = Some(Edit::new(found, self.expand(text, bytes, &template)));
            }
            ControlFlow::Break(())
        });
        edit
    }

    fn expand(&self, text: &str, bytes: Range<usize>, template: &str) -> String {
        if !self.is_regex {
            return template.to_owned();
        }
        let mut out = String::new();
        if let Some(captures) = self.regex.captures_at(text, bytes.start) {
            captures.expand(template, &mut out);
        }
        out
    }
}

/// `\n`, `\t` and `\\` in a replacement for regular expressions.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => {}
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

fn spans_lines(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Empty => false,
        HirKind::Literal(literal) => literal.0.contains(&b'\n'),
        HirKind::Class(Class::Unicode(class)) => class.ranges().iter().any(|r| r.start() <= '\n' && '\n' <= r.end()),
        HirKind::Class(Class::Bytes(class)) => class.ranges().iter().any(|r| r.start() <= b'\n' && b'\n' <= r.end()),
        HirKind::Look(look) => matches!(look, Look::Start | Look::End),
        HirKind::Repetition(repetition) => spans_lines(&repetition.sub),
        HirKind::Capture(capture) => spans_lines(&capture.sub),
        HirKind::Concat(parts) | HirKind::Alternation(parts) => parts.iter().any(spans_lines),
    }
}

// ---------------------------------------------------------------------------------------------
// Search in several documents or files

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Zero-based.
    pub line: usize,
    pub column: usize,
    pub len: usize,
    /// The line around the match, and where the match is in it (in bytes).
    pub preview: String,
    pub highlight: Range<usize>,
}

/// More hits in one text are not listed.
pub const MAX_HITS: usize = 5000;

pub fn hits(matcher: &Matcher, rope: &Rope) -> Vec<Hit> {
    let mut hits = Vec::new();
    matcher.for_each(rope, 0..rope.len_chars(), |range, _, _| {
        if range.is_empty() {
            return ControlFlow::Continue(());
        }
        let line = rope.char_to_line(range.start);
        let line_start = rope.line_to_char(line);
        let line_end = crate::editor::buffer::line_end(rope, line);
        let from = range.start.saturating_sub(60).max(line_start);
        let to = (range.end + 160).min(line_end).max(from);
        let match_end = range.end.min(to);
        let before = rope.slice(from..range.start).to_string();
        let before = if from == line_start { before.trim_start().to_owned() } else { format!("…{before}") };
        let matched = rope.slice(range.start..match_end).to_string();
        let after = rope.slice(match_end..to).to_string();
        let highlight = before.len()..before.len() + matched.len();
        let preview = before + &matched + after.trim_end();
        hits.push(Hit { line, column: range.start - line_start, len: range.len(), preview, highlight });
        if hits.len() < MAX_HITS { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    });
    hits
}

/// Files above this size are skipped by the search in files.
const MAX_FILE: u64 = 256 * 1024 * 1024;

/// Calls `found` for every file with hits. `cancelled` is asked before each file.
pub fn search_folder(
    folder: &Path,
    patterns: &str,
    recursive: bool,
    matcher: &Matcher,
    cancelled: &dyn Fn() -> bool,
    found: &mut dyn FnMut(PathBuf, Vec<Hit>),
) {
    let patterns: Vec<&str> = patterns.split([';', ',', ' ']).filter(|p| !p.is_empty()).collect();
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let mut folders = Vec::new();
    for entry in entries {
        if cancelled() {
            return;
        }
        // The type of a link is "link", which avoids endless loops.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            folders.push(entry.path());
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !patterns.is_empty() && !patterns.iter().any(|p| glob(p, &name)) {
            continue;
        }
        let path = entry.path();
        if fs::metadata(&path).map_or(true, |m| !m.is_file() || m.len() > MAX_FILE) || is_binary(&path) {
            continue;
        }
        if let Ok(loaded) = crate::file_io::load(&path, None, None, &mut |_| !cancelled()) {
            let hits = hits(matcher, &loaded.text.rope);
            if !hits.is_empty() {
                found(path, hits);
            }
        }
    }
    if recursive {
        for folder in folders {
            search_folder(&folder, &patterns.join(";"), true, matcher, cancelled, found);
        }
    }
}

fn is_binary(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    let read = fs::File::open(path).and_then(|f| f.take(8192).read_to_end(&mut start));
    let is_utf16 = start.starts_with(b"\xff\xfe") || start.starts_with(b"\xfe\xff");
    read.is_err() || (!is_utf16 && start.contains(&0))
}

/// File name patterns with `*` and `?`.
pub fn glob(pattern: &str, name: &str) -> bool {
    fn matches(p: &[char], n: &[char]) -> bool {
        match (p, n) {
            ([], []) => true,
            (['*', rest @ ..], _) => (0..=n.len()).any(|skip| matches(rest, &n[skip..])),
            (['?', p @ ..], [_, n @ ..]) => matches(p, n),
            ([a, p @ ..], [b, n @ ..]) => a == b && matches(p, n),
            _ => false,
        }
    }
    let lower = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    matches(&lower(pattern), &lower(name))
}

#[cfg(test)]
// A list with one range is what these tests want.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn matcher(text: &str, flags: &str) -> Matcher {
        Matcher::new(&Query {
            text: text.into(),
            case_sensitive: flags.contains('c'),
            whole_word: flags.contains('w'),
            regex: flags.contains('r'),
        })
        .unwrap()
    }

    fn all(text: &str, flags: &str, haystack: &str) -> Vec<Range<usize>> {
        let rope = Rope::from_str(haystack);
        matcher(text, flags).find_all(&rope, 0..rope.len_chars(), &|| false).unwrap()
    }

    fn replace(text: &str, flags: &str, haystack: &str, with: &str) -> String {
        let rope = Rope::from_str(haystack);
        let edits = matcher(text, flags).replace_all(&rope, 0..rope.len_chars(), with, &|| false).unwrap();
        let mut buffer = crate::editor::buffer::Buffer::new(rope);
        buffer.apply(&edits, crate::editor::buffer::EditKind::Other, &Default::default());
        buffer.rope().to_string()
    }

    #[test]
    fn options() {
        assert_eq!(all("ä", "", "aÄbä"), [1..2, 3..4]);
        assert_eq!(all("ä", "c", "aÄbä"), [3..4]);
        assert_eq!(all("cat", "w", "cat concat cat_ (cat)"), [0..3, 17..20]);
        assert_eq!(all("a.c", "", "abc a.c"), [4..7]);
        assert_eq!(all("a.c", "r", "abc a.c"), [0..3, 4..7]);
        assert_eq!(all("(c)", "w", "x (c) y"), [2..5]);
        assert!(Matcher::new(&Query { text: "(".into(), regex: true, ..Default::default() }).is_err());
    }

    #[test]
    fn anchors_and_patterns_across_lines() {
        assert_eq!(all("^b$", "r", "a\nb\nb"), [2..3, 4..5]);
        assert_eq!(all("a\\nb", "r", "a\nb"), [0..3]);
        assert_eq!(all("a\\s+b", "r", "a\n\n b"), [0..5]);
        assert_eq!(all("a$", "r", "a\r\na"), [0..1, 3..4]);
        assert_eq!(all("a.*", "r", "ab\nac"), [0..2, 3..5]);
        assert_eq!(all("^", "r", "a\n"), [0..0, 2..2]);
    }

    #[test]
    fn matches_across_pieces_are_the_same_as_in_one_piece() {
        let line = "ünicode needle here\n";
        let text = line.repeat(PIECE / 10);
        let found = all("needle", "", &text);
        assert_eq!(found.len(), PIECE / 10);
        let last = PIECE / 10 - 1;
        assert_eq!(found[last], last * 20 + 8..last * 20 + 14);
        assert_eq!(all("^$", "r", &"\n".repeat(PIECE + 10)).len(), PIECE + 11);
    }

    #[test]
    fn next_and_previous() {
        let rope = Rope::from_str("ab ab\nab");
        let m = matcher("ab", "");
        assert_eq!(m.next(&rope, 1), Some(3..5));
        assert_eq!(m.next(&rope, 7), None);
        assert_eq!(m.previous(&rope, 8), Some(6..8));
        assert_eq!(m.previous(&rope, 7), Some(3..5));
        assert_eq!(m.previous(&rope, 1), None);
    }

    #[test]
    fn replacing() {
        assert_eq!(replace("a", "", "banana", "$1"), "b$1n$1n$1");
        assert_eq!(replace(r"(\w+)=(\w+)", "r", "k=v x=y", r"$2:\t$1"), "v:\tk y:\tx");
        assert_eq!(replace(r"\s*\n", "r", "a  \nb\n", ", "), "a, b, ");
        assert_eq!(replace("^", "r", "a\nb", "> "), "> a\n> b");
        assert_eq!(replace(",", "r", "a,b", r"\n"), "a\nb");
        let rope = Rope::from_str("foo bar");
        let m = matcher("(o+)", "r");
        assert_eq!(m.replace_one(&rope, 1..3, "<$1>").unwrap().text, "<oo>");
        assert_eq!(m.replace_one(&rope, 0..3, "x"), None);
    }

    #[test]
    fn searching_only_a_part() {
        let rope = Rope::from_str("x x\nx x");
        assert_eq!(matcher("x", "").find_all(&rope, 1..5, &|| false).unwrap(), [2..3, 4..5]);
    }

    #[test]
    fn hits_show_their_line() {
        let hits = hits(&matcher("two", ""), &Rope::from_str("one\n  two three  \n"));
        assert_eq!((hits[0].line, hits[0].column, hits[0].preview.as_str()), (1, 2, "two three"));
        assert_eq!(&hits[0].preview[hits[0].highlight.clone()], "two");
    }

    #[test]
    fn folder_search_filters_names_and_skips_binary_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        for (name, content) in
            [("a.txt", "needle"), ("b.md", "needle"), ("sub/c.TXT", "needle needle"), ("d.txt", "needle\0")]
        {
            fs::write(dir.path().join(name), content).unwrap();
        }
        let run = |patterns: &str, recursive| {
            let mut found = Vec::new();
            search_folder(dir.path(), patterns, recursive, &matcher("needle", ""), &|| false, &mut |path, hits| {
                found.push((path.file_name().unwrap().to_string_lossy().into_owned(), hits.len()));
            });
            found
        };
        assert_eq!(run("*.txt", true), [("a.txt".into(), 1), ("c.TXT".into(), 2)]);
        assert_eq!(run("", false).len(), 2);
    }

    #[test]
    fn globs() {
        assert!(glob("*.txt", "A.TXT") && glob("a?c*", "abcd") && glob("*", ""));
        assert!(!glob("*.txt", "a.txt.bak") && !glob("a?c", "ac"));
    }
}
