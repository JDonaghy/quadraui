//! Incremental reparse must agree with a from-scratch parse.
//!
//! A property test applies random sequences of `Edit`s (multi-line inserts,
//! cross-line deletes, multi-byte UTF-8) to a buffer and to a `Syntax`
//! through `Syntax::apply_edit`, and to a second `Syntax` as whole new texts
//! through `Syntax::reparse_incremental`. After every edit that leaves the
//! text well-formed, both must report exactly the per-line highlights of a
//! fresh parse of the same text.
#![cfg(any(
    feature = "rust",
    feature = "sql",
    feature = "python",
    feature = "json"
))]

use proptest::prelude::*;
use quadraui_syntax::tree_sitter::InputEdit;
use quadraui_syntax::{
    invert_edit, ParseClock, Syntax, SyntaxLanguage, SyntaxReparseOutcome, SyntaxStats,
};
use quadraui_text::{Edit, Pos, Range, TextBuffer, VecBuffer};

/// Snippets inserted by the random edits: tokens that open and close
/// strings, comments and blocks (so edits restructure the tree), newlines,
/// and multi-byte characters (so `char` columns and byte offsets differ).
const SNIPPETS: &[&str] = &[
    "a",
    "_x",
    "(",
    ")",
    "{",
    "}",
    ";",
    " ",
    "\n",
    "\"",
    "'",
    "//",
    "/*",
    "*/",
    "--",
    "#",
    "é",
    "字",
    "🙂",
    "fn f() {}\n",
    "SELECT 1;\n",
    "let s = \"q\";",
    "x = [1, 2]\n",
    "\n    ",
    "end",
];

/// One random edit, resolved against the buffer at the time it is applied
/// so every generated edit is valid there.
#[derive(Debug, Clone)]
enum Op {
    Insert {
        line: usize,
        col: usize,
        snippet: usize,
    },
    Delete {
        line: usize,
        col: usize,
        len: usize,
    },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (any::<usize>(), any::<usize>(), 0..SNIPPETS.len())
            .prop_map(|(line, col, snippet)| Op::Insert { line, col, snippet }),
        2 => (any::<usize>(), any::<usize>(), 1usize..12)
            .prop_map(|(line, col, len)| Op::Delete { line, col, len }),
    ]
}

/// The position `chars` characters after `from`, newlines counting as one,
/// clamped to the end of the buffer.
fn advance(buffer: &VecBuffer, from: Pos, mut chars: usize) -> Pos {
    let mut pos = from;
    while chars > 0 {
        let len = buffer.line_len(pos.line);
        let room = len - pos.col;
        if chars <= room {
            pos.col += chars;
            break;
        }
        if pos.line + 1 >= buffer.line_count() {
            pos.col = len;
            break;
        }
        chars -= room + 1;
        pos = Pos::new(pos.line + 1, 0);
    }
    pos
}

fn resolve(buffer: &VecBuffer, op: &Op) -> Edit {
    let at = |line: usize, col: usize| {
        let line = line % buffer.line_count();
        Pos::new(line, col % (buffer.line_len(line) + 1))
    };
    match *op {
        Op::Insert { line, col, snippet } => Edit::insert(at(line, col), SNIPPETS[snippet]),
        Op::Delete { line, col, len } => {
            let start = at(line, col);
            Edit::delete(Range::new(start, advance(buffer, start, len)))
        }
    }
}

/// A from-scratch parse used throughout this file as the ground truth an
/// incremental/budgeted `Syntax` is checked against — never the device
/// under test. The budget is off: the random edits this file generates
/// (and `budget`'s own pathological fixtures) can trigger tree-sitter
/// error-recovery blowups that have nothing to do with the parse budget
/// feature (covered on its own in the `budget` module below), and a
/// cancelled oracle would silently compare against empty highlights
/// instead of a real parse.
fn fresh(language: SyntaxLanguage, text: &str) -> Syntax {
    let mut syntax = Syntax::new_for_language(language);
    syntax.set_parse_budget(None);
    syntax.reparse(text);
    syntax
}

/// A chunk provider over `text` that hands back at most `chunk_size` bytes
/// per call (snapped to a char boundary, as a real rope's own chunks
/// always are) — small enough that [`Syntax::reparse_with_edits_from_chunks`]
/// has to call it several times per reparse instead of reading `text`
/// whole in one call, the way [`Syntax::reparse_incremental`]'s own
/// internal `&str` source would.
fn chunked_reader<'a>(text: &'a str, chunk_size: usize) -> impl FnMut(usize) -> &'a str {
    move |i: usize| {
        if i >= text.len() {
            return "";
        }
        let mut end = (i + chunk_size).min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        &text[i..end]
    }
}

