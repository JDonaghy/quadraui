//! A generic re-indenter for vim's `=` operator (`:h =`,
//! `quadraui_vim::operator_shift_join`'s own `host_indent`, which leaves
//! the actual re-indenting to "the host" since that crate carries no
//! indent policy of its own).
//!
//! [`reindent_lines`] is the whole algorithm, over [`TextBuffer`] directly
//! so it needs no [`quadraui_syntax::Syntax`]/[`crate::Document`] of its
//! own to unit-test: a caller (here, [`crate::document::Document`]) that
//! *does* have a `Syntax` resolves its per-line depth plan first (through
//! [`quadraui_syntax::Syntax::indent_depths`]) and passes the plain
//! `usize`s in; one with none (no `Syntax` attached, the `syntax` feature
//! compiled out, or the tree itself fell back) passes `None` and gets
//! [`bracket_depths`]'s character-counting heuristic instead.
//!
//! Three rules, straight from the issue this module closes:
//!
//! * A line with a `depth_plan` entry of `None` (inside a multi-line
//!   string/comment/fenced-code-block that started on an earlier line) is
//!   left completely untouched — not even its tabs/spaces are normalised.
//! * `preserve_depth` (Python, YAML — whitespace itself is the program)
//!   keeps every line's current indent *depth*, only rebuilding it in the
//!   settings' own tab/space style.
//! * Otherwise each line's depth (from the plan, or [`bracket_depths`])
//!   becomes `depth * shiftwidth` columns, built with
//!   [`quadraui_vim::build_indent`].
//!
//! A blank line is never touched either way: vim's own `=` leaves an empty
//! line empty (`:h <` has the same rule for `<`/`>`, which this mirrors).

use quadraui_text::{Edit, Pos, Range, TextBuffer};
use quadraui_vim::{build_indent, leading_indent_of};

/// The three `'set'`-able options a reindent needs — the same ones
/// `quadraui_vim::HostContext`/`quadraui_edit::HostContext` already carry
/// for `<`/`>`/`Ctrl+]`, gathered here so [`reindent_lines`] doesn't need
/// either engine's own context type.
#[derive(Debug, Clone, Copy)]
pub struct IndentSettings {
    /// Columns per indent level.
    pub shiftwidth: usize,
    /// Screen width of a tab character.
    pub tabstop: usize,
    /// Whether a rebuilt indent is written as spaces rather than tabs.
    pub expandtab: bool,
}

