//! Bracket-match positions: a pure function of the buffer's current text
//! and a cursor position, not a [`super::RangeLayer`].
//!
//! Like [`super::indent_guides`], there is nothing to anchor: the pair a
//! cursor sits on is a property of *where the cursor is right now*, cheap
//! to recompute every frame directly off [`crate::Document`]. This finds
//! `()`/`[]`/`{}` only, with no string/comment awareness — a host whose
//! language needs smarter matching (ignore brackets inside a string
//! literal, say) swaps in its own and skips this module entirely; nothing
//! else here depends on it.

use crate::Document;
use quadraui_text::Pos;

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The bracket pair the cursor at `pos` sits on, as `(open, close)`
/// positions — or `None` when `pos` isn't on a bracket, or the bracket it
/// is on has no match in the buffer.
pub fn find_match(doc: &Document, pos: Pos) -> Option<(Pos, Pos)> {
    let ch = char_at(doc, pos)?;
    for (open, close) in PAIRS {
        if ch == open {
            return scan_forward(doc, pos, open, close).map(|other| (pos, other));
        }
        if ch == close {
            return scan_backward(doc, pos, open, close).map(|other| (other, pos));
        }
    }
    None
}

fn line_chars(doc: &Document, line_idx: usize) -> Option<Vec<char>> {
    doc.line(line_idx)
        .map(|text| text.trim_end_matches('\n').chars().collect())
}

fn char_at(doc: &Document, pos: Pos) -> Option<char> {
    line_chars(doc, pos.line)?.get(pos.col).copied()
}

/// Scans forward from just after `pos` (which holds `open`) for the
/// matching `close`, tracking nesting depth so an inner `open`/`close`
/// pair of the same kind doesn't end the scan early.
fn scan_forward(doc: &Document, pos: Pos, open: char, close: char) -> Option<Pos> {
    let mut depth = 1usize;
    let mut line_idx = pos.line;
    let mut col = pos.col + 1;
    loop {
        let chars = line_chars(doc, line_idx)?;
        while col < chars.len() {
            let c = chars[col];
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(Pos::new(line_idx, col));
                }
            }
            col += 1;
        }
        line_idx += 1;
        if line_idx >= doc.line_count() {
            return None;
        }
        col = 0;
    }
}

/// Scans backward from just before `pos` (which holds `close`) for the
/// matching `open`, same nesting-depth tracking as [`scan_forward`].
fn scan_backward(doc: &Document, pos: Pos, open: char, close: char) -> Option<Pos> {
    let mut depth = 1usize;
    let mut line_idx = pos.line;
    let mut col = pos.col;
    loop {
        let chars = line_chars(doc, line_idx)?;
        while col > 0 {
            col -= 1;
            let c = chars[col];
            if c == close {
                depth += 1;
            } else if c == open {
                depth -= 1;
                if depth == 0 {
                    return Some(Pos::new(line_idx, col));
                }
            }
        }
        if line_idx == 0 {
            return None;
        }
        line_idx -= 1;
        col = line_chars(doc, line_idx)?.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UndoKind;

    #[test]
    fn matches_a_pair_on_one_line() {
        let doc = Document::from_text("foo(bar)", UndoKind::Linear);
        assert_eq!(
            find_match(&doc, Pos::new(0, 3)),
            Some((Pos::new(0, 3), Pos::new(0, 7)))
        );
        // Starting from the closing bracket finds the same pair, in the
        // same (open, close) order.
        assert_eq!(
            find_match(&doc, Pos::new(0, 7)),
            Some((Pos::new(0, 3), Pos::new(0, 7)))
        );
    }

    #[test]
    fn skips_nested_pairs_of_the_same_kind() {
        let doc = Document::from_text("(a(b)c)", UndoKind::Linear);
        assert_eq!(
            find_match(&doc, Pos::new(0, 0)),
            Some((Pos::new(0, 0), Pos::new(0, 6)))
        );
        assert_eq!(
            find_match(&doc, Pos::new(0, 2)),
            Some((Pos::new(0, 2), Pos::new(0, 4)))
        );
    }

    #[test]
    fn matches_across_lines() {
        let doc = Document::from_text("fn main() {\n    1\n}", UndoKind::Linear);
        assert_eq!(
            find_match(&doc, Pos::new(0, 10)),
            Some((Pos::new(0, 10), Pos::new(2, 0)))
        );
    }

    #[test]
    fn tracks_each_bracket_kind_independently() {
        // Scanning for `(`'s match counts only `(`/`)`, so an interleaved
        // `[`/`]` of a different kind neither breaks nor satisfies it.
        let doc = Document::from_text("[a(b]c)", UndoKind::Linear);
        assert_eq!(
            find_match(&doc, Pos::new(0, 0)),
            Some((Pos::new(0, 0), Pos::new(0, 4)))
        );
        assert_eq!(
            find_match(&doc, Pos::new(0, 2)),
            Some((Pos::new(0, 2), Pos::new(0, 6)))
        );
    }

    #[test]
    fn not_on_a_bracket_is_none() {
        let doc = Document::from_text("foo(bar)", UndoKind::Linear);
        assert_eq!(find_match(&doc, Pos::new(0, 0)), None);
    }

    #[test]
    fn unmatched_bracket_is_none() {
        let doc = Document::from_text("foo(bar", UndoKind::Linear);
        assert_eq!(find_match(&doc, Pos::new(0, 3)), None);
    }
}