/// Undoes `edits` (in the order they were originally recorded) against
/// `syntax`'s current tree by inverting and reversing them — no text
/// diffing — then asserts the result matches a fresh parse of `want_text`
/// exactly (or, on text that doesn't parse cleanly, at least covers every
/// line — see [`check_language`]'s own comment on tree-sitter's error
/// recovery).
fn assert_undo_matches_fresh(
    syntax: &mut Syntax,
    language: SyntaxLanguage,
    edits: &[InputEdit],
    want_text: &str,
) {
    let inverted: Vec<InputEdit> = edits.iter().rev().copied().map(invert_edit).collect();
    syntax.reparse_with_edits_from_chunks(&inverted, want_text.len(), chunked_reader(want_text, 5));
    assert_eq!(
        syntax.text(),
        Some(want_text),
        "undo must restore the exact text"
    );
    let want = fresh(language, want_text);
    if want.tree().is_some_and(|t| t.root_node().has_error()) {
        assert_eq!(syntax.line_highlights().len(), want.line_highlights().len());
        return;
    }
    assert_eq!(
        syntax.line_highlights(),
        want.line_highlights(),
        "undo diverged from a fresh parse of {want_text:?}"
    );
}

/// [`assert_undo_matches_fresh`]'s counterpart: replays `edits` forward,
/// in their original order.
fn assert_redo_matches_fresh(
    syntax: &mut Syntax,
    language: SyntaxLanguage,
    edits: &[InputEdit],
    want_text: &str,
) {
    syntax.reparse_with_edits_from_chunks(edits, want_text.len(), chunked_reader(want_text, 5));
    assert_eq!(
        syntax.text(),
        Some(want_text),
        "redo must restore the exact text"
    );
    let want = fresh(language, want_text);
    if want.tree().is_some_and(|t| t.root_node().has_error()) {
        assert_eq!(syntax.line_highlights().len(), want.line_highlights().len());
        return;
    }
    assert_eq!(
        syntax.line_highlights(),
        want.line_highlights(),
        "redo diverged from a fresh parse of {want_text:?}"
    );
}

fn check_language(language: SyntaxLanguage, seed: &str, ops: &[Op]) {
    let mut buffer = VecBuffer::from_text(seed);
    let mut by_edit = Syntax::new_for_language(language);
    // This property test is about incremental reuse matching a fresh
    // parse at every step, not about the parse budget (its own `budget`
    // module below) — disabled so a garbled intermediate text's
    // error-recovery cost never leaves `by_edit` stale mid-sequence,
    // which `stats().full_parses == 1`'s own assertion below, and every
    // step's exact-match assertion, both assume it never is.
    by_edit.set_parse_budget(None);
    by_edit
        .apply_edit(&Edit::insert(Pos::new(0, 0), seed))
        .unwrap();
    let mut by_text = fresh(language, seed);
    // Every `InputEdit` `by_edit.apply_edit` actually used, in order —
    // the "undo group" [`assert_undo_matches_fresh`]/
    // [`assert_redo_matches_fresh`] replay below, covering a *grouped*
    // undo/redo (the whole random sequence) on top of each step's own
    // from-scratch check above.
    let mut recorded_edits: Vec<InputEdit> = Vec::new();

    for (step, op) in ops.iter().enumerate() {
        let edit = resolve(&buffer, op);
        buffer.apply(edit.clone()).unwrap();
        let text = buffer.text();

        if let SyntaxReparseOutcome::Incremental {
            edit: input_edit, ..
        } = by_edit.apply_edit(&edit).unwrap()
        {
            recorded_edits.push(input_edit);
        }
        by_text.reparse_incremental(&text);

        assert_eq!(by_edit.text(), Some(text.as_str()), "step {step}: {edit:?}");
        let fresh = fresh(language, &text);
        let want = fresh.line_highlights();
        if fresh.tree().is_some_and(|t| t.root_node().has_error()) {
            // Tree-sitter's error recovery depends on which subtrees an
            // incremental parse reuses, so on text that doesn't parse it
            // only promises *a* recovery, not the one a fresh parse picks.
            // Highlights must still cover every line; exact agreement is
            // checked on every edit that leaves the text well-formed.
            assert_eq!(by_edit.line_highlights().len(), want.len(), "step {step}");
            assert_eq!(by_text.line_highlights().len(), want.len(), "step {step}");
            continue;
        }
        assert_eq!(
            by_edit.line_highlights(),
            want,
            "step {step}: apply_edit({edit:?}) diverged from a fresh parse of {text:?}"
        );
        assert_eq!(
            by_text.line_highlights(),
            want,
            "step {step}: reparse_incremental diverged from a fresh parse of {text:?}"
        );
    }
    assert_eq!(
        by_edit.stats().full_parses,
        1,
        "apply_edit reparsed from scratch after the first parse"
    );

    // Undo the whole group of random edits back to the seed text, then
    // redo it forward again — both via `reparse_with_edits_from_chunks`,
    // never a text diff, and each checked against a fresh parse.
    let final_text = buffer.text();
    assert_undo_matches_fresh(&mut by_edit, language, &recorded_edits, seed);
    assert_redo_matches_fresh(&mut by_edit, language, &recorded_edits, &final_text);
}

