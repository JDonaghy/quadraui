//! `~` (direct) and `g~`/`gu`/`gU`/`g?` (operators-with-motion, including
//! their doubled `g~~`/`guu`/`gUU`/`g??` forms) — toggle/lower/upper/ROT13
//! case, never touching a register (`:h g~`).
//!
//! `g~{motion}` etc. reuse [`crate::operator`]'s existing `d`/`y` dispatch
//! the same way `crate::operator_change` does: [`crate::operator::Op`]'s
//! `CaseToggle`/`CaseLower`/`CaseUpper`/`Rot13` variants are just another
//! arm in `operator`'s two range primitives, which call
//! [`apply_case_charwise`]/[`apply_case_linewise`] below to do the actual
//! transform.

use quadraui_text::{Edit, Effect, Pos, Range, TextBuffer};

use crate::engine::VimEngine;
use crate::motion;
use crate::operator::{self, Op};

/// `op`'s per-character transform — the one piece of logic that actually
/// differs between `g~`/`gu`/`gU`/`g?`, kept 1:1 in codepoint count (a
/// locale-sensitive multi-codepoint case fold, e.g. German `ß` → `SS`,
/// would desync a transformed range's length from the range it replaces)
/// so every caller can delete-then-reinsert over the exact same [`Range`]
/// it read.
fn map_char(op: Op, c: char) -> char {
    match op {
        Op::CaseToggle => {
            if c.is_uppercase() {
                c.to_lowercase().next().unwrap_or(c)
            } else if c.is_lowercase() {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                c
            }
        }
        Op::CaseLower => c.to_lowercase().next().unwrap_or(c),
        Op::CaseUpper => c.to_uppercase().next().unwrap_or(c),
        Op::Rot13 => rot13_char(c),
        // Not a case operator — never called with one of these.
        Op::Delete
        | Op::Yank
        | Op::Change
        | Op::ShiftLeft
        | Op::ShiftRight
        | Op::HostIndent
        | Op::Format { .. }
        | Op::Discard => c,
    }
}

fn rot13_char(c: char) -> char {
    match c {
        'a'..='z' => (((c as u8 - b'a' + 13) % 26) + b'a') as char,
        'A'..='Z' => (((c as u8 - b'A' + 13) % 26) + b'A') as char,
        _ => c,
    }
}

pub(crate) fn transform(op: Op, s: &str) -> String {
    s.chars().map(|c| map_char(op, c)).collect()
}

/// `op`'s arm in [`crate::operator::apply_charwise`]: transforms the exact
/// `range` in place (its `end` exclusive), leaving the cursor at its start
/// (`:h g~`'s "cursor is left at the start of the given area").
pub(crate) fn apply_case_charwise<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    op: Op,
    range: Range,
    text: &str,
) -> Vec<Effect> {
    let replacement = transform(op, text);
    let mut effects = vec![Effect::UndoGroupBegin];
    if buf.apply(Edit::delete(range)).is_ok()
        && buf.apply(Edit::insert(range.start, replacement)).is_ok()
    {
        engine.curswant = None;
        engine.set_primary_cursor(range.start);
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `op`'s arm in [`crate::operator::apply_linewise`]: transforms lines
/// `start_line..=end_line` in place, landing on the first non-blank of
/// `start_line` (`:h g~~`'s cursor rule for the linewise/doubled form).
///
/// `text` is [`crate::operator::text_of_lines`]'s convention (every line
/// followed by `\n`, including a synthetic trailing one past the buffer's
/// real content when `end_line` is its last line) — `transform` leaves
/// every `\n` untouched, so only that one synthetic trailing separator
/// needs stripping before the result is spliced back over the lines'
/// *actual* span, which never has a separator trailing the buffer's last
/// line.
pub(crate) fn apply_case_linewise<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    op: Op,
    start_line: usize,
    end_line: usize,
    text: &str,
) -> Vec<Effect> {
    let transformed = transform(op, text);
    let body = transformed.strip_suffix('\n').unwrap_or(&transformed);
    let range = Range::new(
        Pos::new(start_line, 0),
        Pos::new(end_line, buf.line_len(end_line)),
    );
    let mut effects = vec![Effect::UndoGroupBegin];
    if buf.apply(Edit::delete(range)).is_ok()
        && buf
            .apply(Edit::insert(range.start, body.to_string()))
            .is_ok()
    {
        engine.curswant = None;
        engine.set_primary_cursor(motion::first_non_blank(buf, start_line));
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

// ---------------------------------------------------------------------
// `~`: direct, not an operator — toggles `count` characters and advances.
// ---------------------------------------------------------------------

/// `~` with `count`: toggles the case of up to `count` characters starting
/// at the cursor (clamped to the line, like `x`), landing just past the
/// last one toggled (clamped to the line's last column when that would run
/// past it). Touches no register (`:h ~`).
pub(crate) fn toggle_case_at_cursor<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let available = buf.line_len(pos.line).saturating_sub(pos.col);
    let to_toggle = count.min(available);
    if to_toggle == 0 {
        return Vec::new();
    }
    let range = Range::new(pos, Pos::new(pos.line, pos.col + to_toggle));
    let text = operator::text_in_range(buf, range);
    let toggled = transform(Op::CaseToggle, &text);
    let mut effects = vec![Effect::UndoGroupBegin];
    if buf.apply(Edit::delete(range)).is_ok() && buf.apply(Edit::insert(pos, toggled)).is_ok() {
        let max = buf.line_len(pos.line).saturating_sub(1);
        engine.curswant = None;
        engine.set_primary_cursor(Pos::new(pos.line, (pos.col + to_toggle).min(max)));
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    #[test]
    fn tilde_toggles_count_chars_and_lands_just_past_the_last_one() {
        let mut buf = VecBuffer::from_text("aBc");
        let mut engine = VimEngine::new();
        toggle_case_at_cursor(&mut engine, &mut buf, 2);
        assert_eq!(buf.text(), "Abc");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
    }

    #[test]
    fn tilde_clamps_to_the_end_of_the_line() {
        let mut buf = VecBuffer::from_text("ab");
        let mut engine = VimEngine::new();
        toggle_case_at_cursor(&mut engine, &mut buf, 5);
        assert_eq!(buf.text(), "AB");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
    }

    #[test]
    fn case_charwise_transforms_in_place_and_lands_on_the_start() {
        let mut buf = VecBuffer::from_text("foo bar");
        let mut engine = VimEngine::new();
        let range = Range::new(Pos::new(0, 0), Pos::new(0, 3));
        let text = operator::text_in_range(&buf, range);
        apply_case_charwise(&mut engine, &mut buf, Op::CaseUpper, range, &text);
        assert_eq!(buf.text(), "FOO bar");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn case_linewise_does_not_grow_a_trailing_blank_line() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let mut engine = VimEngine::new();
        let text = operator::text_of_lines(&buf, 0, 1);
        apply_case_linewise(&mut engine, &mut buf, Op::CaseUpper, 0, 1, &text);
        assert_eq!(buf.text(), "FOO\nBAR");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn rot13_is_its_own_inverse() {
        assert_eq!(transform(Op::Rot13, "Hello, World!"), "Uryyb, Jbeyq!");
        assert_eq!(transform(Op::Rot13, "Uryyb, Jbeyq!"), "Hello, World!");
    }
}
