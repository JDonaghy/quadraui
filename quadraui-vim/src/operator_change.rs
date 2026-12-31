//! `c` (change) and its shortcuts (`cc`/`C`/`s`/`S`) plus `r`/`r<CR>`
//! (replace-char) — each deletes, then (`c`/`C`/`s`/`S`) enters Insert at
//! wherever the deletion landed.
//!
//! `c{motion}` itself reuses [`crate::operator`]'s existing `d`/`y`
//! dispatch — [`crate::operator::Op::Change`] is just another arm in
//! [`crate::operator`]'s two range primitives — so only two things live
//! here: the `cw`/`cW` special case (`:h cw`: a change starting on a
//! non-blank acts like `ce`, not `de`, so it never swallows the trailing
//! whitespace a plain `dw` would) and the doubled/direct forms below that
//! aren't plain "delete a range, then insert" (`cc`/`S` keep the first
//! line's indent; `r` never touches a register or Insert mode at all).
//!
//! Every function here that deletes anything returns effects whose
//! `Effect::UndoGroupBegin`/`Effect::UndoGroupEnd` nest to exactly one open
//! group for the whole `c`/`s`/`S` session: [`begin_change_insert`] opens
//! the one group that stays open (the same [`Effect::UndoGroupBegin`]
//! `i`/`a`/`o` already return) and whatever typing follows, up to `<Esc>`,
//! closes it — see `crate::insert`'s own module doc for why `o`/`O` already
//! rely on that same nesting.

use quadraui_text::{
    Edit, EditError, Effect, Key, NamedKey, Pos, Range, RegisterStore, TextBuffer,
};

use crate::engine::{HostContext, VimEngine};
use crate::insert;
use crate::motion::{self, Keyword};
use crate::operator::{self, Pending};
use crate::register;

// ---------------------------------------------------------------------
// Shared: entering Insert after a change's delete.
// ---------------------------------------------------------------------

/// Opens the one undo group a `c`/`s`/`S`/`r`-family change leaves open
/// until `<Esc>` closes it, and enters Insert at `target`.
pub(crate) fn begin_change_insert<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    target: Pos,
) -> Vec<Effect> {
    insert::enter_insert_at(engine, buf, ctx, target, 1)
}

/// Deletes lines `start..=end` down to a single empty line at `start`,
/// merging away `start + 1..=end` first (when there are any) — the shape
/// every linewise change leaves behind before Insert starts, with or
/// without [`change_lines`]'s indent preservation.
pub(crate) fn clear_lines_to_one<B: TextBuffer>(
    buf: &mut B,
    start: usize,
    end: usize,
) -> Result<(), EditError> {
    if end > start {
        operator::delete_lines(buf, start + 1, end)?;
    }
    let len = buf.line_len(start);
    if len > 0 {
        buf.apply(Edit::delete(Range::new(
            Pos::new(start, 0),
            Pos::new(start, len),
        )))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// `cc` / `S`: indent-preserving linewise change.
// ---------------------------------------------------------------------

/// `cc`/`S` with `count`: change `count` lines starting at the cursor,
/// keeping the first line's leading indent when
/// [`HostContext::resolve_autoindent`] reports one (`:h cc`'s "special
/// case" — a plain `c` + a linewise motion does *not* keep it, see
/// [`crate::operator::Op::Change`]'s `apply_linewise` arm). Clamps to
/// however many lines exist rather than aborting when `count` overruns
/// the buffer (unlike `[count]dd`).
pub(crate) fn change_lines<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let start_line = engine.primary_pos().line;
    let last = buf.line_count().saturating_sub(1);
    let end_line = (start_line + count.saturating_sub(1)).min(last);
    let indent = ctx
        .resolve_autoindent(&buf.line(start_line).unwrap_or_default())
        .unwrap_or_default();
    let text = operator::text_of_lines(buf, start_line, end_line);
    let mut effects = register::record_delete(reg, register, &text, true, true);
    if clear_lines_to_one(buf, start_line, end_line).is_ok() {
        if !indent.is_empty() {
            let _ = buf.apply(Edit::insert(Pos::new(start_line, 0), indent.clone()));
        }
        let target = Pos::new(start_line, indent.chars().count());
        effects.extend(begin_change_insert(engine, buf, ctx, target));
        // `:h 'autoindent'`: the indent this kept is removed again if
        // `<Esc>` closes the session without anything else typed onto
        // the line — the same cleanup `insert::open_line` registers for
        // `o`/`O`'s own autoindent.
        insert::remember_pending_autoindent(engine, start_line, indent);
    }
    effects
}

// ---------------------------------------------------------------------
// `C`: change to end of line.
// ---------------------------------------------------------------------

/// `C` with `count`: like `D`, but enters Insert where the deletion landed
/// instead of clamping the cursor back onto the (now shorter) line.
pub(crate) fn change_to_eol<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let last = buf.line_count().saturating_sub(1);
    let target_line = (pos.line + count.saturating_sub(1)).min(last);
    let end = Pos::new(target_line, buf.line_len(target_line));
    if pos >= end {
        // Nothing to delete (an empty line, or the cursor already sitting
        // at the end of the line/buffer) — `C` still enters Insert right
        // where the cursor is, same as `c$` with an empty range would.
        return begin_change_insert(engine, buf, ctx, pos);
    }
    let range = Range::new(pos, end);
    let text = operator::text_in_range(buf, range);
    let multiline = text.contains('\n');
    let mut effects = register::record_delete(reg, register, &text, false, multiline);
    if buf.apply(Edit::delete(range)).is_ok() {
        let target = Pos::new(pos.line, pos.col.min(buf.line_len(pos.line)));
        effects.extend(begin_change_insert(engine, buf, ctx, target));
    }
    effects
}