macro_rules! incremental_property {
    ($($feature:literal, $name:ident, $lang:ident, $cases:literal, $seed:expr;)*) => {$(
        #[cfg(feature = $feature)]
        proptest! {
            #![proptest_config(ProptestConfig::with_cases($cases))]
            #[test]
            fn $name(ops in prop::collection::vec(op(), 1..40)) {
                check_language(SyntaxLanguage::$lang, $seed, &ops);
            }
        }
    )*};
}

incremental_property! {
    "rust", rust_random_edits_match_full_parse, Rust, 48,
        "fn main() {\n    let s = \"字\"; // c\n    if s.len() > 0 { println!(\"{}\", s); }\n}\n";
    // The SQL grammar is far larger than the others, so each parse costs
    // more; fewer cases keep the test's run time in line with the rest.
    "sql", sql_random_edits_match_full_parse, Sql, 12,
        "-- c\nSELECT u.id, count(*) FROM users u\nWHERE u.name = 'é' AND u.x >= 1.5;\n";
    "python", python_random_edits_match_full_parse, Python, 48,
        "def f(a, b=1):\n    \"\"\"doc\"\"\"\n    return a + b  # c\n";
    "json", json_random_edits_match_full_parse, Json, 48,
        "{\n  \"k\": [1, 2.5, true, null],\n  \"s\": \"🙂\"\n}\n";
}

/// `apply_edit` details, checked on one grammar.
#[cfg(feature = "rust")]
mod apply_edit {
    use super::*;
    use quadraui_syntax::SyntaxReparseOutcome;
    use quadraui_text::EditError;

    #[test]
    fn apply_edit_converts_char_columns_to_bytes() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), "let é = \"字\";\nlet b = 1;"))
            .unwrap();
        // Column 11 (chars) is just after `"字"`, byte 13.
        let outcome = syntax
            .apply_edit(&Edit::insert(Pos::new(0, 11), "x"))
            .unwrap();
        assert_eq!(syntax.text(), Some("let é = \"字\"x;\nlet b = 1;"));
        match outcome {
            SyntaxReparseOutcome::Incremental { edit, .. } => {
                assert_eq!(edit.start_byte, "let é = \"字\"".len());
                assert_eq!(edit.new_end_byte, edit.start_byte + 1);
            }
            other => panic!("expected an incremental reparse, got {other:?}"),
        }
    }

    #[test]
    fn apply_edit_out_of_bounds_leaves_text_unchanged() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), "fn a() {}"))
            .unwrap();
        let bad = Pos::new(0, 99);
        assert_eq!(
            syntax.apply_edit(&Edit::insert(bad, "x")),
            Err(EditError::PosOutOfBounds(bad))
        );
        let range = Range::new(Pos::new(0, 0), Pos::new(3, 0));
        assert_eq!(
            syntax.apply_edit(&Edit::delete(range)),
            Err(EditError::RangeOutOfBounds(range))
        );
        assert_eq!(syntax.text(), Some("fn a() {}"));
    }

    #[test]
    fn empty_edit_does_not_reparse() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), "fn a() {}"))
            .unwrap();
        let outcome = syntax
            .apply_edit(&Edit::delete(Range::at(Pos::new(0, 3))))
            .unwrap();
        assert_eq!(outcome, SyntaxReparseOutcome::Unchanged);
        assert_eq!(syntax.stats().incremental_parses, 0);
    }

    #[test]
    fn line_highlights_before_any_parse_is_one_empty_line() {
        let syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        assert_eq!(syntax.line_highlights(), vec![Vec::new()]);
    }
}

