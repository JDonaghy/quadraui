//! Operator-pending grammar: `[count]["x]operator[count]motion`, composing
//! `d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/`<`/`>`/`=` with the cursor motions in
//! [`crate::motion`] to produce [`Edit`]s through [`TextBuffer::apply`] —
//! plus their shortcuts (`x`/`X`/`D`/`Y`) and put (`p`/`P`/`gp`/`gP`).
//! `i`/`a` instead of a motion dispatches to [`crate::operator_textobj`],
//! which composes the same operators with [`crate::textobj`]'s ranges
//! (`diw`, `ci(`, `dap`, …). `Ctrl-A`/`Ctrl-X` is #3493.
//!
//! Vim's own motion-type rules (`:h exclusive`, `:h inclusive`,
//! `:h linewise`) decide how a motion's landing position becomes a range:
//! `w`/`b`/`h`/`l`/`0`/`^`/`|`/`(`/`)` are exclusive, `e`/`E`/`ge`/`gE`/
//! `g_`/`$`/`%`/`f`/`t` are inclusive, and `j`/`k`/`gg`/`G`/`{`/`}` (and the
//! doubled `dd`/`yy` form) are linewise. [`apply_charwise`] and
//! [`apply_linewise`] are the two primitives every motion's range funnels
//! through; [`apply_charwise`] also makes the one adjustment
//! `:h exclusive-linewise` describes on top of a plain exclusive range.
//!
//! Every motion resolves through one table ([`resolve_key`],
//! [`resolve_g_key`], [`resolve_mark`], [`find_motion`] and
//! [`crate::search::repeat_motion`]), shared with Visual mode's own
//! dispatcher: each entry names the motion's landing and natural type, and
//! [`apply_motion`] turns that into a range — by the natural type, or by
//! the one `v`/`V`/`Ctrl-V` forced onto it (`:h o_v`, [`Pending::force`]),
//! so forcing works over every motion. [`Force::Block`] reuses
//! [`crate::visual::block_operator`] over a synthetic blockwise selection.
//! A blockwise register (a `Ctrl-V` yank/delete, [`register::Shape::Block`])
//! puts back as a block through [`put_blockwise`].
//!
//! `c` (change), `g~`/`gu`/`gU`/`g?` (case) and `<`/`>`/`=` (shift/indent)
//! are later operators (`crate::operator_change`, `crate::operator_case`,
//! `crate::operator_shift_join`) that reuse this module's motion-range
//! dispatch ([`handle_operator_motion`]/[`handle_operator_g_key`]/
//! [`handle_operator_find_char`]) and its two range primitives
//! ([`apply_charwise`]/[`apply_linewise`]) rather than re-deriving a
//! motion's range themselves — each just adds an [`Op`] variant and a match
//! arm in those two primitives.

use quadraui_text::{
    Edit, EditError, Effect, FoldAction, Key, Pos, Range, RegisterStore, Selection, Selections,
    TextBuffer,
};

use crate::engine::{HostContext, Mode, VimEngine, VisualKind};
use crate::motion::{self, FindKind};
use crate::register::{self, Shape};
use crate::scroll;
use crate::visual;

/// Every charwise/linewise operator this crate implements, each combined
/// with a motion through the same dispatch ([`handle_operator_motion`] and
/// friends) and the same two range primitives ([`apply_charwise`]/
/// [`apply_linewise`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Delete,
    Yank,
    /// `c` — delete then enter Insert at the range's start
    /// (`crate::operator_change`).
    Change,
    /// `g~` — toggle case (`crate::operator_case`).
    CaseToggle,
    /// `gu` — lowercase (`crate::operator_case`).
    CaseLower,
    /// `gU` — uppercase (`crate::operator_case`).
    CaseUpper,
    /// `g?` — ROT13 (`crate::operator_case`).
    Rot13,
    /// `<` — shift left (`crate::operator_shift_join`).
    ShiftLeft,
    /// `>` — shift right (`crate::operator_shift_join`).
    ShiftRight,
    /// `=` — host-owned reindent; emits `Effect::HostCommand` and makes no
    /// buffer edit of its own (`crate::operator_shift_join`).
    HostIndent,
    /// `gq` (`keep_cursor: false`) / `gw` (`keep_cursor: true`) — reflow
    /// to `'textwidth'` (`crate::operator_format`).
    Format {
        keep_cursor: bool,
    },
    /// `zf{motion}`/`zf{text-object}` — Vim's fold-create operator
    /// (`:h zf`), parsed through the exact same motion/text-object
    /// dispatch and range primitives every other operator here uses, so
    /// `zfap` consumes the whole `ap` text object the same way `dap`
    /// does. Always linewise ([`Op::always_linewise`]) and emits
    /// [`quadraui_text::Effect::Fold`] rather than editing the buffer or
    /// touching a register (`crate::engine`'s module doc on
    /// `Effect::Fold`).
    Fold,
}

impl Op {
    fn key(self) -> char {
        match self {
            Op::Delete => 'd',
            Op::Yank => 'y',
            Op::Change => 'c',
            Op::CaseToggle => '~',
            Op::CaseLower => 'u',
            Op::CaseUpper => 'U',
            Op::Rot13 => '?',
            Op::ShiftLeft => '<',
            Op::ShiftRight => '>',
            Op::HostIndent => '=',
            Op::Format { keep_cursor: false } => 'q',
            Op::Format { keep_cursor: true } => 'w',
            // `zf` never doubles (there is no `zfzf`), so `{op}{op-key}`'s
            // doubled-form check (`c == pending.op.key()`) never fires for
            // it either.
            Op::Fold => '\0',
        }
    }

    /// Whether this operator is always linewise regardless of its motion's
    /// own type (`:h <`, `:h gq`, `:h zf`) — `<`/`>`/`=`/`gq`/`gw`/`zf`,
    /// unlike every other [`Op`], which
    /// keep their motion's natural charwise/linewise shape.
    pub(crate) fn always_linewise(self) -> bool {
        matches!(
            self,
            Op::ShiftLeft | Op::ShiftRight | Op::HostIndent | Op::Format { .. } | Op::Fold
        )
    }
}

/// A `d`/`y` waiting for its motion — [`crate::engine::Pending::Operator`]'s
/// payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pending {
    pub(crate) op: Op,
    /// The count typed before the operator (`2` in `2dw`).
    pub(crate) count: Option<usize>,
    pub(crate) register: Option<char>,
    /// `v`/`V`/`Ctrl-V` typed after the operator (`:h o_v`), overriding
    /// its motion's natural type.
    pub(crate) force: Option<Force>,
}

impl Pending {
    /// This operator with its motion type forced by `v`/`V`/`Ctrl-V`.
    pub(crate) fn forced(self, force: Force) -> Self {
        Self {
            force: Some(force),
            ..self
        }
    }
}

/// `a * b`, Vim's rule for combining an operator's own count with its
/// motion's (`2d3w` deletes 6 words) — absent counts default to `1`, not
/// `0`. Saturating: a 20-digit typed count (already saturated to
/// `usize::MAX` while it was being read a digit at a time, see
/// `VimEngine::handle_key`'s own `saturating_mul`/`saturating_add`) must
/// still combine without panicking in a debug build or wrapping in a
/// release one.
///
/// `pub(crate)`: also [`crate::engine::VimEngine::submit_search_with_registers`]'s
/// own combination of an operator's count with whatever motion count was
/// still accumulating when a host took over a `/`/`?` prompt
/// (`VimEngine::host_may_open_prompt`) instead of letting this module see
/// the keypress at all.
pub(crate) fn combine_counts(a: Option<usize>, b: Option<usize>) -> usize {
    a.unwrap_or(1).saturating_mul(b.unwrap_or(1))
}

/// Like [`combine_counts`], but `None` only when *both* counts are absent.
/// `G`/`gg`/`%` each switch between an absolute target (when a count was
/// typed) and a different, uncounted landing (last line, first line, the
/// matching bracket) when it wasn't — collapsing an absent count to Vim's
/// implicit `1` the way [`combine_counts`] does would lose that
/// distinction.
fn combined_count_opt(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    if a.is_none() && b.is_none() {
        None
    } else {
        Some(combine_counts(a, b))
    }
}

pub(crate) fn order(a: Pos, b: Pos) -> (Pos, Pos) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// One `char` past `pos` on its own line — turns a motion's *inclusive*
/// landing character (`e`, `$`, `%`, `f`/`t`, `ge`, `g_`, …) into the
/// exclusive-end [`apply_charwise`] expects.
pub(crate) fn step_right<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Pos {
    Pos::new(pos.line, (pos.col + 1).min(buf.line_len(pos.line)))
}

pub(crate) fn clamp_cursor_col<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Pos {
    let max = buf.line_len(pos.line).saturating_sub(1);
    Pos::new(pos.line, pos.col.min(max))
}

/// The text a [`Range`] spans, lines joined with `\n` (never the buffer's
/// own trailing line separator — [`TextBuffer::line`] never includes one).
pub(crate) fn text_in_range<B: TextBuffer + ?Sized>(buf: &B, range: Range) -> String {
    let Range { start, end } = range;
    if start.line == end.line {
        return buf
            .line(start.line)
            .map(|l| {
                l.chars()
                    .skip(start.col)
                    .take(end.col - start.col)
                    .collect()
            })
            .unwrap_or_default();
    }
    let mut out = String::new();
    if let Some(line) = buf.line(start.line) {
        out.extend(line.chars().skip(start.col));
    }
    out.push('\n');
    for l in (start.line + 1)..end.line {
        if let Some(line) = buf.line(l) {
            out.push_str(&line);
        }
        out.push('\n');
    }
    if let Some(line) = buf.line(end.line) {
        out.extend(line.chars().take(end.col));
    }
    out
}

/// The text of lines `start..=end`, each followed by `\n` — Vim's linewise
/// register convention (`:h linewise`), which always ends in a newline even
/// for a single line.
pub(crate) fn text_of_lines<B: TextBuffer + ?Sized>(buf: &B, start: usize, end: usize) -> String {
    let mut out = String::new();
    for l in start..=end {
        if let Some(line) = buf.line(l) {
            out.push_str(&line);
        }
        out.push('\n');
    }
    out
}

