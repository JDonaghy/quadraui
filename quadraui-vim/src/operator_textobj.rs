//! `i`/`a` after a pending operator (`diw`, `daw`, `ci"`, `da(`, `dit`,
//! `yap`, `ci{`, `d2aw`, …): the key after
//! [`crate::operator::handle_operator_motion`] stores
//! [`crate::engine::VimEngine::pending_operator_textobj`] — waits for the
//! object character and feeds [`crate::textobj::select`]'s range to the
//! same two primitives every motion's range funnels through
//! ([`crate::operator::apply_charwise`]/[`crate::operator::apply_linewise`]),
//! same as [`crate::operator_change`]/[`crate::operator_case`]/
//! [`crate::operator_shift_join`] do for their own operators.
//!
//! Two shapes need their own handling rather than a plain hand-off to those
//! two primitives:
//!
//! - An empty charwise object (`ci(`/`di(` on `f()`, `dit` on `<a></a>`, …):
//!   nothing to delete or yank, but the cursor still lands between the
//!   delimiters, and `c` still opens an Insert session right there (`:h
//!   v_ib`).
//! - `c` on a linewise object (`cip`/`cap`) or on an inner bracket object
//!   whose span is exactly the lines between its delimiters (`ci{`/`ci(` on
//!   a block whose open/close lines hold nothing else): both keep the
//!   first deleted line's indent and leave a single blank line open for
//!   Insert, `cc`'s shape, rather than the plain substitution every other
//!   `c` + object gives.

use quadraui_text::{Edit, Effect, Key, Pos, Range, RegisterStore, TextBuffer};

use crate::engine::{HostContext, VimEngine};
use crate::operator::{self, Op, Pending};
use crate::operator_change;
use crate::register;
use crate::textobj::{self, TextObject};

/// The text-object key after `i`/`a` — [`VimEngine::pending_operator_textobj`]'s
/// own dispatch, mirroring [`operator::handle_operator_motion`]'s shape.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_operator_textobj<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    around: bool,
    count: usize,
    key: Key,
) -> Vec<Effect> {
    let Key::Char(obj) = key else {
        return Vec::new();
    };
    let pos = engine.primary_pos();
    let Some(object) = textobj::select(buf, ctx, pos, count, around, obj) else {
        // Vim's own bell-on-failure — read back by a macro replay to abort
        // (`crate::macros`), the same as a failing motion or search.
        engine.command_failed = true;
        // `aw`/`aW` always need a neighbouring word to pair with; when that
        // fails (the count asks for more words than exist, or the line is
        // pure whitespace), Vim aborts the operator with no edit, but the
        // cursor has already been walked to the end of the line during the
        // (abandoned) search (`to:d5aw too many`, `to:daw on only
        // whitespace line`). Every other text object (brackets, quotes,
        // tags, …) leaves the cursor untouched on failure (`to:di( count 3
        // too many`).
        if around && matches!(obj, 'w' | 'W') {
            engine.curswant = None;
            engine.set_primary_cursor(operator::clamp_cursor_col(
                buf,
                Pos::new(pos.line, usize::MAX),
            ));
        }
        return Vec::new();
    };
    if object.linewise {
        return apply_linewise_object(engine, buf, ctx, reg, pending, object);
    }
    apply_charwise_object(engine, buf, ctx, reg, pending, object, obj, around)
}

/// `i(`/`a(`/`ib`/… on a block whose inner span sits exactly on the lines
/// between its delimiters (the open delimiter ends its own line, the close
/// one starts its own) — `:h v_ib`'s special case for `c`, which keeps the
/// block's brace lines instead of joining them the way `d`/`y` (or `c` on
/// any other charwise object) would.
fn is_multiline_inner_bracket(obj: char, around: bool, range: Range) -> bool {
    !around
        && matches!(
            obj,
            '(' | ')' | 'b' | '{' | '}' | 'B' | '[' | ']' | '<' | '>'
        )
        && range.end.line > range.start.line
        && range.start.col == 0
        && range.end.col == 0
}

/// The indent [`HostContext::resolve_autoindent`] reports for `line`
/// (empty when there is no autoindent hook), read before any delete so
/// the line it describes is still intact.
fn indent_of<B: TextBuffer + ?Sized>(buf: &B, ctx: &HostContext, line: usize) -> String {
    ctx.resolve_autoindent(&buf.line(line).unwrap_or_default())
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn apply_charwise_object<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    object: TextObject,
    obj: char,
    around: bool,
) -> Vec<Effect> {
    let range = object.range;
    if range.start >= range.end {
        // `:h <`: `<`/`>`/`=` still act on the whole line the empty object
        // sits on (`>i(` on `f()`'s empty parens shifts that line) — unlike
        // every other operator here, which truly has nothing to act on.
        if pending.op.always_linewise() {
            return operator::apply_linewise(
                engine,
                buf,
                ctx,
                reg,
                pending,
                range.start.line,
                range.start.line,
            );
        }
        // Nothing to delete/yank, but the cursor still moves between the
        // delimiters (or wherever the empty object sits), and `c` still
        // opens Insert right there rather than leaving the cursor in
        // Normal mode.
        engine.curswant = None;
        if pending.op == Op::Change {
            return operator_change::begin_change_insert(engine, buf, ctx, range.start);
        }
        engine.set_primary_cursor(operator::clamp_cursor_col(buf, range.start));
        return Vec::new();
    }
    if pending.op == Op::Change && is_multiline_inner_bracket(obj, around, range) {
        let text = operator::text_in_range(buf, range);
        let indent = indent_of(buf, ctx, range.start.line);
        let mut effects = register::record_delete(reg, pending.register, &text, false, true);
        if buf.apply(Edit::delete(range)).is_ok()
            && buf
                .apply(Edit::insert(range.start, format!("{indent}\n")))
                .is_ok()
        {
            let target = Pos::new(range.start.line, indent.chars().count());
            effects.extend(operator_change::begin_change_insert(
                engine, buf, ctx, target,
            ));
        }
        return effects;
    }
    operator::apply_charwise(engine, buf, ctx, reg, pending, range, true, false, true)
}