// ---------------------------------------------------------------------
// `s`: substitute character(s).
// ---------------------------------------------------------------------

/// `s` with `count`: deletes up to `count` characters forward (clamped to
/// the line, like `x`) into the unnamed/small-delete register, then enters
/// Insert where they were.
pub(crate) fn substitute_char<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let end_col = (pos.col + count).min(buf.line_len(pos.line));
    let mut effects = Vec::new();
    if end_col > pos.col {
        let range = Range::new(pos, Pos::new(pos.line, end_col));
        let text = operator::text_in_range(buf, range);
        effects.extend(register::record_delete(reg, register, &text, false, false));
        if buf.apply(Edit::delete(range)).is_err() {
            return effects;
        }
    }
    effects.extend(begin_change_insert(engine, buf, ctx, pos));
    effects
}

// ---------------------------------------------------------------------
// `r{char}` / `r<CR>`: replace character(s), no Insert, no register.
// ---------------------------------------------------------------------

/// `r{key}` with `count`: replaces `count` characters starting at the
/// cursor with `key` — a single typed character repeated `count` times, or
/// (`key` being `<CR>`) a single line break regardless of `count`'s value
/// (`:h r`). Fails (touching nothing) when fewer than `count` characters
/// remain on the line — `r` never crosses a line boundary itself. `key`
/// being `<Tab>` expands (with `'expandtab'` set) to the screen width a
/// `<Tab>` typed at each replaced column would occupy, the same way
/// Insert mode's own `<Tab>` does, rather than inserting a literal `<Tab>`
/// character (`:h r`'s own cross-reference to `i_<Tab>`).
pub(crate) fn replace_chars<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    count: usize,
    key: Key,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let available = buf.line_len(pos.line).saturating_sub(pos.col);
    if count == 0 || count > available {
        return Vec::new();
    }
    // A key that isn't a replaceable character (`r<Esc>`, `r<F1>`, …)
    // replaces nothing — bail before opening an undo group at all, rather
    // than emitting an empty `UndoGroupBegin`/`UndoGroupEnd` pair.
    if !matches!(
        key,
        Key::Named(NamedKey::Enter | NamedKey::Tab) | Key::Char(_)
    ) {
        return Vec::new();
    }
    let range = Range::new(pos, Pos::new(pos.line, pos.col + count));
    let mut effects = vec![Effect::UndoGroupBegin];
    let landed = match key {
        Key::Named(NamedKey::Enter) => {
            if buf.apply(Edit::delete(range)).is_ok() && buf.apply(Edit::insert(pos, "\n")).is_ok()
            {
                Some(Pos::new(pos.line + 1, 0))
            } else {
                None
            }
        }
        Key::Named(NamedKey::Tab) => {
            let replacement = if ctx.expandtab {
                let ts = ctx.tabstop.max(1);
                let mut vcol = insert::display_col_at_insert(buf, ctx, pos);
                let mut s = String::new();
                for _ in 0..count {
                    let width = ts - vcol % ts;
                    s.extend(std::iter::repeat_n(' ', width));
                    vcol += width;
                }
                s
            } else {
                std::iter::repeat_n('\t', count).collect()
            };
            let landed_col = pos.col + replacement.chars().count() - 1;
            if buf.apply(Edit::delete(range)).is_ok()
                && buf.apply(Edit::insert(pos, replacement)).is_ok()
            {
                Some(Pos::new(pos.line, landed_col))
            } else {
                None
            }
        }
        Key::Char(c) => {
            let replacement: String = std::iter::repeat_n(c, count).collect();
            if buf.apply(Edit::delete(range)).is_ok()
                && buf.apply(Edit::insert(pos, replacement)).is_ok()
            {
                Some(Pos::new(pos.line, pos.col + count - 1))
            } else {
                None
            }
        }
        _ => unreachable!("non-replaceable keys returned above"),
    };
    if let Some(landed) = landed {
        engine.curswant = None;
        engine.set_primary_cursor(landed);
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

// ---------------------------------------------------------------------
// `cw`/`cW`: `:h cw`'s "like ce" special case.
// ---------------------------------------------------------------------

/// The key after `c` + `w`/`W` — [`crate::operator::handle_operator_motion`]
/// intercepts this pair before its generic motion dispatch, since `cw`'s
/// range isn't `dw`'s.
pub(crate) fn handle_cw<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    count: usize,
    big: bool,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    if buf.line_len(pos.line) == 0 {
        // `:h cw` on a wholly empty line: nothing to delete (in particular,
        // not the newline a plain `dw` would take to join with the next
        // line) — just open Insert on it, like `s` would.
        return begin_change_insert(engine, buf, ctx, pos);
    }
    let on_whitespace = buf
        .line(pos.line)
        .and_then(|l| l.chars().nth(pos.col))
        .is_some_and(motion::is_white);
    if on_whitespace {
        // `:h cw`'s special case only applies "when the cursor is in a
        // word" — on whitespace, `cw`/`cW` behave exactly like `dw`/`dW`
        // (trailing-whitespace run included), just entering Insert
        // afterward instead of staying in Normal mode.
        let end = operator::word_forward_end(buf, ctx, pos, count, big);
        if end > pos {
            return operator::apply_charwise(
                engine,
                buf,
                ctx,
                reg,
                pending,
                Range::new(pos, end),
                false,
                false,
                true,
            );
        }
        // The word motion didn't move at all: the whitespace run reaches
        // the very end of the buffer with no following word to land on
        // (the "end" clamp that stops `dw` from crossing a line boundary
        // turned into a no-op range) — consume straight to the buffer's
        // end instead of leaving `cw` a no-op.
        let last = buf.line_count().saturating_sub(1);
        let buf_end = Pos::new(last, buf.line_len(last));
        if buf_end > pos {
            return operator::apply_charwise(
                engine,
                buf,
                ctx,
                reg,
                pending,
                Range::new(pos, buf_end),
                false,
                false,
                true,
            );
        }
        return Vec::new();
    }
    let kw = Keyword::parse(&ctx.iskeyword);
    let Some(end) = cw_range(buf, &kw, pos, count, big) else {
        return Vec::new();
    };
    operator::apply_charwise(
        engine,
        buf,
        ctx,
        reg,
        pending,
        Range::new(pos, end),
        false,
        false,
        true,
    )
}