/// Deletes lines `start..=end`, merging with whatever follows `end` (or,
/// when `end` is the buffer's last line, with whatever precedes `start`
/// instead) so no extra blank line is left behind — deleting every line
/// collapses to the one empty line [`TextBuffer::line_count`] always
/// guarantees.
pub(crate) fn delete_lines<B: TextBuffer>(
    buf: &mut B,
    start: usize,
    end: usize,
) -> Result<(), EditError> {
    let last = buf.line_count().saturating_sub(1);
    let range = if end < last {
        Range::new(Pos::new(start, 0), Pos::new(end + 1, 0))
    } else if start > 0 {
        Range::new(
            Pos::new(start - 1, buf.line_len(start - 1)),
            Pos::new(end, buf.line_len(end)),
        )
    } else {
        Range::new(Pos::new(start, 0), Pos::new(end, buf.line_len(end)))
    };
    buf.apply(Edit::delete(range))
}

// ---------------------------------------------------------------------
// The two primitives every operator range funnels through.
// ---------------------------------------------------------------------

/// Applies `pending`'s operator over the charwise range `range` (its `end`
/// exclusive).
///
/// `inclusive` is whether the motion that produced `range` is naturally
/// inclusive of its last character (already folded into `range.end` by the
/// caller) — `false` for `w`/`b`/`h`/`l`/`0`/`^`/`|`/`(`/`)`, `true` for
/// everything already stepped past its landing character with
/// [`step_right`]. It only matters for the `:h exclusive-linewise`
/// adjustment below, which applies to exclusive motions alone.
///
/// `force_numbered` is `:h registers`'s special case for a handful of
/// motions (`%` among them) whose delete always shifts the numbered ring
/// even when the deleted text sits on one line — unlike every other
/// charwise motion, where that only happens once the text itself spans a
/// newline.
///
/// `op_delete_exception` opts into `:h d`'s own `op_delete()` rule (below):
/// `true` for every motion-driven operator-pending call (a bare motion, a
/// text object, `cw`'s own special case), `false` where Vim's own source
/// says this never fires — a Visual-mode delete ([`crate::visual`]'s own
/// `exit_for_operator` already dropped out of Visual by the time this runs,
/// so `pending.force` alone can't tell the two apart) and a search-operator
/// match (`dgn`, [`crate::search::apply_operator_over_gn`]'s own doc
/// comment: a match is never promoted to linewise).
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_charwise<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    range: Range,
    inclusive: bool,
    force_numbered: bool,
    op_delete_exception: bool,
) -> Vec<Effect> {
    let Range { start: lo, end: hi } = range;
    if pending.op.always_linewise() {
        // `:h <`: `<`/`>`/`=` act on every line their motion's range
        // touches, never a partial line — skip the exclusive/inclusive
        // adjustment below entirely and hand the whole span to
        // `apply_linewise` as lines. Checked ahead of the `lo >= hi`
        // bail-out below: a text object that resolves to a zero-width
        // range right at the cursor (`:h i(` on an empty `()`) still
        // names a valid line for these operators, unlike `d`/`y`/`c`,
        // which truly have nothing to act on.
        if lo > hi {
            return Vec::new();
        }
        let end_line = if hi.col == 0 && hi.line > lo.line {
            hi.line - 1
        } else {
            hi.line
        };
        return apply_linewise(engine, buf, ctx, reg, pending, lo.line, end_line);
    }
    if lo >= hi {
        // `:h cw`: `c` + an inclusive motion that selected nothing (`ce`
        // with the cursor already on a word's last character, most often
        // an empty line) still records an empty delete and opens Insert
        // right there — the only operator here that does, unlike `d`/`y`,
        // which are pure no-ops when their motion selects nothing. Reached
        // only through a motion that opts out of operator-pending's
        // usual bell-on-no-movement (`e`/`E`'s own doc comment), never a
        // motion that genuinely failed.
        if pending.op == Op::Change {
            let mut effects = register::record_delete(reg, pending.register, "", false, false);
            effects.extend(crate::operator_change::begin_change_insert(
                engine, buf, ctx, lo,
            ));
            return effects;
        }
        return Vec::new();
    }
    engine.curswant = None;
    // `:h exclusive-linewise`: an exclusive motion whose end lands exactly
    // at column 0 of a line becomes linewise when the start was at or
    // before the first non-blank of its own line, otherwise stays charwise
    // but has its end pulled back onto the previous line's last character.
    if !inclusive && hi.col == 0 && hi.line > lo.line {
        let fnb = motion::first_non_blank(buf, lo.line);
        if lo.col <= fnb.col {
            return apply_linewise(engine, buf, ctx, reg, pending, lo.line, hi.line - 1);
        }
        let prev = hi.line - 1;
        let prev_len = buf.line_len(prev);
        return apply_charwise(
            engine,
            buf,
            ctx,
            reg,
            pending,
            Range::new(lo, Pos::new(prev, prev_len)),
            true,
            force_numbered,
            op_delete_exception,
        );
    }

    // `:h d`'s own exception (`op_delete()`), on top of the generic
    // `:h exclusive-linewise` adjustment above: a delete whose motion is
    // charwise (already past that adjustment, inclusive or not), spans more
    // than one line, isn't forced (`:h o_v`), and has only blank characters
    // before its start and after its end is promoted to linewise — so
    // `d}` from a paragraph's first non-blank removes the whole paragraph,
    // including a ragged last line at the buffer's true end, instead of
    // leaving a half-deleted fragment. `y`/`c`/the case operators keep the
    // motion's own charwise shape.
    if op_delete_exception
        && pending.op == Op::Delete
        && pending.force.is_none()
        && hi.line > lo.line
    {
        let fnb = motion::first_non_blank(buf, lo.line);
        let end_blank = buf
            .line(hi.line)
            .is_none_or(|l| l.chars().skip(hi.col).all(motion::is_white));
        if lo.col <= fnb.col && end_blank {
            let end_line = if hi.col == 0 { hi.line - 1 } else { hi.line };
            return apply_linewise(engine, buf, ctx, reg, pending, lo.line, end_line);
        }
    }

    let text = text_in_range(buf, range);
    let multiline = force_numbered || text.contains('\n');
    match pending.op {
        Op::Yank => {
            let effects = register::record_yank(reg, pending.register, &text, false);
            engine.set_primary_cursor(clamp_cursor_col(buf, lo));
            effects
        }
        Op::Delete => {
            let mut effects = vec![Effect::UndoGroupBegin];
            effects.extend(register::record_delete(
                reg,
                pending.register,
                &text,
                false,
                multiline,
            ));
            if buf.apply(Edit::delete(range)).is_ok() {
                engine.set_primary_cursor(clamp_cursor_col(buf, lo));
            }
            effects.push(Effect::UndoGroupEnd);
            effects
        }
        Op::Change => {
            // No `UndoGroupBegin`/`UndoGroupEnd` pair of its own: the one
            // `begin_change_insert` opens is the group that stays open
            // until `<Esc>` — see `crate::operator_change`'s module doc.
            let mut effects =
                register::record_delete(reg, pending.register, &text, false, multiline);
            if buf.apply(Edit::delete(range)).is_ok() {
                let target = Pos::new(lo.line, lo.col.min(buf.line_len(lo.line)));
                effects.extend(crate::operator_change::begin_change_insert(
                    engine, buf, ctx, target,
                ));
            }
            effects
        }
        Op::CaseToggle | Op::CaseLower | Op::CaseUpper | Op::Rot13 => {
            crate::operator_case::apply_case_charwise(engine, buf, pending.op, range, &text)
        }
        Op::ShiftLeft | Op::ShiftRight | Op::HostIndent | Op::Format { .. } | Op::Fold => {
            unreachable!("Op::always_linewise redirects to apply_linewise before this match")
        }
    }
}

/// Applies `pending`'s operator over lines `start_line..=end_line`.
/// `start_line > end_line` is a no-op (the motion that built them failed to
/// move anywhere a linewise range could span).
pub(crate) fn apply_linewise<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    start_line: usize,
    end_line: usize,
) -> Vec<Effect> {
    if start_line > end_line {
        return Vec::new();
    }
    engine.curswant = None;
    let text = text_of_lines(buf, start_line, end_line);
    // Vim keeps the display column, not the character column, across a
    // linewise operator (`:h 'startofline'`) — same target `shift_lines`
    // uses for `<`/`>`, captured before the edit so a tab-heavy source
    // line's column still lines up on whatever line the cursor lands on.
    let target_vcol = motion::display_col(buf, ctx, engine.primary_pos());
    match pending.op {
        Op::Yank => {
            let effects = register::record_yank(reg, pending.register, &text, true);
            let line = start_line.min(buf.line_count().saturating_sub(1));
            engine.set_primary_cursor(motion::line_jump(buf, ctx, line, target_vcol));
            effects
        }
        Op::Delete => {
            let mut effects = vec![Effect::UndoGroupBegin];
            effects.extend(register::record_delete(
                reg,
                pending.register,
                &text,
                true,
                true,
            ));
            if delete_lines(buf, start_line, end_line).is_ok() {
                let line = start_line.min(buf.line_count().saturating_sub(1));
                engine.set_primary_cursor(motion::line_jump(buf, ctx, line, target_vcol));
            }
            effects.push(Effect::UndoGroupEnd);
            effects
        }
        Op::Change => {
            // Plain linewise `c` + motion (`cj`, `cG`, `c}` redirected here
            // by `:h exclusive-linewise`, …) clears the whole span down to
            // one blank line with *no* indent preserved — only the literal
            // doubled `cc`/`S` keep it (`crate::operator_change::change_lines`,
            // intercepted in `handle_operator_motion` before this is ever
            // reached for them).
            let mut effects = register::record_delete(reg, pending.register, &text, true, true);
            if crate::operator_change::clear_lines_to_one(buf, start_line, end_line).is_ok() {
                let target = Pos::new(start_line, 0);
                effects.extend(crate::operator_change::begin_change_insert(
                    engine, buf, ctx, target,
                ));
            }
            effects
        }
        Op::CaseToggle | Op::CaseLower | Op::CaseUpper | Op::Rot13 => {
            crate::operator_case::apply_case_linewise(
                engine, buf, pending.op, start_line, end_line, &text,
            )
        }
        Op::ShiftLeft | Op::ShiftRight => crate::operator_shift_join::shift_lines(
            engine,
            buf,
            ctx,
            start_line,
            end_line,
            pending.op == Op::ShiftRight,
            1,
        ),
        Op::HostIndent => crate::operator_shift_join::host_indent(start_line, end_line),
        Op::Format { keep_cursor } => crate::operator_format::format_lines(
            engine,
            buf,
            ctx,
            start_line,
            end_line,
            keep_cursor,
        ),
        // `zf{motion}`/`zf{text-object}`: a 1-line span hides nothing, so
        // Vim leaves it undefined rather than creating a fold with an
        // empty body (`:h zf`). Lands the cursor on the new fold's header,
        // same as every other linewise operator here landing at its
        // range's own start.
        Op::Fold => {
            if end_line == start_line {
                return Vec::new();
            }
            engine.set_primary_cursor(motion::first_non_blank(buf, start_line));
            vec![Effect::Fold(FoldAction::Close {
                range: Range::new(Pos::new(start_line, 0), Pos::new(end_line, 0)),
            })]
        }
    }
}