/// `reparse_with_edits_from_chunks`/`invert_edit`: undo/redo feeding the
/// tree exact recorded `InputEdit`s, read through a chunked text source,
/// instead of diffing the whole document — the shape `Document::restore`
/// uses. Checked deterministically here, on one edit and on a group of
/// several; `check_language`'s property test above covers the same
/// contract on a grouped, randomised sequence across every grammar.
#[cfg(feature = "rust")]
mod undo_redo {
    use super::*;

    #[test]
    fn undo_then_redo_of_a_single_edit_matches_a_fresh_parse() {
        let seed = "fn main() {}";
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), seed))
            .unwrap();

        let mut buffer = VecBuffer::from_text(seed);
        let insert = Edit::insert(Pos::new(0, 11), " let x = 1;");
        buffer.apply(insert.clone()).unwrap();
        let after = buffer.text();

        let outcome = syntax.apply_edit(&insert).unwrap();
        assert_eq!(syntax.text(), Some(after.as_str()));
        let edit = match outcome {
            SyntaxReparseOutcome::Incremental { edit, .. } => edit,
            other => panic!("expected an incremental reparse, got {other:?}"),
        };

        assert_undo_matches_fresh(&mut syntax, SyntaxLanguage::Rust, &[edit], seed);
        assert_redo_matches_fresh(&mut syntax, SyntaxLanguage::Rust, &[edit], &after);
    }

    #[test]
    fn undo_then_redo_of_a_grouped_multi_edit_session_matches_a_fresh_parse() {
        let seed = "fn main() {\n}\n";
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), seed))
            .unwrap();

        // One "Insert-mode session": several edits a real editor groups
        // into a single undo step. `buffer` is a parallel ground truth
        // for what the session's own text ends up as, so this doesn't
        // have to hand-compute byte/char offsets after each edit.
        let mut buffer = VecBuffer::from_text(seed);
        let session = [
            Edit::insert(Pos::new(1, 0), "    let x = 1;\n"),
            Edit::insert(Pos::new(2, 0), "    let y = 2;\n"),
            Edit::delete(Range::new(Pos::new(1, 10), Pos::new(1, 11))), // "=" -> ""
            Edit::insert(Pos::new(1, 10), "z"),
        ];
        let mut edits = Vec::new();
        for edit in &session {
            buffer.apply(edit.clone()).unwrap();
            match syntax.apply_edit(edit).unwrap() {
                SyntaxReparseOutcome::Incremental { edit, .. } => edits.push(edit),
                SyntaxReparseOutcome::Unchanged => {}
                other => panic!("expected an incremental reparse, got {other:?}"),
            }
        }
        let after = buffer.text();
        assert_eq!(syntax.text(), Some(after.as_str()));

        assert_undo_matches_fresh(&mut syntax, SyntaxLanguage::Rust, &edits, seed);
        assert_redo_matches_fresh(&mut syntax, SyntaxLanguage::Rust, &edits, &after);
    }

    #[test]
    fn an_empty_edit_list_is_a_no_op() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax
            .apply_edit(&Edit::insert(Pos::new(0, 0), "fn a() {}"))
            .unwrap();
        let before_stats = syntax.stats();
        let outcome = syntax.reparse_with_edits_from_chunks(&[], 9, chunked_reader("fn a() {}", 5));
        assert_eq!(outcome, SyntaxReparseOutcome::Unchanged);
        assert_eq!(syntax.text(), Some("fn a() {}"));
        assert_eq!(
            syntax.stats(),
            SyntaxStats {
                unchanged_parses: 1,
                ..before_stats
            }
        );
    }
}

/// `Syntax::parse_budget`/`is_stale`/`continue_parse`: a cancelled parse
/// keeps the text current and the old tree as a placeholder, is reported as
/// stale, and resumes to exactly what a fresh full parse of the same text
/// would have produced — all on a deterministic step count, never wall
/// time.
#[cfg(feature = "rust")]
mod budget {
    use super::*;
    use std::time::Duration;

