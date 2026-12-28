//! Column-level `/`/`?` search, for a host building its own search
//! prompt on top of a [`Document`] (`quadraui-app`'s `EditorWidget` is
//! the first one).
//!
//! [`super::range::LineRef::SearchForward`]/`SearchBackward` (a `/pat/`
//! range address) only ever need a destination *line* — vim's own ex
//! range syntax is line-granular. A host's own interactive search needs
//! the match's exact column (to place the cursor) and byte range (to
//! highlight it), which is what this module adds on top of the same
//! `quadraui-vim` pattern translator `:s` and a `/pat/` address already
//! use, so a host never needs its own dependency on that crate just to
//! drive a search prompt through this one.

use quadraui_text::Pos;
use quadraui_vim::vim_regex::{self, Compiled};

use crate::document::Document;

/// Every match of `pattern` on `doc`'s line `line`, as half-open byte
/// ranges into that line's own text (no trailing newline) — for a
/// host's incremental-highlight rendering of an in-progress `/`/`?`
/// search. Empty — not an error — for an empty or not-yet-valid pattern
/// (typing `/` with nothing after it yet), or a line with no match.
///
/// Compiles `pattern` fresh on every call — fine for the occasional
/// single-line lookup this was written for, but a render path painting
/// `'hlsearch'` matches across every visible line of a frame wants
/// [`compile_search`]/[`line_matches_compiled`] instead, so the same
/// compiled pattern is reused across the whole frame rather than
/// recompiled once per line.
pub fn line_matches(doc: &Document, line: usize, pattern: &str) -> Vec<(usize, usize)> {
    if pattern.is_empty() {
        return Vec::new();
    }
    let Ok(compiled) = compile_search(pattern) else {
        return Vec::new();
    };
    line_matches_compiled(doc, line, &compiled)
}

/// A pattern compiled once by [`compile_search`], for repeated
/// [`line_matches_compiled`] calls against it.
pub struct CompiledSearch(Compiled);

/// Compiles `pattern` once, for reuse across many [`line_matches_compiled`]
/// calls — what a render path highlighting the same active search pattern
/// on every visible line of a frame should build once per frame, instead
/// of paying [`line_matches`]'s per-call compile on every one of them.
/// `Err` for an invalid pattern.
pub fn compile_search(pattern: &str) -> Result<CompiledSearch, String> {
    compile(pattern).map(CompiledSearch)
}

/// [`line_matches`] against an already-[`compile_search`]ed pattern —
/// every match of `compiled`'s own pattern on `doc`'s line `line`, as
/// half-open byte ranges into that line's own text (no trailing newline).
pub fn line_matches_compiled(
    doc: &Document,
    line: usize,
    compiled: &CompiledSearch,
) -> Vec<(usize, usize)> {
    let Some(text) = doc.line(line) else {
        return Vec::new();
    };
    compiled.0.match_spans(text.trim_end_matches(['\n', '\r']))
}

/// The position of the next match of `pattern` in `doc`, searching
/// `forward` from (or backward from) `from` and wrapping around the
/// document — vim's own `/`/`?` semantics: the search starts strictly
/// after (forward) or before (backward) `from`, never on it, so
/// repeating `/<CR>` or `n` never re-finds the match the cursor is
/// already sitting on. `None` for an empty/invalid pattern, an empty
/// document, or a pattern matching nothing in it.
pub fn find_match(doc: &Document, from: Pos, pattern: &str, forward: bool) -> Option<Pos> {
    let line_count = doc.line_count();
    if pattern.is_empty() || line_count == 0 {
        return None;
    }
    let compiled = compile(pattern).ok()?;
    let line_text = |l: usize| -> String {
        doc.line(l)
            .map(|c| c.trim_end_matches(['\n', '\r']).to_string())
            .unwrap_or_default()
    };
    let from_text = line_text(from.line);
    let from_byte = char_to_byte_col(&from_text, from.col);
    let on_current = compiled
        .match_spans(&from_text)
        .into_iter()
        .find(|&(s, _)| {
            if forward {
                s > from_byte
            } else {
                s < from_byte
            }
        });
    if let Some((start, _)) = on_current {
        return Some(Pos::new(from.line, byte_to_char_col(&from_text, start)));
    }
    for i in 1..line_count {
        let line = if forward {
            (from.line + i) % line_count
        } else {
            (from.line + line_count - i) % line_count
        };
        let text = line_text(line);
        let spans = compiled.match_spans(&text);
        let hit = if forward { spans.first() } else { spans.last() };
        if let Some(&(start, _)) = hit {
            return Some(Pos::new(line, byte_to_char_col(&text, start)));
        }
    }
    // Every other line came up clear; a wrapping search can still land
    // earlier (forward) or later (backward) on `from`'s own line than
    // `from` itself, if that's the pattern's only match in the whole
    // document.
    let spans = compiled.match_spans(&from_text);
    let hit = if forward { spans.first() } else { spans.last() };
    hit.map(|&(start, _)| Pos::new(from.line, byte_to_char_col(&from_text, start)))
}