/// Re-indents every non-blank line in `start_line..=end_line` of `buf`
/// (clamped to the buffer's last line), applying each line's edit as a
/// plain delete-then-insert of its leading whitespace — no caller-visible
/// undo grouping of its own, so a caller wanting the whole range as one
/// undo step (an editor-layer `=`) wraps this call in its own
/// `begin_undo_group`/`end_undo_group`. Returns whether anything actually
/// changed.
///
/// `depth_plan`, when given, is one entry per line in the range (`Some`
/// in ascending line order, not a sparse map) — `Some(depth)` for that
/// line's own indent level, or `None` to skip it outright, from
/// [`quadraui_syntax::Syntax::indent_depths`]. `None` for the whole
/// parameter (no `Syntax` attached, or its own call fell back) switches to
/// [`bracket_depths`]'s own heuristic instead.
///
/// `opaque`, independently, flags lines to skip whenever `depth_plan` is
/// `None`: a [`preserve_depth`] language with no container table of its
/// own to report them through (Python/YAML don't nest by container, so
/// [`quadraui_syntax::Syntax::indent_depths`] never has a table for them),
/// but also a language with a container table whose tree is stale,
/// unparsed, or has a parse error in range, and anything the `syntax`
/// feature leaves with no attached [`quadraui_syntax::Syntax`] at all.
/// [`quadraui_syntax::Syntax::opaque_content_lines`] is what a caller
/// reads this from. Ignored once `depth_plan` is `Some`, since that
/// already carries its own per-line skip.
pub fn reindent_lines<B: TextBuffer>(
    buf: &mut B,
    start_line: usize,
    end_line: usize,
    settings: &IndentSettings,
    depth_plan: Option<&[Option<usize>]>,
    opaque: Option<&[bool]>,
    preserve_depth: bool,
) -> bool {
    let last = buf.line_count().saturating_sub(1);
    let end_line = end_line.min(last);
    if start_line > end_line {
        return false;
    }
    let lines: Vec<String> = (0..=end_line)
        .map(|i| buf.line(i).map(|l| l.into_owned()).unwrap_or_default())
        .collect();
    let fallback = depth_plan
        .is_none()
        .then(|| bracket_depths(&lines, start_line, end_line));
    let sw = settings.shiftwidth.max(1);
    let ts = settings.tabstop.max(1);
    let mut changed = false;
    for (offset, line) in (start_line..=end_line).enumerate() {
        let text = &lines[line];
        if text.trim().is_empty() {
            continue;
        }
        // `depth` is only read when `preserve_depth` doesn't already
        // override `new_cols` below, but the `continue`-on-skip branches
        // above it apply either way: a `depth_plan` entry of `None` or an
        // `opaque`-flagged line (no `depth_plan` of its own) both mean
        // "leave this line untouched", for `preserve_depth` too.
        let depth = if let Some(plan) = depth_plan {
            let Some(depth) = plan.get(offset).copied().flatten() else {
                continue;
            };
            depth
        } else {
            if opaque.is_some_and(|o| o.get(offset).copied().unwrap_or(false)) {
                continue;
            }
            fallback.as_ref().map_or(0, |f| f[offset])
        };
        let (cur_cols, cur_chars) = leading_indent_of(text, ts);
        let new_cols = if preserve_depth { cur_cols } else { depth * sw };
        let new_indent = build_indent(new_cols, ts, settings.expandtab);
        let current_indent: String = text.chars().take(cur_chars).collect();
        if current_indent == new_indent {
            continue;
        }
        let line_start = Pos::new(line, 0);
        if cur_chars > 0
            && buf
                .apply(Edit::delete(Range::new(
                    line_start,
                    Pos::new(line, cur_chars),
                )))
                .is_err()
        {
            continue;
        }
        if !new_indent.is_empty() && buf.apply(Edit::insert(line_start, new_indent)).is_err() {
            continue;
        }
        changed = true;
    }
    changed
}

/// Vim's own `=` with no smarter indenter available (`:h indentexpr`
/// unset, no tree-sitter grammar for this buffer's language): each line's
/// depth is the bracket nesting depth entering it, counted from the start
/// of the buffer so a range reindented on its own still lands at the
/// right depth for whatever encloses it — dedented immediately for
/// however many closing brackets open the line (`}`, `)`, `]`, run
/// together or alone), and copied from the line above when the line has
/// no bracket of its own at all (a plain-text paragraph, a statement
/// with nothing to nest). A negative running depth (more closers than the
/// buffer has openers above them) clamps to `0` rather than going
/// negative and never recovering.
fn bracket_depths(lines: &[String], start_line: usize, end_line: usize) -> Vec<usize> {
    let mut depth: i64 = 0;
    for line in &lines[..start_line] {
        depth = (depth + net_bracket_delta(line)).max(0);
    }
    let mut out = Vec::with_capacity(end_line - start_line + 1);
    for line in &lines[start_line..=end_line] {
        let trimmed = line.trim_start();
        // A line with no bracket of its own has nothing to dedent for,
        // so it lands at the running depth unchanged — "the previous
        // line's indent" in exactly the cases where the previous line
        // didn't itself open or close anything either.
        let leading_closers = trimmed.chars().take_while(|&c| is_closer(c)).count() as i64;
        out.push((depth - leading_closers).max(0) as usize);
        depth = (depth + net_bracket_delta(line)).max(0);
    }
    out
}

fn is_closer(c: char) -> bool {
    matches!(c, '}' | ')' | ']')
}