    /// Ticks a counter on every [`ParseClock::elapsed`] call instead of
    /// reading wall time: returns a duration under the budget for the
    /// first `allow` progress checks of *each* parse attempt (reset by
    /// [`ParseClock::start`]), then one far over it. A test using this
    /// forces [`SyntaxReparseOutcome::Stale`] on a step count reproducible
    /// on any machine, not on how fast this one happens to be.
    struct StepClock {
        allow: u32,
        calls: u32,
    }

    impl StepClock {
        fn new(allow: u32) -> Self {
            Self { allow, calls: 0 }
        }
    }

    impl ParseClock for StepClock {
        fn start(&mut self) {
            self.calls = 0;
        }

        fn elapsed(&mut self) -> Duration {
            self.calls += 1;
            if self.calls > self.allow {
                Duration::from_secs(1)
            } else {
                Duration::ZERO
            }
        }
    }

    /// Enough statements that tree-sitter's own internal parse-action
    /// counter — which drives the progress callback every 100 operations,
    /// regardless of wall time — crosses a [`StepClock`]'s `allow`
    /// threshold several times over, so draining a cancelled parse of this
    /// text takes several [`Syntax::continue_parse`] calls, not just one.
    fn pathological_rust(statements: usize) -> String {
        let mut text = String::from("fn f() {\n");
        for i in 0..statements {
            text.push_str(&format!("    let v{i} = {i};\n"));
        }
        text.push_str("}\n");
        text
    }

    /// Calls [`Syntax::continue_parse`] until [`Syntax::is_stale`] goes
    /// false, returning the call that finished it (or
    /// [`SyntaxReparseOutcome::Unchanged`] if it was never stale to begin
    /// with). Panics rather than looping forever if it never finishes.
    fn drain_pending(syntax: &mut Syntax) -> SyntaxReparseOutcome {
        let mut last = SyntaxReparseOutcome::Unchanged;
        for _ in 0..10_000 {
            if !syntax.is_stale() {
                return last;
            }
            last = syntax.continue_parse();
        }
        panic!("continue_parse never finished");
    }