fn compile(pattern: &str) -> Result<Compiled, String> {
    vim_regex::compile_with_keyword_class(
        pattern,
        false,
        false,
        false,
        "",
        None,
        ("0-9A-Za-z_", "A-Za-z_"),
        true,
    )
}

fn byte_to_char_col(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

fn char_to_byte_col(text: &str, col: usize) -> usize {
    text.char_indices()
        .nth(col)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;

    #[test]
    fn line_matches_finds_every_match_on_a_line() {
        let doc = Document::from_text("banana", UndoKind::Linear);
        let spans = line_matches(&doc, 0, "a");
        assert_eq!(spans, vec![(1, 2), (3, 4), (5, 6)]);
    }

    #[test]
    fn line_matches_compiled_reuses_one_compile_across_several_lines() {
        let doc = Document::from_text("banana\napple\ncherry", UndoKind::Linear);
        let compiled = compile_search("an").expect("valid pattern");
        assert_eq!(
            line_matches_compiled(&doc, 0, &compiled),
            vec![(1, 3), (3, 5)]
        );
        assert_eq!(line_matches_compiled(&doc, 1, &compiled), vec![]);
        assert_eq!(line_matches_compiled(&doc, 2, &compiled), vec![]);
    }

    #[test]
    fn compile_search_rejects_an_invalid_pattern() {
        assert!(compile_search("\\@=").is_err());
    }

    #[test]
    fn line_matches_is_empty_for_an_empty_or_unmatched_pattern() {
        let doc = Document::from_text("banana", UndoKind::Linear);
        assert!(line_matches(&doc, 0, "").is_empty());
        assert!(line_matches(&doc, 0, "z").is_empty());
    }

    #[test]
    fn find_match_skips_the_match_the_cursor_is_already_on() {
        let doc = Document::from_text("ababab", UndoKind::Linear);
        let found = find_match(&doc, Pos::new(0, 0), "a", true);
        assert_eq!(found, Some(Pos::new(0, 2)));
    }

    #[test]
    fn find_match_wraps_forward_across_lines() {
        let doc = Document::from_text("xxx\nyax\nxax", UndoKind::Linear);
        // From the end of line 2 (past its only match), forward search
        // wraps around to line 1's "a" before it ever gets back to
        // line 2's own match.
        let found = find_match(&doc, Pos::new(2, 2), "a", true);
        assert_eq!(found, Some(Pos::new(1, 1)));
    }

    #[test]
    fn find_match_searches_backward_and_wraps() {
        let doc = Document::from_text("xax\nxxx\nxax", UndoKind::Linear);
        let found = find_match(&doc, Pos::new(0, 1), "a", false);
        assert_eq!(found, Some(Pos::new(2, 1)));
    }

    #[test]
    fn find_match_returns_none_when_the_pattern_matches_nothing() {
        let doc = Document::from_text("abc", UndoKind::Linear);
        assert_eq!(find_match(&doc, Pos::new(0, 0), "z", true), None);
    }

    #[test]
    fn find_match_wraps_within_a_single_matching_line() {
        // The only match in the whole document is on the cursor's own
        // line, before the cursor — a forward search must still wrap
        // around to it rather than reporting nothing.
        let doc = Document::from_text("a..", UndoKind::Linear);
        let found = find_match(&doc, Pos::new(0, 2), "a", true);
        assert_eq!(found, Some(Pos::new(0, 0)));
    }
}
