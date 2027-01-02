//! `<`/`>` (shift, including their doubled `<<`/`>>` forms and `=`'s
//! host-owned reindent) and `J`/`gJ` (join).
//!
//! `<`/`>`/`=` reuse [`crate::operator`]'s existing `d`/`y` dispatch the
//! same way `crate::operator_change`/`crate::operator_case` do:
//! [`crate::operator::Op::ShiftLeft`]/[`Op::ShiftRight`]/[`Op::HostIndent`]
//! are just another arm in `operator`'s two range primitives, always
//! coerced to a whole-line range before reaching [`shift_lines`]/
//! [`host_indent`] below — `:h <` operates linewise regardless of its
//! motion's own type, unlike every operator in `crate::operator` itself.
//! `J`/`gJ` aren't operators at all (no motion follows them), so they're
//! called directly from `crate::engine`.

use quadraui_text::{CommandId, Edit, Effect, Pos, Range, TextBuffer};

use crate::engine::{HostContext, VimEngine};
use crate::motion;

// ---------------------------------------------------------------------
// `<`/`>`: shift lines `start_line..=end_line` by one `'shiftwidth'`.
// ---------------------------------------------------------------------

/// `op`'s arm (for [`crate::operator::Op::ShiftLeft`]/[`Op::ShiftRight`])
/// in both [`crate::operator::apply_charwise`] (already coerced to a line
/// span by the time it gets here) and [`crate::operator::apply_linewise`].
/// `times` repeats the whole shift that many `'shiftwidth'`s in one undo
/// group — Normal mode's own `<<`/`>>` always pass `1` (its own count
/// means "this many *lines*", already folded into `start_line..=end_line`
/// by the caller); only Visual's counted `<`/`>` means "this many
/// `'shiftwidth'`s" (`:h v_<`) and passes anything else.
/// The buffer-only half of [`shift_lines`]: indents/dedents every line in
/// `start_line..=end_line` by `times` `'shiftwidth'`s, with no cursor
/// movement and no [`VimEngine`] involved. A caller with its own
/// cursor-placement rule for a line shift — quadraui-editor's `:>`/`:<` ex
/// commands land on the shifted range's *last* line, unlike Normal mode
/// `>>`'s own first-line rule — calls this directly instead of
/// [`shift_lines`], whose cursor convention is Normal mode's own.
pub fn shift_lines_buffer<B: TextBuffer>(
    buf: &mut B,
    ctx: &HostContext,
    start_line: usize,
    end_line: usize,
    right: bool,
    times: usize,
) {
    if start_line > end_line {
        return;
    }
    let sw = ctx.shiftwidth.max(1);
    let ts = ctx.tabstop.max(1);
    for _ in 0..times.max(1) {
        if right {
            indent_lines(buf, ctx, start_line, end_line, sw, ts);
        } else {
            dedent_lines(buf, ctx, start_line, end_line, sw, ts);
        }
    }
}