    #[test]
    fn a_step_counted_budget_cancels_the_parse_and_keeps_the_text_current() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(2)));
        let text = pathological_rust(2000);

        assert!(matches!(
            syntax.reparse(&text),
            SyntaxReparseOutcome::Stale { .. }
        ));
        assert!(syntax.is_stale());
        assert!(syntax.tree().is_none(), "no previous tree to fall back to");
        assert_eq!(syntax.text(), Some(text.as_str()));
    }

    #[test]
    fn continuing_a_cancelled_parse_matches_a_fresh_full_parse() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(2)));
        let text = pathological_rust(2000);

        assert!(matches!(
            syntax.reparse(&text),
            SyntaxReparseOutcome::Stale { .. }
        ));

        let outcome = drain_pending(&mut syntax);
        assert!(
            matches!(outcome, SyntaxReparseOutcome::Full),
            "expected a completed full parse, got {outcome:?}"
        );
        assert!(!syntax.is_stale());

        let fresh_syntax = fresh(SyntaxLanguage::Rust, &text);
        assert_eq!(syntax.text(), fresh_syntax.text());
        assert_eq!(syntax.line_highlights(), fresh_syntax.line_highlights());
    }

    #[test]
    fn a_disabled_budget_never_goes_stale() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.set_parse_budget(None);
        // Even a clock that would trip on the very first check never gets
        // consulted: `budget = None` skips the progress callback entirely.
        syntax.set_parse_clock(Box::new(StepClock::new(0)));
        let text = pathological_rust(2000);

        assert_eq!(syntax.reparse(&text), SyntaxReparseOutcome::Full);
        assert!(!syntax.is_stale());
    }

    /// A bounded first parse of a brand-new `Syntax` opens as plain text —
    /// every line present, nothing highlighted — and only gains colours
    /// once the parse actually finishes.
    #[test]
    fn a_bounded_first_parse_opens_as_plain_text_then_gains_colours() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(2)));
        let text = pathological_rust(2000);

        assert!(matches!(
            syntax.reparse(&text),
            SyntaxReparseOutcome::Stale { .. }
        ));
        assert!(syntax.is_stale());

        let fresh_syntax = fresh(SyntaxLanguage::Rust, &text);
        let plain = syntax.line_highlights();
        assert_eq!(
            plain.len(),
            fresh_syntax.line_highlights().len(),
            "every line is already present, just uncoloured"
        );
        assert!(
            plain.iter().all(Vec::is_empty),
            "nothing is highlighted before the parse finishes"
        );

        let outcome = drain_pending(&mut syntax);
        assert!(matches!(outcome, SyntaxReparseOutcome::Full));
        let coloured = syntax.line_highlights();
        assert!(
            coloured.iter().any(|line| !line.is_empty()),
            "expected colours once the parse finished"
        );
        assert_eq!(coloured, fresh_syntax.line_highlights());
    }

    /// Edits (including multi-byte ones) applied while a parse is still
    /// pending are folded into the eventual result rather than dropped —
    /// whether or not each intervening `apply_edit` call itself resolves
    /// the pending parse before the next edit lands.
    #[test]
    fn edits_made_while_a_parse_is_pending_are_not_lost_including_multi_byte_text() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(1)));
        let seed = pathological_rust(4000);
        assert!(matches!(
            syntax.reparse(&seed),
            SyntaxReparseOutcome::Stale { .. }
        ));
        assert!(syntax.is_stale());

        let mut buffer = VecBuffer::from_text(&seed);
        // Every edit lands at the very start of the buffer, so each is
        // valid no matter what the previous ones did to the text —
        // insert, then insert again, then delete the first insertion
        // ("undo"), then insert again ("redo" plus one more edit), each
        // multi-byte.
        let edits = [
            Edit::insert(Pos::new(0, 0), "🙂"),
            Edit::insert(Pos::new(0, 0), "字"),
            Edit::delete(Range::new(Pos::new(0, 0), Pos::new(0, 1))),
            Edit::insert(Pos::new(0, 0), "é_"),
        ];
        for edit in &edits {
            buffer.apply(edit.clone()).unwrap();
            syntax.apply_edit(edit).unwrap();
            // Whatever the pending parse behind it is doing, this edit's
            // own effect on the text is visible immediately.
            assert_eq!(syntax.text(), Some(buffer.text().as_str()));
        }

        let final_text = buffer.text();
        drain_pending(&mut syntax);
        assert!(!syntax.is_stale());
        assert_eq!(syntax.text(), Some(final_text.as_str()));

        let fresh_syntax = fresh(SyntaxLanguage::Rust, &final_text);
        assert_eq!(syntax.line_highlights(), fresh_syntax.line_highlights());
    }

    /// The project's own undo/redo mechanism — record the `InputEdit` an
    /// edit resolved to, then replay it backwards/forwards via
    /// [`invert_edit`] + `reparse_with_edits_from_chunks`, never
    /// diffing text (the pattern `assert_undo_matches_fresh`/
    /// `assert_redo_matches_fresh` above use) — still has an exact edit to
    /// replay even when the parse behind it is pending:
    /// [`SyntaxReparseOutcome::Stale`]'s own `edit` field reports the same
    /// `InputEdit` [`SyntaxReparseOutcome::Incremental`] would have, so
    /// undo/redo made while a parse is pending never has to fall back to
    /// a full-text diff just because the budget cancelled it.
    #[test]
    fn undo_then_redo_via_input_edit_replay_while_a_parse_is_pending() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let seed = pathological_rust(3000);
        // The seed's own first parse completes normally (unbudgeted) —
        // this test is about an edit's *incremental* reparse going stale
        // against an already-parsed tree, the case that actually has a
        // previous tree to report an `InputEdit` against, not the
        // first-parse-never-finished case `a_bounded_first_parse_...`
        // above already covers on its own.
        syntax.set_parse_budget(None);
        assert_eq!(syntax.reparse(&seed), SyntaxReparseOutcome::Full);

        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(1)));
        let insert = Edit::insert(Pos::new(0, 0), "let 字 = 1;\n");
        let mut buffer = VecBuffer::from_text(&seed);
        buffer.apply(insert.clone()).unwrap();
        let after = buffer.text();

        let input_edit = match syntax.apply_edit(&insert).unwrap() {
            SyntaxReparseOutcome::Incremental { edit, .. } => edit,
            SyntaxReparseOutcome::Stale { edit: Some(edit) } => edit,
            other => panic!("expected an edit to record, got {other:?}"),
        };
        assert_eq!(syntax.text(), Some(after.as_str()));

        // Undo: replay the inverse edit (still possibly landing on a
        // pending parse), drain whatever that leaves pending, then check
        // against a fresh parse of the original seed text.
        syntax.reparse_with_edits_from_chunks(
            &[invert_edit(input_edit)],
            seed.len(),
            chunked_reader(&seed, 7),
        );
        drain_pending(&mut syntax);
        assert_eq!(syntax.text(), Some(seed.as_str()));
        let fresh_seed = fresh(SyntaxLanguage::Rust, &seed);
        assert_eq!(syntax.line_highlights(), fresh_seed.line_highlights());

        // Redo: replay the edit forward again, same story.
        syntax.reparse_with_edits_from_chunks(
            &[input_edit],
            after.len(),
            chunked_reader(&after, 7),
        );
        drain_pending(&mut syntax);
        assert_eq!(syntax.text(), Some(after.as_str()));
        let fresh_after = fresh(SyntaxLanguage::Rust, &after);
        assert_eq!(syntax.line_highlights(), fresh_after.line_highlights());
    }

    /// While stale, the exact-tree queries report their "nothing parsed"
    /// value, and every highlight span — taken from the previous tree with
    /// a multi-byte edit applied over it — is safe to slice the current
    /// text with. Once the parse finishes, all of them answer again.
    #[test]
    fn tree_queries_while_stale_never_index_the_new_text_with_stale_ranges() {
        let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
        let seed = format!(
            "fn s() {{ let t = \"字存җ\"; }}\n{}",
            pathological_rust(2000)
        );
        syntax.set_parse_budget(None);
        assert_eq!(syntax.reparse(&seed), SyntaxReparseOutcome::Full);
        assert!(syntax.node_at(0, 0).is_ok());
        assert!(!syntax.top_level_scopes(&seed).is_empty());
        assert!(syntax.fold_range_at(1).is_some());

        syntax.set_parse_budget(Some(Duration::from_millis(1)));
        syntax.set_parse_clock(Box::new(StepClock::new(0)));
        // A large block inserted at the top needs far more parse work than
        // the step clock allows, so it goes stale; the two edits after it
        // (the 3-byte `存` swapped for a 4-byte emoji, a stray `<` at the
        // top) then land on that stale tree via `tree.edit()`.
        let block = pathological_rust(500);
        let shift = block.matches('\n').count();
        let mut buffer = VecBuffer::from_text(&seed);
        for edit in [
            Edit::insert(Pos::new(0, 0), block.as_str()),
            Edit::delete(Range::new(Pos::new(shift, 19), Pos::new(shift, 20))),
            Edit::insert(Pos::new(shift, 19), "🙂"),
            Edit::insert(Pos::new(0, 0), "<"),
        ] {
            buffer.apply(edit.clone()).unwrap();
            let outcome = syntax.apply_edit(&edit).unwrap();
            assert!(
                matches!(outcome, SyntaxReparseOutcome::Stale { edit: Some(_) }),
                "{outcome:?}"
            );
        }
        let text = buffer.text();
        assert!(syntax.is_stale());
        assert_eq!(syntax.text(), Some(text.as_str()));

        assert!(syntax.node_at(0, 0).is_err());
        assert!(syntax.enclosing_scopes(&text, 1, 4).is_empty());
        assert!(syntax.children_of_scope(&text, 0).is_empty());
        assert!(syntax.top_level_scopes(&text).is_empty());
        assert_eq!(syntax.fold_range_at(0), None);

        let lines: Vec<&str> = text.split('\n').collect();
        let stale = syntax.line_highlights();
        assert_eq!(stale.len(), lines.len());
        assert!(
            stale.iter().any(|line| !line.is_empty()),
            "the previous tree's colours stay, moved with the text"
        );
        for (line, spans) in lines.iter().zip(&stale) {
            for span in spans {
                assert!(line.get(span.start_byte..span.end_byte).is_some());
            }
        }
        for (start, end, _) in syntax.extract_highlights(&text) {
            assert!(text.get(start..end).is_some());
        }
        let window = syntax.visible_line_highlights(shift, shift + 3);
        for (line, spans) in lines[shift..].iter().zip(&window) {
            for span in spans {
                assert!(line.get(span.start_byte..span.end_byte).is_some());
            }
        }

        drain_pending(&mut syntax);
        assert!(!syntax.is_stale());
        assert!(syntax.node_at(0, 0).is_ok());
        assert!(syntax.fold_range_at(0).is_some());
        let fresh_syntax = fresh(SyntaxLanguage::Rust, &text);
        assert_eq!(syntax.line_highlights(), fresh_syntax.line_highlights());
    }
}