/// `dd`/`yy`: the doubled form of an operator, linewise over `count` lines
/// from the cursor. Vim aborts the whole command (touching nothing) when
/// the cursor is already on the last line and `count` asks for more lines
/// below it than exist; otherwise it clamps to however many lines remain.
/// [`scroll::fold_widen`] then grows that span to cover any closed fold
/// its first/last line sits inside (`:h fold-behavior`): `dd` on a closed
/// fold's header takes the fold's whole hidden body, not just the one
/// line the fold shows.
fn apply_doubled<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    count: usize,
) -> Vec<Effect> {
    let line = engine.primary_pos().line;
    let last = buf.line_count().saturating_sub(1);
    if count > 1 && line >= last {
        return Vec::new();
    }
    let end = (line + count.saturating_sub(1)).min(last);
    let (line, end) = scroll::fold_widen(ctx, line, end);
    apply_linewise(engine, buf, ctx, reg, pending, line, end)
}

// ---------------------------------------------------------------------
// The motion table: every Normal-mode motion's landing and natural type,
// shared by operator-pending (`d{motion}`, `dv{motion}`, …) and Visual.
// ---------------------------------------------------------------------

/// A motion's own natural type (`:h exclusive`, `:h inclusive`,
/// `:h linewise`), before `v`/`V`/`Ctrl-V` overrides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MotionKind {
    Exclusive,
    Inclusive,
    Linewise,
}

/// Which dispatcher a motion is resolved for. The two agree on every
/// motion's natural type; they differ only where Vim's own landing does:
/// an operator's `w`/`W` stops at the end of its starting line and its `l`
/// may land one past the line's last character (`:h word-motions`,
/// `:h o_v`), and an operator's `e`/`E` applies to the character under the
/// cursor instead of failing, while a cursor motion stays on a real
/// character and bells when it can't move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MotionUse {
    Operator,
    Cursor,
}

/// How a motion moves the cursor when it isn't feeding an operator — the
/// `curswant` and jump-list side effect each motion has (`:h curswant`,
/// `:h jumplist`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    /// Lands and resets `curswant`.
    Reset,
    /// Lands and keeps `curswant` (`h`/`l`).
    Keep,
    /// Lands and pins `curswant` to end-of-line (`$`).
    Eol,
    /// Lands and sets `curswant` to this display column (`|`, and `j`/`k`
    /// keeping the one they aimed for).
    Want(usize),
    /// A line jump (`G`/`gg`/`H`/`M`/`L`/`N%`) through
    /// [`VimEngine::line_jump_to`], recording a jump-list entry first when
    /// `record`.
    LineJump { want: usize, record: bool },
    /// A jump (`n`/`N`) that records a jump-list entry, then resets
    /// `curswant`.
    Jump,
}

/// One resolved motion: where it lands, its natural type, and how a cursor
/// that follows it lands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Motion {
    pub(crate) to: Pos,
    pub(crate) kind: MotionKind,
    /// `:h registers`'s special case for `%`, `(`, `)`, `` ` ``, `/`, `?`,
    /// `n`, `N`, `{` and `}`: a delete over one of these always shifts the
    /// numbered ring. This crate applies it to `%` and the searches.
    pub(crate) numbered: bool,
    pub(crate) landing: Landing,
    /// Messages the motion produced on its way (a search's wrap notice).
    pub(crate) effects: Vec<Effect>,
}

impl Motion {
    pub(crate) fn new(to: Pos, kind: MotionKind, landing: Landing) -> Self {
        Self {
            to,
            kind,
            numbered: false,
            landing,
            effects: Vec::new(),
        }
    }

    pub(crate) fn numbered(mut self) -> Self {
        self.numbered = true;
        self
    }
}

/// A motion key that names a motion only once more input arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Continuation {
    /// `f`/`F`/`t`/`T`, waiting on its target character.
    Find(FindKind),
    /// `g`, waiting on its second key.
    G,
    /// `` ` `` (`true`) or `'`, waiting on a mark name.
    Mark(bool),
    /// `/` (`true`) or `?`, waiting on a pattern.
    Search(bool),
}

/// The outcome of looking one key up in the motion table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Resolved {
    Motion(Motion),
    /// The motion names nothing to move to. [`VimEngine::command_failed`]
    /// is already set when that's Vim's bell; the effects are any messages
    /// it produced.
    Failed(Vec<Effect>),
    Wait(Continuation),
    /// Not a motion key.
    Unknown,
}

/// An operator's own count and its motion's — `[count]op[count]motion`.
/// Visual mode has only the motion's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) op: Option<usize>,
    pub(crate) motion: Option<usize>,
}

impl Counts {
    /// Both counts multiplied, absent ones as `1`.
    pub(crate) fn n(self) -> usize {
        combine_counts(self.op, self.motion)
    }

    /// Both counts multiplied, `None` when neither was typed — `G`/`gg`/
    /// `%` switch to a different landing with no count at all.
    pub(crate) fn explicit(self) -> Option<usize> {
        combined_count_opt(self.op, self.motion)
    }
}

fn bell(engine: &mut VimEngine) -> Resolved {
    engine.command_failed = true;
    Resolved::Failed(Vec::new())
}

fn found(to: Option<Pos>, engine: &mut VimEngine, kind: MotionKind, landing: Landing) -> Resolved {
    match to {
        Some(to) => Resolved::Motion(Motion::new(to, kind, landing)),
        None => bell(engine),
    }
}

/// `f`/`F`/`t`/`T` (and `;`/`,`) landing on `to`: forward kinds are
/// inclusive, backward kinds exclusive (`:h f`, `:h t`).
pub(crate) fn find_motion(to: Pos, kind: FindKind) -> Motion {
    let natural = match kind {
        FindKind::Forward | FindKind::TillForward => MotionKind::Inclusive,
        FindKind::Backward | FindKind::TillBackward => MotionKind::Exclusive,
    };
    Motion::new(to, natural, Landing::Reset)
}

/// The motion table: looks up the single-key motion `c` from the cursor.
pub(crate) fn resolve_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    c: char,
    counts: Counts,
    usage: MotionUse,
) -> Resolved {
    use MotionKind::{Exclusive, Inclusive, Linewise};
    let pos = engine.primary_pos();
    let n = counts.n();
    let for_op = usage == MotionUse::Operator;
    let motion = |to, kind, landing| Resolved::Motion(Motion::new(to, kind, landing));
    match c {
        'h' => motion(
            motion::left(buf, ctx, pos, n, "h"),
            Exclusive,
            Landing::Keep,
        ),
        'l' => {
            let to = if for_op {
                Pos::new(pos.line, (pos.col + n).min(buf.line_len(pos.line)))
            } else {
                // Visual mode's own `l` ([`MotionUse::Cursor`]'s only
                // caller) — unlike Normal mode's, which never reaches
                // here at all (its own `l` calls [`motion::right`]
                // directly) and so never gets the one-past-the-end rest
                // [`motion::right_visual`] allows.
                motion::right_visual(buf, ctx, pos, n)
            };
            motion(to, Exclusive, Landing::Keep)
        }
        'w' | 'W' => {
            let to = if for_op {
                word_forward_end(buf, ctx, pos, n, c == 'W')
            } else {
                motion::word_forward(buf, ctx, pos, n, c == 'W')
            };
            if to == pos {
                return bell(engine);
            }
            motion(to, Exclusive, Landing::Reset)
        }
        'b' | 'B' => {
            let to = motion::word_backward(buf, ctx, pos, n, c == 'B');
            if to == pos {
                return bell(engine);
            }
            motion(to, Exclusive, Landing::Reset)
        }
        'e' | 'E' => {
            // `:h WORD`: `end_word()` can fail and land on `pos` unmoved,
            // but Vim bells on that only with no operator pending
            // (`nv_wordcmd`'s `clearopbeep` runs for `OP_NOP` alone) — with
            // one, the motion is inclusive of that one character.
            let to = motion::word_end(buf, ctx, pos, n, c == 'E');
            if !for_op && to == pos {
                return bell(engine);
            }
            motion(to, Inclusive, Landing::Reset)
        }
        '0' => motion(Pos::new(pos.line, 0), Exclusive, Landing::Reset),
        '^' => motion(
            motion::first_non_blank(buf, pos.line),
            Exclusive,
            Landing::Reset,
        ),
        '$' => found(
            motion::line_end(buf, pos, n),
            engine,
            Inclusive,
            Landing::Eol,
        ),
        '|' => motion(
            motion::column(buf, ctx, pos, n),
            Exclusive,
            Landing::Want(n - 1),
        ),
        'j' | 'k' => {
            let down = c == 'j';
            // Both land on the remembered display column, so a
            // charwise-forced `dvj` keeps an in-bounds column; a cursor
            // also steps over closed folds and keeps that column.
            let want = engine.curswant(buf, ctx);
            let to = if for_op {
                motion::vertical(buf, ctx, pos, want, n, down)
            } else {
                engine.vertical_target(buf, ctx, n, down)
            };
            found(to, engine, Linewise, Landing::Want(want))
        }
        'G' => {
            // `2dG`/`d2G`/`2d2G`: both counts multiply into one absolute
            // line; with neither, the last line.
            let want = engine.curswant(buf, ctx);
            let to = motion::goto_line(buf, ctx, counts.explicit(), true, want);
            motion(
                to,
                Linewise,
                Landing::LineJump {
                    want,
                    record: false,
                },
            )
        }
        'H' | 'M' | 'L' => {
            let line = match c {
                'H' => scroll::screen_top_target(buf, ctx, engine.scroll_top, n),
                'M' => scroll::middle_visible_line(buf, ctx, engine.scroll_top),
                _ => scroll::screen_bottom_target(buf, ctx, engine.scroll_top, n),
            };
            let want = engine.curswant(buf, ctx);
            motion(
                motion::line_jump(buf, ctx, line, want),
                Linewise,
                Landing::LineJump { want, record: true },
            )
        }
        '_' | '+' | '-' => {
            // `:h _`: `[count]_` is `count - 1` lines down, unlike `+`/`-`,
            // which take `count` itself.
            let (offset, down) = match c {
                '_' => (n - 1, true),
                '+' => (n, true),
                _ => (n, false),
            };
            let to = motion::line_offset(buf, pos.line, offset, down)
                .map(|line| motion::first_non_blank(buf, line));
            found(to, engine, Linewise, Landing::Reset)
        }
        '%' => {
            // `:h N%`: with a count, a linewise jump to that percentage of
            // the buffer; with none, the charwise bracket match.
            if let Some(percent) = counts.explicit() {
                let want = engine.curswant(buf, ctx);
                let to = motion::percent_line(buf, ctx, percent, want);
                return found(
                    to,
                    engine,
                    Linewise,
                    Landing::LineJump { want, record: true },
                );
            }
            match motion::match_pair(buf, pos) {
                Some(to) => Resolved::Motion(Motion::new(to, Inclusive, Landing::Reset).numbered()),
                None => bell(engine),
            }
        }
        '(' | ')' => {
            let to = motion::sentence(buf, pos, n, c == ')');
            found(to, engine, Exclusive, Landing::Reset)
        }
        '{' | '}' => {
            // Exclusive, not linewise (`:h exclusive`): `apply_charwise`'s
            // `:h exclusive-linewise` adjustment decides whether the
            // boundary line is included. Running off the buffer's true end
            // with no further paragraph to land on lands one past the last
            // line's own last character ([`motion::paragraph`]'s own doc
            // comment) — exactly the ordinary exclusive end-of-line case
            // every other exclusive motion already produces, so an operator
            // takes that last character whole with no special-casing. A
            // plain cursor can't rest past its line's last character.
            let to = motion::paragraph(buf, pos, n, c == '}');
            let to = if for_op {
                to
            } else {
                to.map(|to| clamp_cursor_col(buf, to))
            };
            found(to, engine, Exclusive, Landing::Reset)
        }
        ';' | ',' => {
            // Repeats the last `f`/`F`/`t`/`T` without overwriting it
            // (`:h ;`).
            let Some((kind, target)) = engine.last_find else {
                return bell(engine);
            };
            let kind = if c == ',' { kind.reversed() } else { kind };
            match motion::find_char(buf, pos, kind, target, n, true) {
                Some(to) => Resolved::Motion(find_motion(to, kind)),
                None => bell(engine),
            }
        }
        'n' | 'N' => {
            let forward = (c == 'n') == engine.last_search_forward;
            crate::search::repeat_motion(engine, buf, ctx, forward, n)
        }
        'f' | 'F' | 't' | 'T' => match FindKind::from_key(c) {
            Some(kind) => Resolved::Wait(Continuation::Find(kind)),
            None => Resolved::Unknown,
        },
        'g' => Resolved::Wait(Continuation::G),
        '`' | '\'' => Resolved::Wait(Continuation::Mark(c == '`')),
        '/' | '?' => Resolved::Wait(Continuation::Search(c == '/')),
        _ => Resolved::Unknown,
    }
}