fn apply_linewise_object<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    object: TextObject,
) -> Vec<Effect> {
    let start_line = object.range.start.line;
    let end_line = object.range.end.line;
    if pending.op != Op::Change {
        return operator::apply_linewise(engine, buf, ctx, reg, pending, start_line, end_line);
    }
    // `cip`/`cap`: like `cc`, keeps the first line's indent and leaves a
    // single blank line open for Insert instead of the plain "clear to one
    // blank line, no indent" shape a `c` + linewise motion (`cj`, `c}`, …)
    // gets in `operator::apply_linewise`.
    let text = operator::text_of_lines(buf, start_line, end_line);
    let indent = indent_of(buf, ctx, start_line);
    let mut effects = register::record_delete(reg, pending.register, &text, true, true);
    if operator_change::clear_lines_to_one(buf, start_line, end_line).is_ok() {
        if !indent.is_empty() {
            let _ = buf.apply(Edit::insert(Pos::new(start_line, 0), indent.clone()));
        }
        let target = Pos::new(start_line, indent.chars().count());
        effects.extend(operator_change::begin_change_insert(
            engine, buf, ctx, target,
        ));
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::{Effect, NamedKey, RegisterStore, VecBuffer};

    use crate::engine::{Mode, VimEngine};
    use crate::register::EngineRegisters;

    fn keys<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, input: &str) {
        for c in input.chars() {
            engine.handle_key(buf, ctx, Key::Char(c));
        }
    }

    fn get(reg: &EngineRegisters, name: char) -> Option<(String, bool)> {
        reg.get_register(name)
    }

    #[test]
    fn diw_deletes_the_word_under_the_cursor_in_one_undo_group() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('w')); // cursor onto "bar"
        let effects = {
            let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('d'));
            effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('i')));
            effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('w')));
            effects
        };
        assert_eq!(buf.text(), "foo  baz");
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupBegin)
                .count(),
            1
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupEnd)
                .count(),
            1
        );
    }

    #[test]
    fn ci_quote_replaces_the_quoted_text_in_one_undo_group_and_enters_insert() {
        let mut buf = VecBuffer::from_text(r#"say "hi" now"#);
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "f\""); // cursor onto the opening quote
        let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('c'));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('i')));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('"')));
        assert_eq!(buf.text(), r#"say "" now"#);
        assert_eq!(engine.mode(), Mode::Insert);
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupBegin)
                .count(),
            1,
            "exactly one undo group opens for the whole ci\" session: {effects:?}"
        );
        assert!(!effects.contains(&Effect::UndoGroupEnd));
        for c in "bye".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        let end_effects = engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), r#"say "bye" now"#);
        assert_eq!(engine.mode(), Mode::Normal);
        assert!(end_effects.contains(&Effect::UndoGroupEnd));
    }

    #[test]
    fn dap_is_linewise_and_fills_the_unnamed_and_numbered_registers() {
        // Drive through the public register-store entry point so `"1`/`"-`
        // behave exactly as a host using its own store would see them.
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut buf = VecBuffer::from_text("a\nb\n\nc");
        let mut reg = EngineRegisters::default();
        let mut effects = engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('d'),
            Default::default(),
        );
        effects.extend(engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('a'),
            Default::default(),
        ));
        effects.extend(engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('p'),
            Default::default(),
        ));
        assert_eq!(buf.text(), "c");
        assert_eq!(get(&reg, '"'), Some(("a\nb\n\n".to_string(), true)));
        assert_eq!(get(&reg, '1'), Some(("a\nb\n\n".to_string(), true)));
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupBegin)
                .count(),
            1
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupEnd)
                .count(),
            1
        );
    }

    #[test]
    fn d2aw_combines_the_operators_count_with_the_text_objects() {
        let mut buf = VecBuffer::from_text("one two three");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "d2aw");
        assert_eq!(buf.text(), "three");
    }

    #[test]
    fn ci_round_bracket_on_a_multiline_block_keeps_the_brace_lines() {
        let mut buf = VecBuffer::from_text("fn x() {\n    a;\n    b;\n}");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "jjci{");
        assert_eq!(buf.text(), "fn x() {\n    \n}");
        assert_eq!(engine.mode(), Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(1, 4));
    }

    #[test]
    fn ci_round_bracket_on_an_empty_block_still_opens_insert_between_the_parens() {
        let mut buf = VecBuffer::from_text("f()");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "lci(");
        assert_eq!(buf.text(), "f()");
        assert_eq!(engine.mode(), Mode::Insert);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
    }

    #[test]
    fn an_unknown_text_object_cancels_the_pending_operator() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "diz");
        assert_eq!(buf.text(), "abc");
        assert!(!engine.has_pending_normal_input());
    }
}