fn net_bracket_delta(line: &str) -> i64 {
    let mut delta = 0i64;
    for c in line.chars() {
        match c {
            '{' | '(' | '[' => delta += 1,
            '}' | ')' | ']' => delta -= 1,
            _ => {}
        }
    }
    delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn settings(shiftwidth: usize, expandtab: bool) -> IndentSettings {
        IndentSettings {
            shiftwidth,
            tabstop: shiftwidth.max(1),
            expandtab,
        }
    }

    #[test]
    fn bracket_fallback_reindents_a_badly_indented_block() {
        let mut buf = VecBuffer::from_text("if x {\nfoo();\n  bar();\n}\n");
        let changed = reindent_lines(&mut buf, 0, 3, &settings(2, true), None, None, false);
        assert!(changed);
        assert_eq!(buf.text(), "if x {\n  foo();\n  bar();\n}\n");
    }

    #[test]
    fn bracket_fallback_is_idempotent() {
        let mut buf = VecBuffer::from_text("if x {\nfoo();\n  bar();\n}\n");
        reindent_lines(&mut buf, 0, 3, &settings(2, true), None, None, false);
        let once = buf.text();
        let changed_again = reindent_lines(&mut buf, 0, 3, &settings(2, true), None, None, false);
        assert!(!changed_again);
        assert_eq!(buf.text(), once);
    }

    #[test]
    fn bracket_fallback_keeps_the_previous_lines_indent_with_no_brackets_of_its_own() {
        let mut buf = VecBuffer::from_text("{\n  one\n      two\n}\n");
        reindent_lines(&mut buf, 0, 3, &settings(2, true), None, None, false);
        // Neither "one" nor "two" has a bracket of its own, so both copy
        // the depth the opening "{" line left behind.
        assert_eq!(buf.text(), "{\n  one\n  two\n}\n");
    }

    #[test]
    fn never_touches_a_blank_line() {
        let mut buf = VecBuffer::from_text("{\n\n   \n}\n");
        let changed = reindent_lines(&mut buf, 0, 3, &settings(2, true), None, None, false);
        assert!(!changed);
        assert_eq!(buf.text(), "{\n\n   \n}\n");
    }

    #[test]
    fn a_depth_plan_skips_an_opaque_line_outright() {
        let mut buf = VecBuffer::from_text("fn f() {\nlet s = \"a\nb\";\n}\n");
        let plan = vec![Some(0), Some(1), None, Some(0)];
        reindent_lines(&mut buf, 0, 3, &settings(4, true), Some(&plan), None, false);
        // Line 2 ("b\";") is flagged opaque in the plan and keeps its own
        // (unindented) leading whitespace exactly as written.
        assert_eq!(buf.text(), "fn f() {\n    let s = \"a\nb\";\n}\n");
    }

    #[test]
    fn preserve_depth_only_normalises_tabs_and_spaces() {
        let mut buf = VecBuffer::from_text("if x:\n\tpass\n");
        let changed = reindent_lines(&mut buf, 0, 1, &settings(4, true), None, None, true);
        assert!(changed);
        // The line keeps its one-tab-stop depth; only the character used
        // to express it changes (tab -> 4 spaces, `expandtab` is set).
        assert_eq!(buf.text(), "if x:\n    pass\n");
    }

    #[test]
    fn preserve_depth_skips_a_line_flagged_opaque() {
        let mut buf = VecBuffer::from_text("s = \"\"\"\n\ttext\n\"\"\"\n");
        let opaque = vec![false, true, false];
        let changed = reindent_lines(
            &mut buf,
            0,
            2,
            &settings(4, true),
            None,
            Some(&opaque),
            true,
        );
        assert!(!changed);
        assert_eq!(buf.text(), "s = \"\"\"\n\ttext\n\"\"\"\n");
    }

    proptest::proptest! {
        /// Whatever `reindent_lines` does to leading whitespace, it never
        /// changes a line's non-whitespace content or how many lines
        /// there are — the contract `EditorWidget::reindent_selection`
        /// promises its caller.
        #[test]
        fn reindent_never_changes_content_or_line_count(
            lines in proptest::collection::vec("[ \\t]{0,4}[a-z{}()\\[\\]]{0,6}", 1..12),
            shiftwidth in 1usize..6,
            expandtab in proptest::bool::ANY,
        ) {
            let text = lines.join("\n");
            let mut buf = VecBuffer::from_text(&text);
            let before_count = buf.line_count();
            let before_stripped: Vec<String> = (0..before_count)
                .map(|i| buf.line(i).unwrap().trim_start().to_string())
                .collect();
            reindent_lines(
                &mut buf,
                0,
                before_count - 1,
                &settings(shiftwidth, expandtab),
                None,
                None,
                false,
            );
            let after_count = buf.line_count();
            let after_stripped: Vec<String> = (0..after_count)
                .map(|i| buf.line(i).unwrap().trim_start().to_string())
                .collect();
            proptest::prop_assert_eq!(before_count, after_count);
            proptest::prop_assert_eq!(before_stripped, after_stripped);
        }
    }
}