/// The motion table's `g`-prefixed half: `gg`, `ge`/`gE`, `g_`.
pub(crate) fn resolve_g_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    c: char,
    counts: Counts,
) -> Resolved {
    let pos = engine.primary_pos();
    let n = counts.n();
    match c {
        'g' => {
            let want = engine.curswant(buf, ctx);
            let to = motion::goto_line(buf, ctx, counts.explicit(), false, want);
            Resolved::Motion(Motion::new(
                to,
                MotionKind::Linewise,
                Landing::LineJump {
                    want,
                    record: false,
                },
            ))
        }
        'e' | 'E' => {
            let to = motion::word_end_backward(buf, ctx, pos, n, c == 'E');
            if to >= pos {
                return bell(engine);
            }
            Resolved::Motion(Motion::new(to, MotionKind::Inclusive, Landing::Reset))
        }
        '_' => found(
            motion::last_non_blank(buf, pos, n),
            engine,
            MotionKind::Inclusive,
            Landing::Reset,
        ),
        _ => Resolved::Unknown,
    }
}

/// The motion table's mark half: `` `{name} `` (`exact`, exclusive onto the
/// mark itself) or `'{name}` (linewise, onto its line's first non-blank).
/// A mark that names nothing, or an uppercase mark recorded in another
/// document, fails (`:h 'z`): Vim has no cross-file operator target. The
/// target is clamped into `buf`, so a stale mark past the end of a shrunk
/// buffer can't build an out-of-bounds range.
pub(crate) fn resolve_mark<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &B,
    name: char,
    exact: bool,
) -> Resolved {
    let Some((raw_target, mark_doc)) = engine.resolve_mark_with_doc(name) else {
        return bell(engine);
    };
    if name.is_ascii_uppercase() && mark_doc != engine.document_id {
        return bell(engine);
    }
    let target = engine.clamp_to_buffer(buf, raw_target);
    if exact {
        Resolved::Motion(Motion::new(target, MotionKind::Exclusive, Landing::Jump))
    } else {
        let to = motion::first_non_blank(buf, target.line);
        Resolved::Motion(Motion::new(to, MotionKind::Linewise, Landing::Jump))
    }
}

/// Applies `pending`'s operator over the motion from `from` to `m.to`: by
/// the motion's own natural type, or by the type `v`/`V`/`Ctrl-V` forced
/// onto it (`:h o_v`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_motion<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    from: Pos,
    m: Motion,
) -> Vec<Effect> {
    let Motion {
        to,
        kind,
        numbered,
        landing,
        mut effects,
    } = m;
    if landing == Landing::Jump {
        // `n`/`N` and an exact mark (`` `a ``/``'a``) set the pcmark and
        // push a jump-list entry whether or not an operator is pending
        // (`nv_next` passes `SEARCH_MARK` regardless, `nv_cursormark` calls
        // `setpcmark()` before the operator ever runs) — `:h jumplist`.
        engine.record_jump(from, to.line);
    }
    let (lo, hi) = order(from, to);
    let inclusive = Range::new(lo, step_right(buf, hi));
    let exclusive = Range::new(lo, hi);
    let applied = match (pending.force, kind) {
        (None, MotionKind::Linewise) | (Some(Force::Line), _) => {
            apply_linewise(engine, buf, ctx, reg, pending, lo.line, hi.line)
        }
        (None, MotionKind::Exclusive) => apply_charwise(
            engine, buf, ctx, reg, pending, exclusive, false, numbered, true,
        ),
        // `v` toggles an exclusive motion inclusive of its landing
        // character.
        (None, MotionKind::Inclusive) | (Some(Force::Char), MotionKind::Exclusive) => {
            apply_charwise(
                engine, buf, ctx, reg, pending, inclusive, true, numbered, true,
            )
        }
        // `v` toggles an inclusive motion exclusive, and turns a linewise
        // one into an exclusive charwise one between its own raw
        // endpoints, not expanded to whole lines.
        (Some(Force::Char), MotionKind::Inclusive | MotionKind::Linewise) => apply_charwise(
            engine, buf, ctx, reg, pending, exclusive, false, numbered, true,
        ),
        (Some(Force::Block), _) => {
            // The same state a real `Ctrl-V{motion}` selection would have,
            // handed to `block_operator` without recording it as the last
            // Visual selection — the user never made one, so `gv` and
            // `'<`/`'>` stay as they were.
            engine.curswant = (landing == Landing::Eol).then_some(motion::CURSWANT_EOL);
            engine.selections = Selections::single(Selection::new(from, to));
            engine.mode = Mode::Visual(VisualKind::Block);
            visual::block_operator(engine, buf, ctx, reg, pending.op, pending.register, false)
        }
    };
    effects.extend(applied);
    effects
}

// ---------------------------------------------------------------------
// Operator-pending dispatch over the motion table.
// ---------------------------------------------------------------------

/// What every operator continuation does with one [`Resolved`] entry:
/// applies a motion, reports a failure, waits on the motion's next key, or
/// — for a key that isn't a motion — swallows the argument it would have
/// read, if it reads one, rather than cancel after just this key (`` d`a ``
/// must not leave `a` to run as "insert after").
#[allow(clippy::too_many_arguments)]
fn dispatch_resolved<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    from: Pos,
    counts: Counts,
    c: char,
    resolved: Resolved,
) -> Vec<Effect> {
    match resolved {
        Resolved::Motion(m) => apply_motion(engine, buf, ctx, reg, pending, from, m),
        Resolved::Failed(effects) => effects,
        Resolved::Wait(Continuation::Find(kind)) => {
            engine.pending_find_operator = Some((pending, kind, counts.n()));
            Vec::new()
        }
        Resolved::Wait(Continuation::G) => {
            engine.pending_g_operator = Some((pending, counts.motion));
            Vec::new()
        }
        Resolved::Wait(Continuation::Mark(exact)) => {
            engine.pending_mark_operator = Some((pending, exact));
            Vec::new()
        }
        Resolved::Wait(Continuation::Search(forward)) => {
            engine.pending_search = Some(crate::search::PendingSearch::for_operator(
                forward,
                pending,
                counts.n(),
            ));
            Vec::new()
        }
        Resolved::Unknown => {
            if crate::engine::is_argument_shaped_key(c) {
                engine.request_argument_swallow();
            }
            Vec::new()
        }
    }
}

/// The key after a pending operator —
/// [`crate::engine::VimEngine::handle_normal_key`]'s dispatch once
/// [`crate::engine::Pending::Operator`] is waiting.
pub(crate) fn handle_operator_motion<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    key: Key,
) -> Vec<Effect> {
    // Take the count before the early return below: `<Esc>` cancels an
    // operator and its typed count together (`:h Esc` via `d2<Esc>x` ==
    // `x`, not `2x`), so a non-`Char` key (including `Escape`) must still
    // clear `pending_count` rather than leave it for the next command.
    let motion_count = engine.pending_count.take();
    let Key::Char(c) = key else {
        return Vec::new();
    };
    let counts = Counts {
        op: pending.count,
        motion: motion_count,
    };
    let count = counts.n();

    if pending.force.is_none() && c == pending.op.key() {
        // `cc` (unlike every other doubled operator here) keeps its first
        // line's indent — `crate::operator_change::change_lines` owns that,
        // not the generic `apply_doubled` + `apply_linewise::Op::Change`
        // path (which plain linewise `c` + motion, e.g. `cj`/`c}`, still
        // goes through and does *not* keep the indent).
        return if pending.op == Op::Change {
            crate::operator_change::change_lines(engine, buf, ctx, reg, count, pending.register)
        } else {
            apply_doubled(engine, buf, ctx, reg, pending, count)
        };
    }

    // `:h cw`: a change starting on a non-blank acts like `ce`, not `de` —
    // intercepted ahead of the motion table's own `w`/`W`, which is
    // `dw`/`yw`'s shape.
    if pending.op == Op::Change && pending.force.is_none() && matches!(c, 'w' | 'W') {
        return crate::operator_change::handle_cw(engine, buf, ctx, reg, pending, count, c == 'W');
    }

    if matches!(c, 'i' | 'a') {
        engine.pending_operator_textobj = Some((pending, c == 'a', count));
        return Vec::new();
    }

    let from = engine.primary_pos();
    let resolved = resolve_key(engine, buf, ctx, c, counts, MotionUse::Operator);
    dispatch_resolved(engine, buf, ctx, reg, pending, from, counts, c, resolved)
}