pub(crate) fn shift_lines<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    start_line: usize,
    end_line: usize,
    right: bool,
    times: usize,
) -> Vec<Effect> {
    if start_line > end_line {
        return Vec::new();
    }
    let pos = engine.primary_pos();
    let target_vcol = motion::display_col(buf, ctx, pos);

    let mut effects = vec![Effect::UndoGroupBegin];
    shift_lines_buffer(buf, ctx, start_line, end_line, right, times);
    // The cursor always lands on the range's first line (`:h <`), even when
    // every line in it was already at column 0 and nothing actually
    // changed — a shift with a valid line range never fails the way a
    // motion with nothing to act on does.
    engine.curswant = None;
    let line = start_line.min(buf.line_count().saturating_sub(1));
    let col = if ctx.startofline {
        motion::first_non_blank(buf, line).col
    } else {
        motion::col_for_display_col(buf, ctx, line, target_vcol)
    };
    engine.set_primary_cursor(Pos::new(line, col));
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// Display columns a leading run of spaces/tabs covers, and how many
/// characters that run is — shared by [`indent_lines`]/[`dedent_lines`]'s
/// two passes over the same measurement.
pub(crate) fn leading_indent<B: TextBuffer + ?Sized>(
    buf: &B,
    line: usize,
    ts: usize,
) -> (usize, usize) {
    match buf.line(line) {
        Some(l) => leading_indent_of(&l, ts),
        None => (0, 0),
    }
}

/// [`leading_indent`], for a line that isn't in a buffer yet — the text a
/// put is about to insert (`crate::operator::put_indent_adjusted`), or a
/// host measuring a line's current indent before replacing it (e.g. an
/// editor-layer reindenter building the new leading whitespace a `=`
/// re-indent settles on).
pub fn leading_indent_of(line: &str, ts: usize) -> (usize, usize) {
    let mut cols = 0usize;
    let mut chars = 0usize;
    for c in line.chars() {
        match c {
            ' ' => {
                cols += 1;
                chars += 1;
            }
            '\t' => {
                cols += ts - cols % ts;
                chars += 1;
            }
            _ => break,
        }
    }
    (cols, chars)
}

/// The text `'shiftwidth'`-indenting code (and the editor-layer
/// reindenter below it) builds to replace a line's current leading
/// whitespace with: `cols` display columns of indent, as spaces when
/// `expand` (`'expandtab'`) is set, otherwise as many whole tabs as fit in
/// `cols` at `ts` (`'tabstop'`) columns each, plus the spaces left over.
pub fn build_indent(cols: usize, ts: usize, expand: bool) -> String {
    if expand {
        " ".repeat(cols)
    } else {
        format!("{}{}", "\t".repeat(cols / ts), " ".repeat(cols % ts))
    }
}

fn replace_indent<B: TextBuffer>(buf: &mut B, line: usize, chars: usize, new_indent: &str) -> bool {
    let line_start = Pos::new(line, 0);
    if chars > 0
        && buf
            .apply(Edit::delete(Range::new(line_start, Pos::new(line, chars))))
            .is_err()
    {
        return false;
    }
    buf.apply(Edit::insert(line_start, new_indent.to_string()))
        .is_ok()
}

/// `>`: one `'shiftwidth'` further right on every non-empty line in
/// `start_line..=end_line` — a wholly empty line is never indented
/// (`:h >`), and `'shiftround'` lands on the next multiple of
/// `'shiftwidth'` instead of always adding exactly one.
fn indent_lines<B: TextBuffer>(
    buf: &mut B,
    ctx: &HostContext,
    start_line: usize,
    end_line: usize,
    sw: usize,
    ts: usize,
) -> bool {
    let end_line = end_line.min(buf.line_count().saturating_sub(1));
    let mut changed = false;
    for line in start_line..=end_line {
        if buf.line_len(line) == 0 {
            continue;
        }
        let (cols, chars) = leading_indent(buf, line, ts);
        let new_cols = if ctx.shiftround {
            (cols / sw + 1) * sw
        } else {
            cols + sw
        };
        if replace_indent(buf, line, chars, &build_indent(new_cols, ts, ctx.expandtab)) {
            changed = true;
        }
    }
    changed
}

/// `<`: one `'shiftwidth'` further left on every line in `start_line..=end_line`
/// that has leading indent to remove — each line's own current indent decides
/// how much comes off (`:h <`); a line with less indent than `'shiftwidth'`
/// just goes to column 0, and a sibling line's smaller indent never caps how
/// far another line in the same range can dedent. `'shiftround'` rounds each
/// line down to the previous multiple of `'shiftwidth'` from its own current
/// indent instead of subtracting a fixed amount.
fn dedent_lines<B: TextBuffer>(
    buf: &mut B,
    ctx: &HostContext,
    start_line: usize,
    end_line: usize,
    sw: usize,
    ts: usize,
) -> bool {
    let end_line = end_line.min(buf.line_count().saturating_sub(1));
    let mut changed = false;
    for line in start_line..=end_line {
        let (cols, chars) = leading_indent(buf, line, ts);
        if chars == 0 {
            continue;
        }
        let new_cols = if ctx.shiftround {
            if cols == 0 {
                0
            } else {
                ((cols - 1) / sw) * sw
            }
        } else {
            cols.saturating_sub(sw)
        };
        if new_cols == cols {
            continue;
        }
        if replace_indent(buf, line, chars, &build_indent(new_cols, ts, ctx.expandtab)) {
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------------
// `=`: host-owned reindent — this crate holds no indenter of its own.
// ---------------------------------------------------------------------

/// `op`'s arm (for [`crate::operator::Op::HostIndent`]) in both
/// [`crate::operator::apply_charwise`]/[`apply_linewise`]: asks the host to
/// reindent `start_line..=end_line` itself, making no buffer edit — `=` is
/// reachable through [`crate::VimEngine`] so a host that wants it can hook
/// [`quadraui_text::Effect::HostCommand`], but this crate ships no indent
/// policy to drive it with.
pub(crate) fn host_indent(start_line: usize, end_line: usize) -> Vec<Effect> {
    vec![Effect::host_command(
        CommandId::INDENT,
        vec![start_line.to_string(), end_line.to_string()],
    )]
}

// ---------------------------------------------------------------------
// `J`/`gJ`: join lines.
// ---------------------------------------------------------------------

/// `J` with `count`: joins `count` lines (so plain `J`, `count == 1`,
/// joins 2) starting at the cursor, collapsing each pair's newline (plus
/// the next line's leading whitespace) into one space — none at all when
/// the next line is blank or starts with `)`, or the current line is empty
/// or already ends in whitespace; two when `'joinspaces'` is set and the
/// current line ends in `.`/`!`/`?`. A `count` reaching past the buffer's
/// last line just joins however many lines remain, it does not abort.
pub(crate) fn join_lines<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    count: usize,
) -> Vec<Effect> {
    let start_line = engine.primary_pos().line;
    let joins = joins_for(buf, start_line, count);
    if joins == 0 {
        return Vec::new();
    }
    let mut effects = vec![Effect::UndoGroupBegin];
    let mut join_col = 0usize;
    for _ in 0..joins {
        let cur_len = buf.line_len(start_line);
        let newline_pos = Pos::new(start_line, cur_len);
        let next_line: String = buf
            .line(start_line + 1)
            .map(|l| l.into_owned())
            .unwrap_or_default();
        let leading_ws = next_line
            .chars()
            .take_while(|&c| motion::is_white(c))
            .count();
        let next_non_ws = next_line.chars().nth(leading_ws);
        let last_char = buf.line(start_line).and_then(|l| l.chars().last());
        let ends_with_ws = last_char.is_some_and(motion::is_white);
        // `:h J`: a space is skipped when the next line is blank, or
        // starts with `)` — `]`/`}` are ordinary characters here and do
        // get the usual space. The current line contributes nothing to
        // join on (blank, or trimmed to nothing by `ends_with_ws` above)
        // also takes no space, so it doesn't open with a stray one.
        let should_add_space = !matches!(next_non_ws, None | Some(')'));
        let insert_space = should_add_space && !ends_with_ws && cur_len > 0;
        let sentence_end = matches!(last_char, Some('.') | Some('!') | Some('?'));
        let space = if insert_space && ctx.joinspaces && sentence_end {
            "  "
        } else {
            " "
        };
        let del_range = Range::new(newline_pos, Pos::new(start_line + 1, leading_ws));
        if buf.apply(Edit::delete(del_range)).is_err() {
            break;
        }
        if insert_space
            && buf
                .apply(Edit::insert(newline_pos, space.to_string()))
                .is_err()
        {
            break;
        }
        join_col = newline_pos.col;
    }
    land_after_join(engine, buf, start_line, join_col);
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `gJ` with `count`: like [`join_lines`], but removes only the newline —
/// no space, and the next line's leading whitespace survives.
pub(crate) fn join_lines_no_space<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    count: usize,
) -> Vec<Effect> {
    let start_line = engine.primary_pos().line;
    let joins = joins_for(buf, start_line, count);
    if joins == 0 {
        return Vec::new();
    }
    let mut effects = vec![Effect::UndoGroupBegin];
    let mut join_col = 0usize;
    for _ in 0..joins {
        let cur_len = buf.line_len(start_line);
        join_col = cur_len;
        let newline_pos = Pos::new(start_line, cur_len);
        if buf
            .apply(Edit::delete(Range::new(
                newline_pos,
                Pos::new(start_line + 1, 0),
            )))
            .is_err()
        {
            break;
        }
    }
    land_after_join(engine, buf, start_line, join_col);
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// How many joins `count` asks for (`:h J`: plain `J`/`gJ` join 2 lines —
/// one join — `3J` joins 3 — two joins), clamped to however many lines
/// actually follow the cursor.
fn joins_for<B: TextBuffer>(buf: &B, start_line: usize, count: usize) -> usize {
    let joins = if count <= 1 { 1 } else { count - 1 };
    joins.min(buf.line_count().saturating_sub(start_line + 1))
}

fn land_after_join<B: TextBuffer>(engine: &mut VimEngine, buf: &B, line: usize, join_col: usize) {
    engine.curswant = None;
    let max = buf.line_len(line).saturating_sub(1);
    engine.set_primary_cursor(Pos::new(line, join_col.min(max)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    #[test]
    fn shift_right_adds_one_shiftwidth() {
        let mut buf = VecBuffer::from_text("foo");
        let ctx = HostContext {
            shiftwidth: 2,
            expandtab: true,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        shift_lines(&mut engine, &mut buf, &ctx, 0, 0, true, 1);
        assert_eq!(buf.text(), "  foo");
    }

    #[test]
    fn shift_lines_buffer_shifts_with_no_cursor_or_engine() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let ctx = HostContext {
            shiftwidth: 2,
            expandtab: true,
            ..HostContext::default()
        };
        shift_lines_buffer(&mut buf, &ctx, 0, 1, true, 1);
        assert_eq!(buf.text(), "  foo\n  bar");
    }

    #[test]
    fn shift_left_removes_at_most_one_shiftwidth() {
        let mut buf = VecBuffer::from_text("      foo");
        let ctx = HostContext {
            shiftwidth: 2,
            expandtab: true,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        shift_lines(&mut engine, &mut buf, &ctx, 0, 0, false, 1);
        assert_eq!(buf.text(), "    foo");
    }

    #[test]
    fn shift_right_skips_an_empty_line() {
        let mut buf = VecBuffer::from_text("foo\n\nbar");
        let ctx = HostContext {
            shiftwidth: 2,
            expandtab: true,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        shift_lines(&mut engine, &mut buf, &ctx, 0, 2, true, 1);
        assert_eq!(buf.text(), "  foo\n\n  bar");
    }

    #[test]
    fn join_basic_inserts_one_space() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        join_lines(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "foo bar");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 3));
    }

    #[test]
    fn join_before_a_closing_paren_adds_no_space() {
        let mut buf = VecBuffer::from_text("foo\n)bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        join_lines(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "foo)bar");
    }

    #[test]
    fn join_onto_a_closing_brace_still_adds_a_space() {
        // Only `)` suppresses the usual space (`:h J`); `}`/`]` don't.
        let mut buf = VecBuffer::from_text("foo\n}");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        join_lines(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "foo }");
    }

    #[test]
    fn join_from_a_blank_line_adds_no_leading_space() {
        let mut buf = VecBuffer::from_text("\nfoo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        join_lines(&mut engine, &mut buf, &ctx, 1);
        assert_eq!(buf.text(), "foo");
    }

    #[test]
    fn gj_removes_only_the_newline() {
        let mut buf = VecBuffer::from_text("foo\n  bar");
        let mut engine = VimEngine::new();
        join_lines_no_space(&mut engine, &mut buf, 1);
        assert_eq!(buf.text(), "foo  bar");
    }

    #[test]
    fn three_j_joins_three_lines_two_joins() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        join_lines(&mut engine, &mut buf, &ctx, 3);
        assert_eq!(buf.text(), "a b c\nd");
    }
}