/// The character class at `pos`, or `0` (blank) past the end of its line —
/// a line's own newline counts as whitespace for this scan, the same as
/// Vim's rope-based one does.
fn class_at<B: TextBuffer + ?Sized>(buf: &B, kw: &Keyword, pos: Pos) -> u32 {
    buf.line(pos.line)
        .and_then(|l| l.chars().nth(pos.col))
        .map(|c| motion::utf_class(c, kw))
        .unwrap_or(0)
}

/// One character forward, crossing a line boundary — `None` only once
/// there is truly nothing left (already on the last line's own NUL
/// position).
fn step_fwd<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Option<Pos> {
    let len = buf.line_len(pos.line);
    if pos.col < len {
        return Some(Pos::new(pos.line, pos.col + 1));
    }
    if pos.line + 1 < buf.line_count() {
        return Some(Pos::new(pos.line + 1, 0));
    }
    None
}

/// `cw`/`cW`'s non-blank range: the end of the `count`-th run of the
/// cursor's own character class (word, or one punctuation class, or — for
/// `cW` — any non-blank run), skipping the blank run between each pair of
/// words for `count > 1` — deliberately not [`motion::word_end`]: that
/// motion's "already at the end of a word" rule would jump onto a
/// *following* word when the cursor sits on a short/lone punctuation run,
/// which `cw` must not do (`:h cw`). `None` when there's nothing to change
/// (shouldn't happen given [`handle_cw`]'s own non-blank guard, but kept
/// honest rather than panicking on a malformed call).
fn cw_range<B: TextBuffer + ?Sized>(
    buf: &B,
    kw: &Keyword,
    start: Pos,
    count: usize,
    big: bool,
) -> Option<Pos> {
    let mut end = start;
    for i in 0..count {
        let class = class_at(buf, kw, end);
        if class == 0 {
            break;
        }
        loop {
            let next_class = class_at(buf, kw, end);
            let same_run = if big {
                next_class != 0
            } else {
                next_class == class
            };
            if !same_run {
                break;
            }
            match step_fwd(buf, end) {
                Some(next) => end = next,
                None => break,
            }
        }
        if i + 1 < count {
            loop {
                if class_at(buf, kw, end) != 0 {
                    break;
                }
                match step_fwd(buf, end) {
                    Some(next) => end = next,
                    None => break,
                }
            }
        }
    }
    (end != start).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::EngineRegisters;
    use quadraui_text::VecBuffer;

    #[test]
    fn cc_keeps_the_first_lines_indent() {
        let mut buf = VecBuffer::from_text("  foo\nbar");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        let effects = change_lines(&mut engine, &mut buf, &ctx, &mut reg, 1, None);
        assert_eq!(buf.text(), "  \nbar");
        assert_eq!(engine.mode(), crate::engine::Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
        assert_eq!(effects[0], Effect::UndoGroupBegin);
    }

    #[test]
    fn cc_then_escape_with_nothing_typed_drops_the_kept_indent() {
        let mut buf = VecBuffer::from_text("    foo();");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        change_lines(&mut engine, &mut buf, &ctx, &mut reg, 1, None);
        assert_eq!(buf.text(), "    ");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn cc_with_count_clamps_to_the_buffers_last_line() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        change_lines(&mut engine, &mut buf, &ctx, &mut reg, 5, None);
        assert_eq!(buf.text(), "");
    }

    #[test]
    fn s_deletes_into_insert_at_the_same_column() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        substitute_char(&mut engine, &mut buf, &ctx, &mut reg, 2, None);
        assert_eq!(buf.text(), "c");
        assert_eq!(engine.mode(), crate::engine::Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn c_on_an_empty_buffer_enters_insert_without_deleting() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        let effects = change_to_eol(&mut engine, &mut buf, &ctx, &mut reg, 1, None);
        assert_eq!(buf.text(), "");
        assert_eq!(engine.mode(), crate::engine::Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert!(effects.contains(&Effect::UndoGroupBegin));
    }

    #[test]
    fn c_on_an_empty_line_between_others_enters_insert() {
        let mut buf = VecBuffer::from_text("a\n\nb");
        let ctx = HostContext::default();
        let mut reg = EngineRegisters::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(1, 0));
        let effects = change_to_eol(&mut engine, &mut buf, &ctx, &mut reg, 1, None);
        assert_eq!(buf.text(), "a\n\nb");
        assert_eq!(engine.mode(), crate::engine::Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));
        assert!(effects.contains(&Effect::UndoGroupBegin));
    }

    #[test]
    fn r_with_a_count_that_does_not_fit_is_a_no_op() {
        let mut buf = VecBuffer::from_text("abc");
        let mut engine = VimEngine::new();
        replace_chars(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            5,
            Key::Char('x'),
        );
        assert_eq!(buf.text(), "abc");
    }

    #[test]
    fn r_replaces_count_characters_and_lands_on_the_last_one() {
        let mut buf = VecBuffer::from_text("abcd");
        let mut engine = VimEngine::new();
        replace_chars(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            2,
            Key::Char('x'),
        );
        assert_eq!(buf.text(), "xxcd");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
    }

    #[test]
    fn r_enter_replaces_with_a_single_line_break() {
        let mut buf = VecBuffer::from_text("abcd");
        let mut engine = VimEngine::new();
        replace_chars(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            2,
            Key::Named(NamedKey::Enter),
        );
        assert_eq!(buf.text(), "\ncd");
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));
    }

    #[test]
    fn r_tab_with_expandtab_expands_to_the_next_tabstop_not_a_literal_tab() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext {
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        replace_chars(&mut engine, &mut buf, &ctx, 1, Key::Named(NamedKey::Tab));
        assert_eq!(buf.text(), "    b");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 3));
    }

    #[test]
    fn r_tab_without_expandtab_inserts_a_literal_tab() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext {
            expandtab: false,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        replace_chars(&mut engine, &mut buf, &ctx, 1, Key::Named(NamedKey::Tab));
        assert_eq!(buf.text(), "\tb");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }
}