/// `w`/`W`'s own range for an operator starting at `pos` — the *last*
/// word-step of a multi-count motion stops at the end of the line it
/// started on instead of crossing into the next one (`:h word-motions`),
/// unlike plain motion `w`/[`motion::word_forward`] (which always
/// crosses) — [`motion::fwd_word`]'s own `eol` flag, called directly.
/// Exposed for [`crate::operator_change::handle_cw`]'s own "on whitespace"
/// branch, which needs this exact range before deciding whether `cw`
/// should fall back to consuming straight to the buffer's end instead.
pub(crate) fn word_forward_end<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
    count: usize,
    big: bool,
) -> Pos {
    let mut end = {
        let t = motion::Text::new(buf);
        let kw = motion::Keyword::parse(&ctx.iskeyword);
        let start = t.clamp(pos);
        motion::fwd_word(&t, &kw, start, count.max(1), big, true).0
    };
    // A landing at column 0 of a later line crossed a line boundary the
    // `eol` flag should have stopped at — pull it back to just past the
    // last character of the line the final step started from, unless that
    // line was empty: crossing an empty line's newline (joining it with
    // whatever follows) is the word motion actually landing on it as a
    // word of its own, not an overrun to clamp.
    if end.line > pos.line && end.col == 0 {
        let prev = end.line - 1;
        let prev_len = buf.line_len(prev);
        if prev_len > 0 {
            end = Pos::new(prev, prev_len);
        }
    }
    end
}

/// The key after an operator + `g` — `dgg`, `dge`/`dgE`, `dg_`, `dgn`/`dgN`
/// and the alternate doubled spelling `g~g~`/`gugu`/…. `count` is whatever
/// was typed between the operator and `g`.
pub(crate) fn handle_operator_g_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    count: Option<usize>,
    key: Key,
) -> Vec<Effect> {
    let Key::Char(c) = key else {
        return Vec::new();
    };
    let counts = Counts {
        op: pending.count,
        motion: count,
    };
    // `g~g~`/`gugu`/`gUgU`/`g?g?` (`:h g~~`): the same doubled form as
    // `g~~`, reached through the `g` prefix again.
    if c == pending.op.key() {
        return apply_doubled(engine, buf, ctx, reg, pending, counts.n());
    }
    // `dgn`/`cgn`/`ygn`/`dgN`/… (`:h gn`): the next/previous search match
    // as a text object, not a motion.
    if matches!(c, 'n' | 'N') {
        let forward = (c == 'n') == engine.last_search_forward;
        return crate::search::apply_operator_over_gn(
            engine,
            buf,
            ctx,
            reg,
            pending,
            forward,
            counts.n(),
        );
    }
    let from = engine.primary_pos();
    let resolved = resolve_g_key(engine, buf, ctx, c, counts);
    dispatch_resolved(engine, buf, ctx, reg, pending, from, counts, c, resolved)
}

/// The character after an operator + `f`/`F`/`t`/`T` — `df{char}`,
/// `dvf{char}`, …. `count` already combines the operator's own count with
/// whatever was typed before the find key.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_operator_find_char<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    kind: FindKind,
    count: usize,
    key: Key,
) -> Vec<Effect> {
    let Key::Char(target) = key else {
        return Vec::new();
    };
    let pos = engine.primary_pos();
    let Some(to) = motion::find_char(buf, pos, kind, target, count, false) else {
        return Vec::new();
    };
    engine.last_find = Some((kind, target));
    apply_motion(engine, buf, ctx, reg, pending, pos, find_motion(to, kind))
}

/// The character after an operator + `` ` ``/`'` — `` d`a ``, `d'a`,
/// `dv'a`, … ([`resolve_mark`]).
pub(crate) fn handle_operator_mark<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: Pending,
    exact: bool,
    key: Key,
) -> Vec<Effect> {
    let Key::Char(name) = key else {
        engine.command_failed = true;
        return Vec::new();
    };
    let from = engine.primary_pos();
    match resolve_mark(engine, buf, name, exact) {
        Resolved::Motion(m) => apply_motion(engine, buf, ctx, reg, pending, from, m),
        Resolved::Failed(effects) => effects,
        Resolved::Wait(_) | Resolved::Unknown => Vec::new(),
    }
}

/// `v`/`V`/`Ctrl-V` typed right after a pending operator, overriding
/// whatever type the motion that follows would otherwise have
/// (`:h o_v`) — carried on [`Pending::force`] through every continuation
/// the motion table has, so it applies over every motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Force {
    /// `v` — charwise: toggles inclusive/exclusive on an already-charwise
    /// motion, or reinterprets a linewise motion's own raw landing
    /// position as an exclusive charwise one, without expanding to whole
    /// lines.
    Char,
    /// `V` — linewise, over every line the motion's own landing touches.
    Line,
    /// `Ctrl-V` — blockwise, the rectangle `pos` and the motion's own
    /// landing corner.
    Block,
}

// ---------------------------------------------------------------------
// Shortcuts: `x`, `X`, `D`, `Y`.
// ---------------------------------------------------------------------

/// `x`: deletes up to `count` characters forward, clamped to the current
/// line, into the unnamed/small-delete registers (or `register`, if named).
pub(crate) fn delete_char_forward<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let end_col = (pos.col + count).min(buf.line_len(pos.line));
    if end_col <= pos.col {
        return Vec::new();
    }
    engine.curswant = None;
    let range = Range::new(pos, Pos::new(pos.line, end_col));
    let text = text_in_range(buf, range);
    let mut effects = vec![Effect::UndoGroupBegin];
    effects.extend(register::record_delete(reg, register, &text, false, false));
    if buf.apply(Edit::delete(range)).is_ok() {
        let max = buf.line_len(pos.line).saturating_sub(1);
        engine.set_primary_cursor(Pos::new(pos.line, pos.col.min(max)));
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `X`: deletes up to `count` characters backward, clamped to the current
/// line.
pub(crate) fn delete_char_backward<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let start_col = pos.col.saturating_sub(count);
    if start_col >= pos.col {
        return Vec::new();
    }
    engine.curswant = None;
    let range = Range::new(Pos::new(pos.line, start_col), pos);
    let text = text_in_range(buf, range);
    let mut effects = vec![Effect::UndoGroupBegin];
    effects.extend(register::record_delete(reg, register, &text, false, false));
    if buf.apply(Edit::delete(range)).is_ok() {
        engine.set_primary_cursor(Pos::new(pos.line, start_col));
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `D`: deletes from the cursor through the end of the `count`-th line
/// below it (`:h D`) — `d$` when `count` is `1`.
pub(crate) fn delete_to_eol<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let last = buf.line_count().saturating_sub(1);
    let target_line = (pos.line + count.saturating_sub(1)).min(last);
    let end = Pos::new(target_line, buf.line_len(target_line));
    if pos >= end {
        return Vec::new();
    }
    engine.curswant = None;
    let range = Range::new(pos, end);
    let text = text_in_range(buf, range);
    let multiline = text.contains('\n');
    let mut effects = vec![Effect::UndoGroupBegin];
    effects.extend(register::record_delete(
        reg, register, &text, false, multiline,
    ));
    if buf.apply(Edit::delete(range)).is_ok() {
        engine.set_primary_cursor(clamp_cursor_col(buf, pos));
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `Y`: yanks the current line plus `count - 1` more below it — `yy` when
/// `count` is `1`.
pub(crate) fn yank_current_lines<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    reg: &mut R,
    count: usize,
    register: Option<char>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    engine.curswant = None;
    let last = buf.line_count().saturating_sub(1);
    let end = (pos.line + count.saturating_sub(1)).min(last);
    let text = text_of_lines(buf, pos.line, end);
    let effects = register::record_yank(reg, register, &text, true);
    let max_col = buf.line_len(pos.line).saturating_sub(1);
    engine.set_primary_cursor(Pos::new(pos.line, pos.col.min(max_col)));
    effects
}

// ---------------------------------------------------------------------
// Put: `p`, `P`, `gp`, `gP`.
// ---------------------------------------------------------------------

/// Whether a put lands its text after or before the cursor (`p`/`gp` vs
/// `P`/`gP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PutSide {
    After,
    Before,
}

/// One char past the end of `text` (which may contain `\n`) once inserted
/// at `at` — where typing `text` would leave the cursor.
pub(crate) fn end_of_insert(at: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(idx) => {
            let lines_crossed = text[..idx].matches('\n').count() + 1;
            let last_line_len = text[idx + 1..].chars().count();
            Pos::new(at.line + lines_crossed, last_line_len)
        }
        None => Pos::new(at.line, at.col + text.chars().count()),
    }
}

/// Upper bound, in bytes, on the text one `put` may generate (its
/// register's own content repeated `count` times) — a huge typed count
/// (`yl99999999999p`) otherwise multiplies into an allocation this process
/// has no hope of completing: it either aborts on allocation failure or
/// (`put_blockwise`'s per-row loop) spins appending to a string for an
/// effectively unbounded time instead of ever finishing. This is this
/// crate's own backstop against that, reported back as a message rather
/// than silently clamping the count or letting the process die.
const MAX_PUT_LEN: usize = 100_000_000;

/// Whether pasting `text` `count` times would stay within [`MAX_PUT_LEN`] —
/// `saturating_mul` so an already-huge `count` (already saturated while it
/// was typed a digit at a time) compares cleanly instead of overflowing.
fn put_fits(text: &str, count: usize) -> bool {
    text.len().saturating_mul(count.max(1)) <= MAX_PUT_LEN
}

/// `p`/`P`/`gp`/`gP`: pastes `register`'s content (or the unnamed register)
/// `count` times, before or after the cursor per `side`; `leave_after`
/// lands the cursor just past the pasted text (`gp`/`gP`) instead of on it
/// (`p`/`P`).
pub(crate) fn put<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    reg: &mut R,
    count: usize,
    register: Option<char>,
    side: PutSide,
    leave_after: bool,
) -> Vec<Effect> {
    let name = register.unwrap_or(crate::register::UNNAMED);
    let Some((text, shape)) = crate::register::read_shaped(reg, name, &engine.last_inserted_text)
    else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    if !put_fits(&text, count) {
        return vec![Effect::Message(format!(
            "paste of {count} repeats would exceed the {MAX_PUT_LEN}-byte put limit; cancelled"
        ))];
    }
    engine.curswant = None;
    let pos = engine.primary_pos();
    let mut effects = vec![Effect::UndoGroupBegin];
    match shape {
        Shape::Line => put_linewise(engine, buf, &text, count, pos, side, leave_after),
        Shape::Char => put_charwise(engine, buf, &text, count, pos, side, leave_after),
        Shape::Block => {
            let col = match side {
                PutSide::Before => pos.col,
                PutSide::After if buf.line_len(pos.line) == 0 => pos.col,
                PutSide::After => pos.col + 1,
            };
            put_blockwise(
                engine,
                buf,
                &text,
                count,
                Pos::new(pos.line, col),
                leave_after,
            );
        }
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// `[p`/`[P`/`]p`/`]P`: like [`put`]'s `P`/`p`, but (only for a linewise
/// register — `:h ]p`'s own "Like ["p"], but adjust the indent to the
/// current line") reindents every pasted line by the delta between the
/// current line's own indent and the register's first line's, so the
/// pasted block picks up the destination's indentation instead of
/// carrying its source's. A non-linewise register has no indent of its
/// own to adjust from, so it pastes unchanged, same as plain `p`/`P`.
pub(crate) fn put_indent_adjusted<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    count: usize,
    register: Option<char>,
    side: PutSide,
) -> Vec<Effect> {
    let name = register.unwrap_or(crate::register::UNNAMED);
    let Some((text, shape)) = crate::register::read_shaped(reg, name, &engine.last_inserted_text)
    else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    if shape != Shape::Line {
        return put(engine, buf, reg, count, register, side, false);
    }
    if !put_fits(&text, count) {
        return vec![Effect::Message(format!(
            "paste of {count} repeats would exceed the {MAX_PUT_LEN}-byte put limit; cancelled"
        ))];
    }
    let ts = ctx.tabstop.max(1);
    let pos = engine.primary_pos();
    let (dest_cols, _) = crate::operator_shift_join::leading_indent(buf, pos.line, ts);
    let adjusted = reindent_block(&text, ts, ctx.expandtab, dest_cols);
    engine.curswant = None;
    let mut effects = vec![Effect::UndoGroupBegin];
    put_linewise(engine, buf, &adjusted, count, pos, side, false);
    effects.push(Effect::UndoGroupEnd);
    effects
}

/// Reindents every line of a linewise register's `text` (`\n`-terminated)
/// by the delta between `dest_cols` and its own first line's indent,
/// clamped at 0 so a destination shallower than the source never goes
/// negative — the shape [`put_indent_adjusted`] hands to [`put_linewise`].
fn reindent_block(text: &str, ts: usize, expand: bool, dest_cols: usize) -> String {
    let (src_cols, _) =
        crate::operator_shift_join::leading_indent_of(text.lines().next().unwrap_or(""), ts);
    let delta = dest_cols as isize - src_cols as isize;
    let mut out = String::new();
    for line in text.lines() {
        let (cols, chars) = crate::operator_shift_join::leading_indent_of(line, ts);
        let new_cols = (cols as isize + delta).max(0) as usize;
        out.push_str(&crate::operator_shift_join::build_indent(
            new_cols, ts, expand,
        ));
        out.extend(line.chars().skip(chars));
        out.push('\n');
    }
    out
}

fn put_charwise<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    text: &str,
    count: usize,
    pos: Pos,
    side: PutSide,
    leave_after: bool,
) {
    let repeated = text.repeat(count.max(1));
    let at = match side {
        PutSide::Before => pos,
        PutSide::After if buf.line_len(pos.line) == 0 => pos,
        PutSide::After => Pos::new(pos.line, pos.col + 1),
    };
    if buf.apply(Edit::insert(at, repeated.clone())).is_err() {
        return;
    }
    let end = end_of_insert(at, &repeated);
    let landing = if leave_after {
        end
    } else if repeated.contains('\n') {
        // A charwise register can still hold an embedded newline (a
        // Visual charwise yank spanning more than one line, `:h v_y`) —
        // unlike a plain single-line charwise paste, which lands on its
        // own last character, this one lands right back on `at`, Vim's
        // own (if unintuitive) rule for this shape.
        at
    } else {
        Pos::new(end.line, end.col.saturating_sub(1))
    };
    engine.set_primary_cursor(landing);
}

/// Puts a blockwise register's `text` (`:h blockwise-register`) with its
/// top-left corner at `at`: row `i` of the block (`count` times over, side
/// by side) goes into line `at.line + i` at column `at.col`, appending new
/// lines past the buffer's end. A row that would land past its line's end
/// is padded with spaces up to `at.col` first; a row with text after it is
/// padded with trailing spaces to the block's width, so the text after it
/// stays aligned (`:h p`'s blockwise case, Vim's `do_put`). Columns count
/// chars, the same as every other block column in this crate.
///
/// The cursor lands on the block's top-left corner, or (`leave_after`,
/// `gp`/`gP`) just past the last row's pasted text.
pub(crate) fn put_blockwise<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    text: &str,
    count: usize,
    at: Pos,
    leave_after: bool,
) {
    let count = count.max(1);
    let rows: Vec<&str> = text.split('\n').collect();
    let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
    let mut end = at;
    for (i, row) in rows.iter().enumerate() {
        let line = at.line + i;
        while line >= buf.line_count() {
            let last = buf.line_count().saturating_sub(1);
            let eol = Pos::new(last, buf.line_len(last));
            if buf.apply(Edit::insert(eol, "\n".to_string())).is_err() {
                return;
            }
        }
        let line_len = buf.line_len(line);
        // At or past the line's end there's nothing to keep aligned, so no
        // trailing padding after the last copy.
        let shortline = line_len <= at.col;
        let row_len = row.chars().count();
        let mut inserted = String::new();
        if line_len < at.col {
            inserted.extend(std::iter::repeat_n(' ', at.col - line_len));
        }
        for k in 0..count {
            inserted.push_str(row);
            if k + 1 < count || !shortline {
                inserted.extend(std::iter::repeat_n(' ', width - row_len));
            }
        }
        let insert_at = Pos::new(line, at.col.min(line_len));
        let inserted_len = inserted.chars().count();
        if buf.apply(Edit::insert(insert_at, inserted)).is_err() {
            return;
        }
        end = Pos::new(line, insert_at.col + inserted_len);
    }
    let landing = if leave_after {
        end
    } else {
        clamp_cursor_col(buf, at)
    };
    engine.set_primary_cursor(landing);
}

fn put_linewise<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    text: &str,
    count: usize,
    pos: Pos,
    side: PutSide,
    leave_after: bool,
) {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let repeated_body = std::iter::repeat_n(body, count.max(1))
        .collect::<Vec<_>>()
        .join("\n");
    let repeated = format!("{repeated_body}\n");
    let inserted_lines = repeated.matches('\n').count();
    let last = buf.line_count().saturating_sub(1);

    let first_pasted_line = match side {
        PutSide::Before => pos.line,
        PutSide::After => pos.line + 1,
    };

    if side == PutSide::After && pos.line == last {
        // No line "after" the last one to insert at the start of — append
        // after its content instead, supplying the leading newline the
        // register's own trailing one would otherwise turn into a blank
        // line at the end.
        let at = Pos::new(pos.line, buf.line_len(pos.line));
        if buf
            .apply(Edit::insert(at, format!("\n{repeated_body}")))
            .is_err()
        {
            return;
        }
    } else if buf
        .apply(Edit::insert(Pos::new(first_pasted_line, 0), repeated))
        .is_err()
    {
        return;
    }

    if leave_after {
        let landing_line =
            (first_pasted_line + inserted_lines).min(buf.line_count().saturating_sub(1));
        engine.set_primary_cursor(Pos::new(landing_line, 0));
    } else {
        let landing_line = first_pasted_line.min(buf.line_count().saturating_sub(1));
        engine.set_primary_cursor(motion::first_non_blank(buf, landing_line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::{Modifiers, VecBuffer};

    fn ctrl_mods() -> Modifiers {
        Modifiers::CTRL
    }

    #[test]
    fn backtick_mark_motion_is_exclusive_charwise() {
        let mut buf = VecBuffer::from_text("abc def");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 4));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.set_primary_cursor(Pos::new(0, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(buf.text(), "def");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn apostrophe_mark_motion_is_linewise() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(2, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.set_primary_cursor(Pos::new(0, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('\''));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(buf.text(), "d");
    }

    #[test]
    fn a_mark_that_names_nothing_cancels_the_operator() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        assert_eq!(buf.text(), "abc");
        assert!(engine.command_failed);
    }

    #[test]
    fn a_global_mark_set_in_another_document_cancels_the_operator() {
        // `mA` in doc-1, then switch to doc-2 and try `d'A`/`` d`A ``:
        // Vim has no cross-file operator target, so this must cancel
        // rather than delete doc-2's own unrelated text or clobber the
        // register with it (`:h 'z`, same guard as `jump_to_mark`).
        let mut buf1 = VecBuffer::from_text("abc\ndef");
        let mut buf2 = VecBuffer::from_text("xyz\n0123456789");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf1, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf1, &ctx, Key::Char('A'));

        engine.set_document_id(Some("doc-2".to_string()));
        engine.set_primary_cursor(Pos::new(1, 3));
        engine.handle_key(&mut buf2, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('\''));
        engine.handle_key(&mut buf2, &ctx, Key::Char('A'));
        assert_eq!(buf2.text(), "xyz\n0123456789");
        assert!(engine.command_failed);
        assert_eq!(engine.register('"'), None);

        engine.command_failed = false;
        engine.handle_key(&mut buf2, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('`'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('A'));
        assert_eq!(buf2.text(), "xyz\n0123456789");
        assert!(engine.command_failed);
        assert_eq!(engine.register('"'), None);
    }

    #[test]
    fn a_global_mark_past_the_buffers_end_clamps_instead_of_failing() {
        // A lowercase mark set further down the buffer than it currently
        // extends (the lines below it were since deleted): the operator
        // clamps the target into the buffer's own bounds rather than
        // building a range `apply` rejects as out of bounds.
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(2, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        // Shrink the buffer out from under the mark.
        buf.apply(Edit::delete(Range::new(Pos::new(1, 0), Pos::new(2, 1))))
            .unwrap();
        assert_eq!(buf.text(), "a\n");
        engine.set_primary_cursor(Pos::new(0, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('\''));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(buf.text(), "");
        assert!(!engine.command_failed);
    }

    #[test]
    fn semicolon_repeats_the_last_find_as_an_operator_motion() {
        let mut buf = VecBuffer::from_text("a,b,c,d");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        engine.handle_key(&mut buf, &ctx, Key::Char(','));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char(';'));
        assert_eq!(buf.text(), "a,c,d");
    }

    #[test]
    fn comma_repeats_the_last_find_reversed_as_an_operator_motion() {
        let mut buf = VecBuffer::from_text("a,b,c,d");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        engine.handle_key(&mut buf, &ctx, Key::Char(','));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char(','));
        assert_eq!(buf.text(), "a,c,d");
    }

    #[test]
    fn v_forces_a_linewise_j_motion_charwise() {
        let mut buf = VecBuffer::from_text("abc\ndef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 1));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('v'));
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(buf.text(), "aef");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
    }

    #[test]
    fn v_forces_a_j_motion_onto_a_shorter_target_line_clamped() {
        // `dvj` from column 5 of `"abcdef"` onto `"ab"` (only 2 columns):
        // the landing column clamps to the target line's last character
        // instead of building an out-of-bounds range.
        let mut buf = VecBuffer::from_text("abcdef\nab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 5));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('v'));
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(buf.text(), "abcdeb");
        assert!(!engine.command_failed);
    }

    #[test]
    fn capital_v_forces_a_charwise_w_motion_linewise() {
        let mut buf = VecBuffer::from_text("abc def\nghi");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('V'));
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert_eq!(buf.text(), "ghi");
    }

    #[test]
    fn ctrl_v_forces_a_j_motion_blockwise() {
        let mut buf = VecBuffer::from_text("abcde\nfghij");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 1));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), ctrl_mods());
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(buf.text(), "acde\nfhij");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
        assert_eq!(engine.mode(), crate::engine::Mode::Normal);
    }

    #[test]
    fn d_underscore_is_linewise_count_minus_one() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('_'));
        assert_eq!(buf.text(), "c\nd");
    }

    #[test]
    fn d_minus_is_linewise_upward() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(2, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('-'));
        assert_eq!(buf.text(), "a\nd");
    }

    #[test]
    fn d_plus_is_linewise_downward() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('+'));
        assert_eq!(buf.text(), "c\nd");
    }

    #[test]
    fn d_capital_m_is_linewise_to_the_middle_visible_line() {
        let lines: Vec<String> = (1..=60).map(|n| format!("L{n}")).collect();
        let mut buf = VecBuffer::from_text(&lines.join("\n"));
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('M'));
        assert_eq!(buf.text().lines().next(), Some("L12"));
    }

    #[derive(Default)]
    struct SpyStore {
        inner: register::EngineRegisters,
    }

    impl RegisterStore for SpyStore {
        fn get_register(&self, name: char) -> Option<(String, bool)> {
            self.inner.get_register(name)
        }
        fn set_register(&mut self, name: char, text: String, linewise: bool) {
            self.inner.set_register(name, text, linewise);
        }
    }

    /// A `TextBuffer` that records every `apply` call, wrapping the
    /// reference [`VecBuffer`] — proves an operator wraps its edits in one
    /// undo group (the acceptance unit test named in the issue), and that
    /// each `Edit` it issues is well-formed.
    #[derive(Default)]
    struct RecordingBuffer {
        inner: VecBuffer,
        applied: Vec<Edit>,
    }

    impl TextBuffer for RecordingBuffer {
        fn line_count(&self) -> usize {
            self.inner.line_count()
        }
        fn line(&self, index: usize) -> Option<std::borrow::Cow<'_, str>> {
            self.inner.line(index)
        }
        fn apply(&mut self, edit: Edit) -> Result<(), quadraui_text::EditError> {
            self.applied.push(edit.clone());
            self.inner.apply(edit)
        }
    }

    fn pending(op: Op) -> Pending {
        Pending {
            op,
            count: None,
            register: None,
            force: None,
        }
    }

    /// `dd` lands the cursor on the display column the deleted line's
    /// cursor was sitting on, not its raw character column — a tab on
    /// the deleted line and none on the line it lands on makes the two
    /// diverge (`:h 'startofline'`, off by Neovim's default).
    #[test]
    fn dd_keeps_the_display_column_not_the_character_column() {
        let mut buf = RecordingBuffer {
            inner: VecBuffer::from_text("\tabc\nabcdefghijkl"),
            applied: Vec::new(),
        };
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        // Char col 3 ('c'), display col 10 (one tab to col 8, plus "ab").
        engine.set_primary_cursor(Pos::new(0, 3));
        apply_doubled(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            pending(Op::Delete),
            1,
        );
        assert_eq!(buf.inner.text(), "abcdefghijkl");
        // Display col 10 on the remaining line, tab-free, is char col 10.
        assert_eq!(engine.primary_pos(), Pos::new(0, 10));
    }

    #[test]
    fn dw_deletes_one_word() {
        let mut buf = RecordingBuffer {
            inner: VecBuffer::from_text("foo bar"),
            applied: Vec::new(),
        };
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        let effects = handle_operator_motion(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            pending(Op::Delete),
            Key::Char('w'),
        );
        assert_eq!(buf.inner.text(), "bar");
        assert_eq!(effects[0], Effect::UndoGroupBegin);
        assert_eq!(*effects.last().unwrap(), Effect::UndoGroupEnd);
        // One undo group — not one per internal edit.
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupBegin)
                .count(),
            1
        );
        // One `Delete` edit for "foo " — an operator applies its motion's
        // range as a single edit, not one per character or word.
        assert_eq!(
            buf.applied,
            vec![Edit::delete(Range::new(Pos::new(0, 0), Pos::new(0, 4)))]
        );
    }

    #[test]
    fn c_brace_on_the_last_paragraph_takes_the_final_character() {
        // The buffer's one paragraph has no trailing blank line to close
        // it: `}` must still land past "c" so the whole line is taken,
        // not just up to it.
        let mut buf = RecordingBuffer {
            inner: VecBuffer::from_text("abc"),
            applied: Vec::new(),
        };
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(0, 0));
        handle_operator_motion(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            pending(Op::Change),
            Key::Char('}'),
        );
        assert_eq!(buf.inner.text(), "");
    }

    #[test]
    fn de_on_the_buffers_last_character_still_deletes_it() {
        // `:h WORD`: `end_word()` FAILs with the cursor already on the
        // buffer's last character, but Vim's bell-on-failure only fires
        // with no operator pending — `de` still deletes that one
        // character instead of aborting, matching Neovim.
        let mut buf = RecordingBuffer {
            inner: VecBuffer::from_text("foo"),
            applied: Vec::new(),
        };
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(0, 2));
        let effects = handle_operator_motion(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            pending(Op::Delete),
            Key::Char('e'),
        );
        assert_eq!(buf.inner.text(), "fo");
        assert!(!engine.command_failed);
        assert!(!effects.is_empty());
    }

    #[test]
    fn yy_then_p_round_trips_through_the_register_store() {
        let mut buf = VecBuffer::from_text("a\nb");
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        apply_doubled(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            pending(Op::Yank),
            1,
        );
        assert_eq!(reg.get_register('"'), Some(("a\n".to_string(), true)));
        put(
            &mut engine,
            &mut buf,
            &mut reg,
            1,
            None,
            PutSide::After,
            false,
        );
        assert_eq!(buf.text(), "a\na\nb");
    }

    /// A stateful [`HostHooks`] impl reporting a single, fixed fold —
    /// the kind of per-call-site state (a view's own fold list) a bare
    /// `fn` pointer has no way to capture.
    #[derive(Debug)]
    struct FixedFold(Range);

    impl crate::engine::HostHooks for FixedFold {
        fn fold_query(&self, pos: Pos) -> Option<Range> {
            (pos.line >= self.0.start.line && pos.line <= self.0.end.line).then_some(self.0)
        }
    }

    #[test]
    fn dd_on_a_closed_fold_from_a_stateful_host_deletes_every_line() {
        let fold = Range::new(Pos::new(1, 0), Pos::new(3, 0));
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedFold(fold))),
            ..HostContext::default()
        };
        let mut buf = VecBuffer::from_text("one\ntwo\nthree\nfour\nfive");
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(1, 0));
        apply_doubled(
            &mut engine,
            &mut buf,
            &ctx,
            &mut reg,
            pending(Op::Delete),
            1,
        );
        // The fold spans lines 1..=3 ("two"/"three"/"four"); `dd` on its
        // header takes the whole hidden span, leaving only "one"/"five".
        assert_eq!(buf.text(), "one\nfive");
        assert_eq!(
            reg.get_register('"'),
            Some(("two\nthree\nfour\n".to_string(), true))
        );
    }

    #[test]
    fn a_named_linewise_delete_also_shifts_the_numbered_ring() {
        // `:h quote_number`: a linewise (or multi-line) delete fills `"1`
        // regardless of whether a register was also named — confirmed
        // against the vendored corpus's `reg:"add then "1p`.
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        apply_doubled(
            &mut engine,
            &mut buf,
            &HostContext::default(),
            &mut reg,
            Pending {
                op: Op::Delete,
                count: None,
                register: Some('a'),
                force: None,
            },
            1,
        );
        assert_eq!(buf.text(), "b\nc");
        assert_eq!(reg.get_register('a'), Some(("a\n".to_string(), true)));
        assert_eq!(reg.get_register('1'), Some(("a\n".to_string(), true)));
    }

    #[test]
    fn x_writes_the_small_delete_register() {
        let mut buf = VecBuffer::from_text("abc");
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        delete_char_forward(&mut engine, &mut buf, &mut reg, 1, None);
        assert_eq!(buf.text(), "bc");
        assert_eq!(
            reg.get_register(register::SMALL_DELETE),
            Some(("a".to_string(), false))
        );
    }

    // -------------------------------------------------------------
    // Operator/motion count combination for `G`/`gg`/`%`/`H`/`L`.
    // -------------------------------------------------------------

    #[test]
    fn combine_counts_saturates_instead_of_overflowing() {
        assert_eq!(combine_counts(Some(usize::MAX), Some(2)), usize::MAX);
        assert_eq!(combine_counts(None, None), 1);
    }

    #[test]
    fn two_d_capital_g_multiplies_the_operators_own_count_into_the_target() {
        // `2dG` on a 5-line file deletes lines 1-2 (Neovim), not every
        // line — the operator's own count and `G`'s combine into one
        // absolute target line the same way every other counted motion's
        // operator/motion counts multiply.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for c in "2dG".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "c\nd\ne");
    }

    #[test]
    fn d2_capital_g_multiplies_the_motions_own_count_into_the_target() {
        // `d2G` — the count typed on `G`'s own side combines the same way.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for c in "d2G".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "c\nd\ne");
    }

    #[test]
    fn two_d_two_capital_g_multiplies_both_counts_together() {
        // `2d2G` — both sides present multiplies to 4.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for c in "2d2G".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "e");
    }

    #[test]
    fn two_dgg_multiplies_the_operators_own_count_into_the_target() {
        // `2dgg` — the same combination rule through the `g`-prefixed
        // `gg` motion.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for c in "2dgg".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "c\nd\ne");
    }

    #[test]
    fn counted_capital_h_combines_operator_and_motion_counts() {
        // `2dH` with a `3` typed between the operator and `H` multiplies
        // to 6, the `count`th screen row from the top — `H`/`L` as an
        // operator's own motion share `handle_operator_motion`'s already-
        // combined `count`, the same as `j`/`k`. From line 0, that deletes
        // rows 0 through 5 (row index `count - 1`), leaving `l6` first.
        let lines: Vec<String> = (0..30).map(|i| format!("l{i}")).collect();
        let mut buf = VecBuffer::from_text(&lines.join("\n"));
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.pending_count = Some(3);
        handle_operator_motion(
            &mut engine,
            &mut buf,
            &ctx,
            &mut reg,
            Pending {
                op: Op::Delete,
                count: Some(2),
                register: None,
                force: None,
            },
            Key::Char('H'),
        );
        assert_eq!(buf.line(0).unwrap(), "l6");
    }

    #[test]
    fn counted_capital_l_combines_operator_and_motion_counts() {
        // Viewport is 22 rows, so the bottom row starts at 21; count 4
        // (2*2) pulls the target up to row 18. From line 0, that deletes
        // rows 0 through 18, leaving `l19` first.
        let lines: Vec<String> = (0..30).map(|i| format!("l{i}")).collect();
        let mut buf = VecBuffer::from_text(&lines.join("\n"));
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.pending_count = Some(2);
        handle_operator_motion(
            &mut engine,
            &mut buf,
            &ctx,
            &mut reg,
            Pending {
                op: Op::Delete,
                count: Some(2),
                register: None,
                force: None,
            },
            Key::Char('L'),
        );
        assert_eq!(buf.line(0).unwrap(), "l19");
    }

    #[test]
    fn counted_percent_jumps_to_that_percentage_instead_of_a_bracket_match() {
        // `2d5%` — a count on `%` is Vim's own percentage jump, linewise,
        // not the bracket match plain `%` does; the operator's own count
        // and `%`'s multiply into the percentage (10%) the same as every
        // other counted motion, landing on line index 2
        // (`(10*30).div_ceil(100) - 1`).
        let lines: Vec<String> = (0..30).map(|i| format!("l{i}")).collect();
        let mut buf = VecBuffer::from_text(&lines.join("\n"));
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.pending_count = Some(5);
        handle_operator_motion(
            &mut engine,
            &mut buf,
            &ctx,
            &mut reg,
            Pending {
                op: Op::Delete,
                count: Some(2),
                register: None,
                force: None,
            },
            Key::Char('%'),
        );
        assert_eq!(buf.line(0).unwrap(), "l3");
    }

    // -------------------------------------------------------------
    // A huge typed count must fail gracefully, not abort or hang.
    // -------------------------------------------------------------

    #[test]
    fn put_refuses_a_count_that_would_blow_past_the_text_ceiling() {
        // `yl99999999999p`-style: a huge typed count must not multiply the
        // register's text into an allocation this process has no hope of
        // satisfying — `put` reports back with a message instead of
        // attempting it, and leaves the buffer untouched.
        let mut buf = VecBuffer::from_text("a");
        let mut reg = SpyStore::default();
        let mut engine = VimEngine::new();
        reg.set_register('"', "x".to_string(), false);
        let huge = usize::MAX / 2;
        let effects = put(
            &mut engine,
            &mut buf,
            &mut reg,
            huge,
            None,
            PutSide::After,
            false,
        );
        assert_eq!(buf.text(), "a");
        assert!(
            matches!(effects.as_slice(), [Effect::Message(_)]),
            "expected a single Message effect, got {effects:?}"
        );
    }

    #[test]
    fn a_twenty_digit_typed_count_completes_without_hanging_or_aborting() {
        // The full key-driven pipeline: digit accumulation
        // (`VimEngine::handle_key`'s own saturating accumulator), the
        // operator/motion count combination above, and `put`'s own
        // ceiling all have to cooperate for a 20-digit count to finish
        // instead of panicking, aborting, or spinning forever.
        let mut buf = VecBuffer::from_text("a");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for c in "yl99999999999999999999p".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.line_count(), 1, "the huge paste must never have run");
    }

    fn indent_ctx() -> HostContext {
        HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        }
    }

    #[test]
    fn bracket_p_pastes_below_reindented_to_the_current_lines_indent() {
        // `]p`: `:h ]p`'s own "Like \"p\", but adjust the indent to the
        // current line" — the yanked (4-space-indented) line lands with no
        // indent at all, matching `b`'s own.
        let mut buf = VecBuffer::from_text("    a\nb");
        let ctx = indent_ctx();
        let mut engine = VimEngine::new();
        for c in "yyj]p".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "    a\nb\na");
        assert_eq!(engine.selections().primary().head, Pos::new(2, 0));
    }

    #[test]
    fn bracket_lower_p_from_left_pastes_above_reindented_to_the_current_lines_indent() {
        // `[p`: like `]p`, but lands before the current line (`:h [p`),
        // same as plain `P` vs `p`.
        let mut buf = VecBuffer::from_text("    a\nb");
        let ctx = indent_ctx();
        let mut engine = VimEngine::new();
        for c in "yyj[p".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "    a\na\nb");
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));
    }

    #[test]
    fn bracket_upper_p_from_right_pastes_above_reindented_to_the_current_lines_indent() {
        // `]P`: `:h ]P` groups `[P`, `]P` and `[p` together under "Like
        // "P", but adjust the indent to current line" — only `]p` lands
        // after the cursor like plain `p`; `]P` lands before it like
        // plain `P`.
        let mut buf = VecBuffer::from_text("    a\nb");
        let ctx = indent_ctx();
        let mut engine = VimEngine::new();
        for c in "yyj]P".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "    a\na\nb");
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));
    }

    #[test]
    fn bracket_p_on_a_charwise_register_pastes_unchanged() {
        // A charwise register has no line of its own to reindent from —
        // `]p` falls back to plain `p`.
        let mut buf = VecBuffer::from_text("ab\nc");
        let ctx = indent_ctx();
        let mut engine = VimEngine::new();
        for c in "ylj]p".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "ab\nca");
    }

    /// A paragraph with no trailing blank line to close it, so `}` from
    /// inside it must run off the buffer's own true end.
    fn buffer_a() -> VecBuffer {
        VecBuffer::from_text(
            "fn main() {\n    let foo = bar(1, \"two words\", [3, 4]);\n    if (foo && (bar || baz)) { return x; }\n\n  // comment line here\n}",
        )
    }

    #[test]
    fn d_close_brace_at_buffer_end_is_linewise_and_takes_the_last_line_whole() {
        // seed2:288: `d}` from (3,0) removes lines 3-5 whole (the blank
        // line, the comment, and the unterminated `}`) rather than leaving
        // a half-deleted last line, and records a linewise register — the
        // `OP_DELETE`-only exception in `:h d`, not `:h exclusive-linewise`
        // (which only ever fires on an *exclusive* motion; `}` at the
        // buffer's true end is inclusive of its own last character).
        let mut buf = buffer_a();
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(3, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('}'));
        assert_eq!(
            buf.text(),
            "fn main() {\n    let foo = bar(1, \"two words\", [3, 4]);\n    if (foo && (bar || baz)) { return x; }"
        );
        assert_eq!(engine.selections().primary().head, Pos::new(2, 0));
        assert_eq!(
            engine.register('"'),
            Some(("\n  // comment line here\n}\n".to_string(), true)),
        );
    }

    #[test]
    fn yank_close_brace_at_buffer_end_stays_charwise() {
        // The same motion, same position, a different operator: `y}` is
        // not `d`, so it keeps the plain exclusive-inclusive-at-eof range
        // `}` itself resolves to, charwise, rather than the `OP_DELETE`-only
        // linewise exception above (gated on `Op::Delete` alone).
        let mut buf = buffer_a();
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(3, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Char('}'));
        assert_eq!(
            buf.text(),
            "fn main() {\n    let foo = bar(1, \"two words\", [3, 4]);\n    if (foo && (bar || baz)) { return x; }\n\n  // comment line here\n}",
            "y}} must never edit the buffer",
        );
        assert_eq!(
            engine.register('"'),
            Some(("\n  // comment line here\n}".to_string(), false)),
            "y}} at the buffer's end must yank charwise, not linewise",
        );
    }

    #[test]
    fn change_close_brace_at_buffer_end_stays_charwise_and_opens_insert() {
        let mut buf = buffer_a();
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(3, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('c'));
        engine.handle_key(&mut buf, &ctx, Key::Char('}'));
        assert_eq!(buf.text(), "fn main() {\n    let foo = bar(1, \"two words\", [3, 4]);\n    if (foo && (bar || baz)) { return x; }\n");
        assert_eq!(engine.mode, Mode::Insert);
        assert_eq!(
            engine.register('"'),
            Some(("\n  // comment line here\n}".to_string(), false)),
        );
    }

    #[test]
    fn forced_charwise_close_brace_at_buffer_end_stays_in_bounds() {
        // `dv}`/`cv}` force the motion's own type and must never see the
        // `OP_DELETE`-only linewise exception (gated on `pending.force` —
        // `:h o_v` never changes a delete's own linewise/charwise rule for
        // any other motion either) nor a landing position past the
        // buffer's last line.
        let mut buf = buffer_a();
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(3, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('v'));
        engine.handle_key(&mut buf, &ctx, Key::Char('}'));
        // Forcing stays charwise (`:h o_v` never reaches the `OP_DELETE`
        // linewise exception), so — unlike the unforced `d}` above — this
        // leaves the merge of what was left of line 3 and line 5 behind as
        // one empty line, exactly as plain charwise deletion across any
        // other line boundary would.
        assert_eq!(
            buf.text(),
            "fn main() {\n    let foo = bar(1, \"two words\", [3, 4]);\n    if (foo && (bar || baz)) { return x; }\n"
        );
        assert_eq!(
            engine.register('"'),
            Some(("\n  // comment line here\n}".to_string(), false)),
        );
    }
}
