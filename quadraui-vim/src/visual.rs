//! Visual modes (`v`/`V`/`Ctrl-V`): entering, exiting, switching kind,
//! extending the selection with motions and text objects (`:h Visual-mode`,
//! `:h visual-operators`), and applying an operator to the selection
//! instead of a motion's range.
//!
//! Every motion key here is the *same* dispatch Normal mode's own
//! `VimEngine::handle_normal_key` uses — the same `crate::motion` pure
//! functions, landing through `VimEngine::set_primary_cursor`'s
//! Visual-mode branch (extends `head`, keeps `anchor`) rather than
//! Normal's collapse-to-cursor one, and (for `j`/`k`/`gg`/`G`/marks/
//! search) the very same private engine methods Normal mode calls,
//! `pub(crate)`-visible here for exactly that reuse — so Normal and
//! Visual motions cannot drift apart. Every operator
//! (`d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/`<`/`>`/`=`) funnels through the same
//! two range primitives Normal-mode operator-pending uses
//! ([`operator::apply_charwise`]/[`operator::apply_linewise`]), over the
//! selection's own range instead of a motion's. For Char/Line selections,
//! `D`/`X`/`Y`/`C`/`S`/`R` force a linewise range regardless of the active
//! [`VisualKind`] (`:h v_D`, `:h v_C`), reusing the same Normal-mode
//! shortcuts (`operator::delete_to_eol` is *not* reused here — Normal's `D`
//! and Visual's `D` mean different things on the same key). For a Block
//! selection the same keys instead force the block *ragged to each row's
//! own end* (`:h v_b_D`, `:h v_b_C`) rather than linewise — the sticky `$`
//! sentinel [`motion::CURSWANT_EOL`] already used for an explicit `$`.
//!
//! Blockwise (`Ctrl-V`) selections are the one shape neither range
//! primitive covers: [`block_rows`] turns a block selection into one
//! `(line, left, right)` span per row (honouring a sticky `$`, same
//! sentinel [`motion::CURSWANT_EOL`] Normal mode's own `$` already sets on
//! [`VimEngine::curswant`]), and every block operator applies itself one
//! row at a time. `I`/`A`/`c` on a block open one Insert session on its
//! first row (through the same `crate::insert`/`crate::operator_change`
//! entry points Normal mode's `i`/`a`/`c` use) and replay the typed text
//! onto the rest at `<Esc>` ([`VimEngine::block_insert_rows`]). A block
//! yank/delete/change writes its rows, joined with `\n`, as a blockwise
//! register ([`register::Shape::Block`], through
//! [`RegisterStore::set_register_blockwise`]), which `p`/`P` put back as a
//! block through [`operator::put_blockwise`].

use quadraui_text::{
    Edit, Effect, Key, Modifiers, NamedKey, Pos, Range, RegisterStore, Selection, Selections,
    TextBuffer,
};

use crate::engine::{HostContext, Mode, VimEngine, VisualKind};
use crate::insert;
use crate::motion::{self, FindKind, CURSWANT_EOL};
use crate::operator::{self, Continuation, Landing, MotionUse, Op, Resolved};
use crate::operator_case;
use crate::operator_change;
use crate::operator_shift_join;
use crate::register;
use crate::repeat::{self, VisualExtent};
use crate::textobj;

/// A multi-key Visual-mode command waiting for its next key —
/// [`VimEngine::visual_pending`]'s payload, the Visual-mode analogue of
/// `crate::engine::Pending`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Pending {
    #[default]
    None,
    /// `f`/`F`/`t`/`T`, waiting for the character, with its count.
    Find(FindKind, usize),
    /// `g`, waiting for the key that completes it, with the count typed
    /// before it — `2g<C-a>`'s own per-row step multiplier (`:h
    /// v_g_CTRL-A`), or `3gg`'s absolute target line. `None` (no count
    /// typed) must stay distinguishable from an explicit `1`: `gg` defaults
    /// to the first line, which `1gg` already matches, but `G` defaults to
    /// the *last* line, so `1G` needs to reach line 1 instead.
    G(Option<usize>),
    /// `"`, waiting for the register-name character.
    Register,
    /// `i`/`a`, waiting for the text-object key (`true` for `a`), with the
    /// count typed before it.
    TextObj(bool, usize),
    /// `r`, waiting for the replacement character (or `<CR>`).
    Replace,
    /// `` ` `` or `'`, waiting for the mark-name character — `true` for an
    /// exact (`` ` ``) jump.
    JumpMark(bool),
    /// An unrecognised `g`-prefixed command whose own key is one of
    /// [`crate::engine::is_argument_shaped_key`]'s shapes — waiting for
    /// (and discarding) that argument before cancelling, same as
    /// `crate::engine::Pending::Swallow`.
    Swallow,
}

// ---------------------------------------------------------------------
// Selection range helpers.
// ---------------------------------------------------------------------

/// `anchor`/`head` sorted into `(lo, hi)`, both inclusive (vim's own
/// Visual-selection convention: `head` names the *last* selected
/// character, not one past it).
fn ordered(sel: Selection) -> (Pos, Pos) {
    if sel.anchor <= sel.head {
        (sel.anchor, sel.head)
    } else {
        (sel.head, sel.anchor)
    }
}

/// The current selection's sorted inclusive bounds.
fn bounds(engine: &VimEngine) -> (Pos, Pos) {
    ordered(*engine.selections.primary())
}

/// A charwise selection's bounds as the exclusive-end [`Range`] every
/// charwise operator primitive expects.
///
/// `$`'s own sticky flag (`:h v_$`, the same [`CURSWANT_EOL`] sentinel
/// Normal mode's `$` leaves on [`VimEngine::curswant`], surviving a later
/// same-line `h`/`l` the way `curswant` itself does for `j`/`k`) makes the
/// range ragged to each line's own end regardless of `hi`'s actual column.
/// A selection whose head already rests one past a line's last char —
/// Visual's own "onemore" landing `l` and a vertical/line-jump motion can
/// leave it at (`VimEngine::visual_one_more_col`'s own doc comment) —
/// gets the same treatment even without `$`'s sticky flag: that resting
/// column *is* the newline itself, Vim's own `:h v_l` behaviour. Either
/// way, unless `hi`'s line is the buffer's last, the newline past it is
/// swallowed too, joining the next line onto it (`:h v_$`'s own worked
/// example: `v$d` across a line boundary joins).
fn charwise_range<B: TextBuffer + ?Sized>(buf: &B, engine: &VimEngine) -> Range {
    let (lo, hi) = bounds(engine);
    let last = buf.line_count().saturating_sub(1);
    let onemore = engine.curswant == Some(CURSWANT_EOL) || hi.col >= buf.line_len(hi.line);
    if onemore {
        let end = if hi.line < last {
            Pos::new(hi.line + 1, 0)
        } else {
            Pos::new(hi.line, buf.line_len(hi.line))
        };
        return Range::new(lo, end);
    }
    Range::new(lo, operator::step_right(buf, hi))
}

/// A linewise selection's bounds as `(start_line, end_line)`.
fn linewise_bounds(engine: &VimEngine) -> (usize, usize) {
    let (lo, hi) = bounds(engine);
    (lo.line, hi.line)
}

/// One character back from `pos` — [`operator::step_right`]'s inverse,
/// for turning an exclusive range end (a motion's or a text object's) back
/// into the inclusive `head` this module's selections keep.
fn step_left<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Pos {
    if pos.col > 0 {
        Pos::new(pos.line, pos.col - 1)
    } else if pos.line > 0 {
        let line = pos.line - 1;
        Pos::new(line, buf.line_len(line).saturating_sub(1))
    } else {
        pos
    }
}

/// Clamps `pos` into `buf`'s current bounds — a mark, `` ` ``/`'`-mark
/// jump, or `gv`'s remembered span can still name a position the buffer no
/// longer has.
fn clamp_to_buffer<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> Pos {
    let line = pos.line.min(buf.line_count().saturating_sub(1));
    let col = pos.col.min(buf.line_len(line).saturating_sub(1));
    Pos::new(line, col)
}

// ---------------------------------------------------------------------
// Entry, exit, kind switching, `gv`.
// ---------------------------------------------------------------------

/// `v`/`V`/`Ctrl-V`: enters `kind` from Normal mode, switches to it from a
/// different Visual kind (keeping the anchor), or — pressed again for the
/// *same* kind already active — leaves Visual mode entirely (`:h v`).
pub(crate) fn enter<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    kind: VisualKind,
) -> Vec<Effect> {
    match engine.mode {
        Mode::Visual(current) if current == kind => return leave(engine, buf),
        Mode::Visual(_) => engine.mode = Mode::Visual(kind),
        _ => {
            let pos = engine.primary_pos();
            engine.selections = Selections::single(Selection::cursor(pos));
            engine.mode = Mode::Visual(kind);
            repeat::clear_replay_extent(engine);
            // A Normal-mode `$` leaves `curswant` sticky for `j`/`k`'s own
            // sake — it doesn't also mean *this* fresh selection is
            // ragged-to-EOL (`:h v_$`'s stickiness is a property of
            // pressing `$` *inside* Visual mode, not a leftover from
            // before it was entered).
            engine.curswant = None;
        }
    }
    vec![Effect::ModeChanged(engine.mode.to_string())]
}

/// Leaves Visual mode back to Normal: records `` `< ``/`` `> `` and the
/// kind for `gv`, then collapses to a plain cursor at `head`.
pub(crate) fn leave<B: TextBuffer + ?Sized>(engine: &mut VimEngine, buf: &B) -> Vec<Effect> {
    let kind = match engine.mode {
        Mode::Visual(kind) => kind,
        _ => return Vec::new(),
    };
    record_visual_marks(engine);
    engine.last_visual_kind = Some(kind);
    let head = clamp_to_buffer(buf, engine.selections.primary().head);
    engine.mode = Mode::Normal;
    engine.set_primary_cursor(head);
    vec![Effect::ModeChanged(engine.mode.to_string())]
}

/// Sets mode to Normal, recording `gv`'s marks and kind first — what every
/// operator applied from Visual mode does before handing off to the same
/// range primitives Normal-mode operator-pending uses, which place the
/// cursor themselves (so this never also collapses the selection; see
/// [`leave`] for the plain `<Esc>`/toggle-off exit that does).
fn exit_for_operator(engine: &mut VimEngine) {
    record_visual_marks(engine);
    if let Mode::Visual(kind) = engine.mode {
        engine.last_visual_kind = Some(kind);
    }
    engine.mode = Mode::Normal;
}

/// [`exit_for_operator`] for [`block_operator`], which also serves a
/// forced `d<C-v>{motion}` (`:h o_CTRL-V`): that selection was never one
/// the user made, so it leaves `gv`'s marks and kind alone (`record`
/// false) and only changes mode.
fn exit_block(engine: &mut VimEngine, record: bool) {
    if record {
        exit_for_operator(engine);
    } else {
        engine.mode = Mode::Normal;
    }
}

fn record_visual_marks(engine: &mut VimEngine) {
    let (lo, hi) = bounds(engine);
    engine.marks.set_visual(lo, hi);
}

/// `gv`: reselects the most recently left Visual selection, from `` `< ``/
/// `` `> `` (already shifted by every edit since, same as every other mark)
/// plus the remembered kind.
pub(crate) fn reselect<B: TextBuffer + ?Sized>(engine: &mut VimEngine, buf: &B) -> Vec<Effect> {
    let Some(kind) = engine.last_visual_kind else {
        return Vec::new();
    };
    let Some(start) = engine.resolve_mark('<') else {
        return Vec::new();
    };
    let Some(end) = engine.resolve_mark('>') else {
        return Vec::new();
    };
    let anchor = clamp_to_buffer(buf, start);
    let head = clamp_to_buffer(buf, end);
    engine.selections = Selections::single(Selection::new(anchor, head));
    engine.mode = Mode::Visual(kind);
    repeat::clear_replay_extent(engine);
    // Same reasoning as a fresh entry (`enter`): whatever `curswant` was
    // doing in Normal mode before `gv` has no bearing on this reselected
    // span.
    engine.curswant = None;
    vec![Effect::ModeChanged(engine.mode.to_string())]
}

/// The active selection's size as `:h visual-repeat` reapplies it —
/// `None` outside Visual mode.
fn current_extent<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    engine: &VimEngine,
) -> Option<VisualExtent> {
    let Mode::Visual(kind) = engine.mode else {
        return None;
    };
    let (lo, hi) = bounds(engine);
    let lines = hi.line - lo.line + 1;
    let cols = match kind {
        VisualKind::Char if lines == 1 => hi.col - lo.col + 1,
        VisualKind::Char => hi.col + 1,
        VisualKind::Line => 0,
        VisualKind::Block => {
            let (_, _, left, right) = block_bounds(buf, ctx, engine);
            right - left
        }
    };
    Some(VisualExtent {
        kind,
        lines,
        cols,
        to_eol: engine.curswant == Some(CURSWANT_EOL),
    })
}

/// Selects `extent` starting at the cursor and enters its Visual kind —
/// the selection a `.` repeating a Visual operator applies that operator
/// to (`:h visual-repeat`). The end is clamped to the buffer's last line
/// and, charwise, to its line's last character; a block keeps its width
/// past a short last row, which [`block_rows`] clamps per row.
pub(crate) fn select_extent<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    extent: VisualExtent,
) -> Vec<Effect> {
    let start = clamp_to_buffer(buf, engine.primary_pos());
    let end_line = (start.line + extent.lines.max(1) - 1).min(buf.line_count().saturating_sub(1));
    let last_col = buf.line_len(end_line).saturating_sub(1);
    let end_col = match extent.kind {
        _ if extent.to_eol => last_col,
        VisualKind::Line => start.col.min(last_col),
        VisualKind::Char if extent.lines <= 1 => (start.col + extent.cols.max(1) - 1).min(last_col),
        VisualKind::Char => extent.cols.saturating_sub(1).min(last_col),
        VisualKind::Block => start.col + extent.cols.max(1) - 1,
    };
    engine.selections = Selections::single(Selection::new(start, Pos::new(end_line, end_col)));
    engine.mode = Mode::Visual(extent.kind);
    engine.curswant = extent.to_eol.then_some(CURSWANT_EOL);
    vec![Effect::ModeChanged(engine.mode.to_string())]
}

// ---------------------------------------------------------------------
// Block-mode row spans.
// ---------------------------------------------------------------------

/// The current block selection's row range and left/right *display*
/// columns (`right` exclusive) — `:h blockwise-visual`: a block selects
/// by screen column, not character index, so a tab on one row shifts
/// which characters of *another* row fall inside it. [`block_bounds`]
/// and [`block_rows`] each translate these back into character columns,
/// per row, with [`motion::col_for_display_col`].
fn block_vcols<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    engine: &VimEngine,
) -> (usize, usize, usize, usize) {
    let sel = *engine.selections.primary();
    let top = sel.anchor.line.min(sel.head.line);
    let bottom = sel.anchor.line.max(sel.head.line);
    let anchor_vcol = motion::display_col(buf, ctx, sel.anchor);
    let head_vcol = motion::display_col(buf, ctx, sel.head);
    let left = anchor_vcol.min(head_vcol);
    let right = anchor_vcol.max(head_vcol) + 1;
    (top, bottom, left, right)
}

/// [`block_vcols`]'s bounds translated onto the selection's own top
/// row, in character columns — what every caller that lands the cursor
/// or measures the block's own width (for `.`'s [`VisualExtent`]) wants:
/// the character the block's left/right display column falls on for
/// that one row. [`block_rows`] does its own per-row translation
/// instead, since a tab on a different row shifts where the same
/// display column lands.
fn block_bounds<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    engine: &VimEngine,
) -> (usize, usize, usize, usize) {
    let (top, bottom, left_vcol, right_vcol) = block_vcols(buf, ctx, engine);
    let left = motion::col_for_display_col(buf, ctx, top, left_vcol);
    let right = motion::col_for_display_col(buf, ctx, top, right_vcol.saturating_sub(1)) + 1;
    (top, bottom, left, right)
}

/// Whether the block's right edge is pinned to each row's own end (`$`
/// pressed while blockwise, `:h v_b_$`) — the same sentinel Normal mode's
/// own `$` already leaves in [`VimEngine::curswant`].
fn block_ragged(engine: &VimEngine) -> bool {
    engine.curswant == Some(CURSWANT_EOL)
}

/// The character column on `line` that display column `want_vcol` maps to,
/// padding with single-width spaces past the line's own end when
/// `want_vcol` reaches there. Unlike [`motion::col_for_display_col`] (which
/// clamps a too-far `want_vcol` to the last *existing* character, the right
/// splice point for a Normal-mode cursor), this lands exactly `want_vcol`
/// cells past the line — the splice point block `A`'s own padding needs to
/// land on, and block `I`'s own callers use only once they've checked the
/// row reaches that far at all ([`block_left_cols`]).
fn vcol_target<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    line: usize,
    want_vcol: usize,
) -> usize {
    let len = buf.line_len(line);
    let total_vcol = motion::display_col(buf, ctx, Pos::new(line, len));
    if want_vcol >= total_vcol {
        len + (want_vcol - total_vcol)
    } else {
        motion::col_for_display_col(buf, ctx, line, want_vcol)
    }
}

/// Each row of the current block selection mapped to its own character
/// column for the block's left display-column edge — omitting a row too
/// short to reach it at all (`:h v_b_>`'s "left alone", `:h v_b_I`'s "skipped
/// entirely"). Shared by block `I`, `<` and `>`, whose column is always the
/// left edge and which all skip a too-short row rather than padding it the
/// way block `A`'s own right edge does.
fn block_left_cols<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    engine: &VimEngine,
) -> Vec<(usize, usize)> {
    let (top, bottom, left_vcol, _) = block_vcols(buf, ctx, engine);
    (top..=bottom)
        .filter_map(|line| {
            let len = buf.line_len(line);
            let total_vcol = motion::display_col(buf, ctx, Pos::new(line, len));
            (left_vcol <= total_vcol).then(|| (line, vcol_target(buf, ctx, line, left_vcol)))
        })
        .collect()
}

/// One `(line, left, right)` span per row of the current block selection,
/// `right` exclusive and clamped to that row's own length — `left` beyond
/// a short row's length leaves `left == right`, an empty span callers skip.
/// Each row maps [`block_vcols`]'s shared display-column bounds back onto
/// *its own* characters, so a tab elsewhere in the block doesn't shift a
/// tab-free row's own columns (`:h blockwise-visual`).
fn block_rows<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    engine: &VimEngine,
) -> Vec<(usize, usize, usize)> {
    let (top, bottom, left_vcol, right_vcol) = block_vcols(buf, ctx, engine);
    let ragged = block_ragged(engine);
    (top..=bottom)
        .map(|line| {
            let len = buf.line_len(line);
            // The row's own total display width (one past its last used
            // cell) — a bound at or past this means the row has nothing
            // at that display column at all, not "clamp to its last
            // character" ([`motion::col_for_display_col`]'s own
            // Normal-mode-cursor clamp, wrong for a selection edge).
            let total_vcol = motion::display_col(buf, ctx, Pos::new(line, len));
            let l = if left_vcol >= total_vcol {
                len
            } else {
                motion::col_for_display_col(buf, ctx, line, left_vcol)
            };
            let r = if ragged || right_vcol.saturating_sub(1) >= total_vcol {
                len
            } else {
                motion::col_for_display_col(buf, ctx, line, right_vcol.saturating_sub(1)) + 1
            };
            (line, l, r.max(l))
        })
        .collect()
}

/// Block `>` (`:h v_b_>`): inserts one `'shiftwidth'` of indent at the
/// block's own left display column on every row — unlike Char/Line
/// Visual's `<`/`>`, this ignores each line's existing indent entirely.
/// `rows` ([`block_left_cols`]) already omits a row too short to reach
/// that column at all, leaving it alone.
fn indent_block<B: TextBuffer>(buf: &mut B, ctx: &HostContext, rows: &[(usize, usize)]) {
    let sw = ctx.shiftwidth.max(1);
    let pad = crate::operator_shift_join::build_indent(sw, ctx.tabstop.max(1), ctx.expandtab);
    for &(line, left) in rows {
        let _ = buf.apply(Edit::insert(Pos::new(line, left), pad.clone()));
    }
}

/// Block `<` (`:h v_b_<`): removes up to one `'shiftwidth'` of *literal*
/// whitespace characters starting at the block's own left display column
/// on each row of `rows` ([`block_left_cols`]), stopping at the first
/// non-blank — not the whole line's leading indent, which may sit
/// entirely to the left of the block and so is untouched.
fn dedent_block<B: TextBuffer>(buf: &mut B, ctx: &HostContext, rows: &[(usize, usize)]) {
    let sw = ctx.shiftwidth.max(1);
    for &(line, left) in rows {
        let Some(text) = buf.line(line) else {
            continue;
        };
        let remove = text
            .chars()
            .skip(left)
            .take(sw)
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        if remove > 0 {
            let _ = buf.apply(Edit::delete(Range::new(
                Pos::new(line, left),
                Pos::new(line, left + remove),
            )));
        }
    }
}

// ---------------------------------------------------------------------
// Main dispatch.
// ---------------------------------------------------------------------

/// Visual mode's key dispatcher. Whenever a key leaves the engine in a
/// different mode than it found it, the effects end by reporting that mode
/// through [`Effect::ModeChanged`] — an operator's own exit
/// ([`exit_for_operator`]) changes mode without emitting one itself, and a
/// host that tracks the mode from effects alone would otherwise stay on
/// the Visual mode it last heard about.
pub(crate) fn handle_visual_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    let before = engine.mode;
    let extent = current_extent(buf, ctx, engine);
    if engine.visual_pending == Pending::None && engine.pending_search.is_none() {
        repeat::note_visual_command_start(engine);
    }
    let mut effects = dispatch_visual_key(engine, buf, ctx, reg, key, mods);
    if !matches!(engine.mode, Mode::Visual(_)) {
        if let Some(measured) = extent {
            let extent = repeat::replay_extent(engine).unwrap_or(measured);
            repeat::note_visual_exit(engine, extent);
        }
    }
    if engine.mode != before {
        let name = engine.mode.to_string();
        let reported = effects
            .iter()
            .rev()
            .find_map(|e| match e {
                Effect::ModeChanged(m) => Some(m == &name),
                _ => None,
            })
            .unwrap_or(false);
        if !reported {
            effects.push(Effect::ModeChanged(name));
        }
    }
    effects
}

fn dispatch_visual_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    // A pending incremental search absorbs every key, `<Esc>` included —
    // `:h /<Esc>` cancels only the search and stays in Visual mode, so this
    // must run before the plain `<Esc>` exit below ever sees the key.
    if let Some(pending) = engine.pending_search.take() {
        return crate::search::handle_pending_search_key(engine, buf, ctx, reg, pending, key);
    }

    // `Ctrl-C` (`:h i_CTRL-C`) and `Ctrl-[` (`:h i_CTRL-[`) are Escape's own
    // other spellings, same as Insert mode's: leaving Visual this way must
    // drop exactly the same in-progress state a plain `<Esc>` does, below.
    if key == Key::Named(NamedKey::Escape) || (mods.ctrl && matches!(key, Key::Char('c' | '['))) {
        // A real exit (no pending search to cancel instead) drops every
        // bit of in-progress Visual state — a half-typed `f`/`r`/`i`/`a`
        // command, a typed count, a named register — so none of it leaks
        // into the next Visual session (`:h Esc`).
        engine.visual_pending = Pending::None;
        engine.pending_count = None;
        engine.pending_register = None;
        return leave(engine, buf);
    }

    match std::mem::replace(&mut engine.visual_pending, Pending::None) {
        Pending::None => {}
        Pending::Swallow => return Vec::new(),
        Pending::Find(kind, count) => {
            // An unbound `Ctrl`/`Alt`/`Cmd` chord cancels `f`/`F`/`t`/`T`
            // the same way it cancels every other pending below, rather
            // than searching for the chord's bare letter (`f<C-c>` must
            // not search for `c`).
            if crate::engine::is_unbound_chord(&key, mods) {
                return Vec::new();
            }
            if let Key::Char(target) = key {
                engine.last_find = Some((kind, target));
                let pos = engine.primary_pos();
                if let Some(to) = motion::find_char(buf, pos, kind, target, count, false) {
                    return move_head(engine, buf, ctx, pos, operator::find_motion(to, kind));
                }
            }
            return Vec::new();
        }
        Pending::G(count) => return handle_g_key(engine, buf, ctx, reg, key, mods, count),
        Pending::Register => {
            if crate::engine::is_unbound_chord(&key, mods) {
                return Vec::new();
            }
            if let Key::Char(c) = key {
                if register::is_valid_name(c) {
                    engine.pending_register = Some(c);
                }
            }
            return Vec::new();
        }
        Pending::TextObj(around, count) => {
            // `vi<C-w>`/`va<C-w>` must not select the inner/around-word
            // object `w` names — same cancellation as `Find` above.
            if crate::engine::is_unbound_chord(&key, mods) {
                return Vec::new();
            }
            return handle_textobj(engine, buf, ctx, key, around, count);
        }
        Pending::Replace => {
            // `vr<C-d>` must leave the selection untouched, not replace it
            // with the chord's own letter.
            if crate::engine::is_unbound_chord(&key, mods) {
                return Vec::new();
            }
            return apply_replace(engine, buf, ctx, key);
        }
        Pending::JumpMark(exact) => {
            if crate::engine::is_unbound_chord(&key, mods) {
                return Vec::new();
            }
            if let Key::Char(name) = key {
                return engine.jump_to_mark(buf, name, exact);
            }
            return Vec::new();
        }
    }

    if let Key::Char(c) = key {
        if c.is_ascii_digit() && (c != '0' || engine.pending_count.is_some()) {
            let digit = (c as u8 - b'0') as usize;
            engine.pending_count = Some(
                engine
                    .pending_count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit),
            );
            return Vec::new();
        }
    }
    if key == Key::Char('"') {
        engine.visual_pending = Pending::Register;
        return Vec::new();
    }

    let explicit_count = engine.pending_count.take();
    let count = explicit_count.unwrap_or(1);
    let named_register = engine.pending_register.take();
    let pos = engine.primary_pos();

    // Windows AltGr reaches here as `Ctrl`+`Alt` together
    // (`engine::is_composed_text`'s own doc) — excluded so its composed
    // character (an umlaut, `{`, `@`, …) falls through to the plain-key
    // motion grammar below as typed text instead of being swallowed.
    if mods.ctrl && !crate::engine::is_composed_text(&key, mods) {
        match key {
            Key::Char('v') => return enter(engine, buf, VisualKind::Block),
            Key::Char('a') => {
                return addsub_selection(
                    engine,
                    buf,
                    ctx,
                    crate::engine::count_as_i64(count),
                    false,
                )
            }
            Key::Char('x') => {
                return addsub_selection(
                    engine,
                    buf,
                    ctx,
                    -crate::engine::count_as_i64(count),
                    false,
                )
            }
            // Scroll keys — identical to Normal mode's own, moving the
            // selection's `head` the same way any other motion here does
            // (`VimEngine::set_primary_cursor`'s Visual-mode branch).
            Key::Char('d') => {
                engine.ctrl_d_u(buf, ctx, explicit_count, true);
                return Vec::new();
            }
            Key::Char('u') => {
                engine.ctrl_d_u(buf, ctx, explicit_count, false);
                return Vec::new();
            }
            Key::Char('f') => {
                engine.ctrl_f(buf, ctx, count);
                return Vec::new();
            }
            Key::Char('b') => {
                engine.ctrl_b(buf, ctx, count);
                return Vec::new();
            }
            Key::Char('e') => {
                engine.ctrl_e_y(buf, ctx, count, true);
                return Vec::new();
            }
            Key::Char('y') => {
                engine.ctrl_e_y(buf, ctx, count, false);
                return Vec::new();
            }
            // No binding for this `Ctrl-{char}` — swallowed here so it
            // never reaches the plain-key grammar below as its own
            // unmodified letter (`Ctrl-D` must not fall through to `d`'s
            // delete-selection binding).
            Key::Char(_) => return Vec::new(),
            // A `Ctrl` + named key (`Ctrl-Left`, `Ctrl-Home`, …) has no
            // binding of its own here — left to fall through to its
            // bare/unmodified binding below rather than swallowed, same
            // as Normal mode's own `handle_normal_key`.
            _ => {}
        }
    }
    // `Alt`/`Cmd` have no Visual-mode bindings of their own — held
    // alongside any key, they must not fall through to that key's
    // unmodified binding either. macOS Option can still compose a
    // printable character this way (`engine::is_composed_text`) — skipped
    // so it falls through to the plain-key motion grammar below instead.
    if (mods.alt || mods.cmd) && !crate::engine::is_composed_text(&key, mods) {
        return Vec::new();
    }

    // Motions: the same table operator-pending resolves through, moving
    // the selection's `head`.
    if let Some(c) = motion_char(&key) {
        let counts = operator::Counts {
            op: None,
            motion: explicit_count,
        };
        match operator::resolve_key(engine, buf, ctx, c, counts, MotionUse::Cursor) {
            Resolved::Motion(m) => return move_head(engine, buf, ctx, pos, m),
            Resolved::Failed(effects) => return effects,
            Resolved::Wait(Continuation::Find(kind)) => {
                engine.visual_pending = Pending::Find(kind, count);
                return Vec::new();
            }
            Resolved::Wait(Continuation::G) => {
                engine.visual_pending = Pending::G(explicit_count);
                return Vec::new();
            }
            Resolved::Wait(Continuation::Mark(exact)) => {
                engine.visual_pending = Pending::JumpMark(exact);
                return Vec::new();
            }
            Resolved::Wait(Continuation::Search(forward)) => {
                engine.pending_search = Some(crate::search::PendingSearch::new(forward, count));
                return Vec::new();
            }
            Resolved::Unknown => {}
        }
    }

    match key {
        Key::Char('v') => return enter(engine, buf, VisualKind::Char),
        Key::Char('V') => return enter(engine, buf, VisualKind::Line),

        Key::Char(c @ ('*' | '#')) => {
            return crate::search::search_word_under_cursor(engine, buf, ctx, c == '*', true, count)
        }
        // Text objects.
        Key::Char('i') => engine.visual_pending = Pending::TextObj(false, count),
        Key::Char('a') => engine.visual_pending = Pending::TextObj(true, count),

        // Swap ends / block corners.
        Key::Char('o') => swap_ends(engine, false),
        Key::Char('O') => swap_ends(engine, true),

        // Operators.
        Key::Char('d') | Key::Char('x') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::Delete, named_register, count)
        }
        Key::Char('y') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::Yank, named_register, count)
        }
        Key::Char('c') | Key::Char('s') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::Change, named_register, count)
        }
        Key::Char('X') | Key::Char('D') => {
            if matches!(engine.mode, Mode::Visual(VisualKind::Block)) {
                engine.curswant = Some(CURSWANT_EOL);
                return apply_charwise_op(engine, buf, ctx, reg, Op::Delete, named_register, count);
            }
            return apply_forced_linewise(engine, buf, ctx, reg, Op::Delete, named_register);
        }
        Key::Char('Y') => {
            return apply_forced_linewise(engine, buf, ctx, reg, Op::Yank, named_register)
        }
        Key::Char('C') | Key::Char('S') | Key::Char('R') => {
            if matches!(engine.mode, Mode::Visual(VisualKind::Block)) {
                engine.curswant = Some(CURSWANT_EOL);
                return apply_charwise_op(engine, buf, ctx, reg, Op::Change, named_register, count);
            }
            return apply_forced_linewise_change(engine, buf, ctx, reg, named_register);
        }
        Key::Char('~') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::CaseToggle, None, count)
        }
        Key::Char('u') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::CaseLower, None, count)
        }
        Key::Char('U') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::CaseUpper, None, count)
        }
        Key::Char('<') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::ShiftLeft, named_register, count)
        }
        Key::Char('>') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::ShiftRight, named_register, count)
        }
        Key::Char('=') => {
            return apply_charwise_op(engine, buf, ctx, reg, Op::HostIndent, named_register, count)
        }
        Key::Char('J') => return join_selection(engine, buf, ctx, true),
        Key::Char('r') => engine.visual_pending = Pending::Replace,
        Key::Char('I') => return block_insert(engine, buf, ctx, false, count),
        Key::Char('A') => return block_insert(engine, buf, ctx, true, count),
        Key::Char('p') | Key::Char('P') => {
            return paste_over_selection(engine, buf, ctx, reg, named_register)
        }
        _ => {}
    }
    Vec::new()
}

/// The motion-table key a Visual-mode keypress names, its named-key
/// aliases (`<Left>`, `<BS>`, `<Home>`, `<CR>`, …) folded onto the letter
/// they stand for.
fn motion_char(key: &Key) -> Option<char> {
    match key {
        Key::Char(' ') | Key::Named(NamedKey::Right) => Some('l'),
        Key::Char(c) => Some(*c),
        Key::Named(NamedKey::Backspace) | Key::Named(NamedKey::Left) => Some('h'),
        Key::Named(NamedKey::Down) => Some('j'),
        Key::Named(NamedKey::Up) => Some('k'),
        Key::Named(NamedKey::Home) => Some('0'),
        Key::Named(NamedKey::End) => Some('$'),
        Key::Named(NamedKey::Enter) => Some('+'),
        _ => None,
    }
}

/// Moves the selection's `head` onto a resolved motion from `from`, with
/// that motion's own `curswant`/jump-list side effect ([`Landing`]).
fn move_head<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    from: Pos,
    m: operator::Motion,
) -> Vec<Effect> {
    match m.landing {
        Landing::Reset => engine.move_to(m.to),
        Landing::Keep => engine.set_primary_cursor(m.to),
        Landing::Eol => {
            engine.set_primary_cursor(m.to);
            engine.curswant = Some(CURSWANT_EOL);
        }
        Landing::Want(col) => {
            engine.set_primary_cursor(m.to);
            engine.curswant = Some(col);
        }
        Landing::LineJump { want, record } => {
            if record {
                engine.record_jump(from, m.to.line);
            }
            engine.line_jump_to(buf, ctx, m.to, want);
        }
        Landing::Jump => {
            engine.record_jump(from, m.to.line);
            engine.move_to(m.to);
        }
    }
    m.effects
}

/// The key after a Visual-mode `g` prefix.
fn handle_g_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
    count: Option<usize>,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let step = crate::engine::count_as_i64(count.unwrap_or(1));
    if mods.ctrl && !crate::engine::is_composed_text(&key, mods) {
        match key {
            Key::Char('a') => return addsub_selection(engine, buf, ctx, step, true),
            Key::Char('x') => return addsub_selection(engine, buf, ctx, -step, true),
            // No binding for this `Ctrl-{char}` after `g` — cancel rather
            // than fall through to its own bare letter below.
            Key::Char(_) => return Vec::new(),
            _ => {}
        }
    }
    if (mods.alt || mods.cmd) && !crate::engine::is_composed_text(&key, mods) {
        return Vec::new();
    }
    if let Key::Char(c) = key {
        let counts = operator::Counts {
            op: None,
            motion: count,
        };
        match operator::resolve_g_key(engine, buf, ctx, c, counts) {
            Resolved::Motion(m) => return move_head(engine, buf, ctx, pos, m),
            Resolved::Failed(effects) => return effects,
            Resolved::Wait(_) | Resolved::Unknown => {}
        }
    }
    match key {
        // `:h gn`: Visual `gn`/`gN` extends the selection to the end (or,
        // `gN`, the start) of the next match.
        Key::Char(c @ ('n' | 'N')) => {
            let forward = (c == 'n') == engine.last_search_forward;
            return crate::search::gn_extend(engine, buf, ctx, forward, count.unwrap_or(1));
        }
        Key::Char('~') => return apply_charwise_op(engine, buf, ctx, reg, Op::CaseToggle, None, 1),
        Key::Char('u') => return apply_charwise_op(engine, buf, ctx, reg, Op::CaseLower, None, 1),
        Key::Char('U') => return apply_charwise_op(engine, buf, ctx, reg, Op::CaseUpper, None, 1),
        Key::Char('?') => return apply_charwise_op(engine, buf, ctx, reg, Op::Rot13, None, 1),
        Key::Char('J') => return join_selection(engine, buf, ctx, false),
        Key::Char(c @ ('*' | '#')) => {
            return crate::search::search_word_under_cursor(engine, buf, ctx, c == '*', false, 1)
        }
        // `gv` pressed while *already* in Visual mode (`v$vgvd`-style) just
        // reselects the last-recorded span again, same as from Normal.
        Key::Char('v') => return reselect(engine, buf),
        // `:h v_gq`/`:h v_gw`: reflow every line the selection touches,
        // whatever its kind.
        Key::Char(c @ ('q' | 'w')) => {
            let op = Op::Format {
                keep_cursor: c == 'w',
            };
            return apply_forced_linewise(engine, buf, ctx, reg, op, None);
        }
        // Unrecognised (`gq`, `gf`, …) — see `crate::engine`'s own
        // `handle_g_key`.
        Key::Char(c) if crate::engine::is_argument_shaped_key(c) => {
            engine.visual_pending = Pending::Swallow;
        }
        _ => {}
    }
    Vec::new()
}

// ---------------------------------------------------------------------
// Text objects (`viw`, `vap`, repeated `ip`/`i(` expanding).
// ---------------------------------------------------------------------

/// Whether `object` reproduces the Visual selection already active —
/// [`handle_textobj`]'s repeat-detection, comparing by line span for a
/// linewise object (whose own column values aren't meaningful editing
/// state) and by the exact charwise range otherwise.
fn matches_current_selection<B: TextBuffer + ?Sized>(
    engine: &VimEngine,
    buf: &B,
    object: &textobj::TextObject,
) -> bool {
    let (lo, hi) = bounds(engine);
    if object.linewise {
        matches!(engine.mode, Mode::Visual(VisualKind::Line))
            && lo.line == object.range.start.line
            && hi.line == object.range.end.line
    } else {
        Range::new(lo, operator::step_right(buf, hi)) == object.range
    }
}

fn handle_textobj<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    around: bool,
    count: usize,
) -> Vec<Effect> {
    let Key::Char(obj) = key else {
        return Vec::new();
    };
    let pos = engine.primary_pos();
    let mut use_count = count;
    // Paragraphs and bracket/quote pairs support an explicit count as "N
    // levels further out" (`:h v_ib`'s count); pressing the *same* object
    // again with no new count while the selection already matches what
    // that count would select grows it one level further, by walking the
    // count up until the result stops reproducing the current selection
    // (`:h v_ib`'s "if you already have a Visual area"). Word objects have
    // no such "next occurrence" to grow into (`:h v_iw`), so are excluded.
    if count == 1 && !matches!(obj, 'w' | 'W') {
        let max_tries = buf.line_count().max(1) + 1;
        let mut try_count = 1;
        while try_count <= max_tries {
            match textobj::select(buf, ctx, pos, try_count, around, obj) {
                Some(object) if matches_current_selection(engine, buf, &object) => try_count += 1,
                _ => break,
            }
        }
        use_count = try_count;
    }
    let Some(object) = textobj::select(buf, ctx, pos, use_count, around, obj) else {
        // Vim's own bell-on-failure — read back by a macro replay to abort
        // (`crate::macros`), the same as a failing motion or search.
        engine.command_failed = true;
        return Vec::new();
    };
    if object.range.start >= object.range.end {
        return Vec::new();
    }
    let anchor = object.range.start;
    // A linewise object's `range.end` already names its own last line
    // (`TextObject::range`'s own doc comment); only a charwise object's
    // exclusive end needs converting back to this module's inclusive
    // `head`.
    let head = if object.linewise {
        Pos::new(object.range.end.line, 0)
    } else {
        step_left(buf, object.range.end)
    };
    engine.selections = Selections::single(Selection::new(anchor, head));
    engine.mode = Mode::Visual(if object.linewise {
        VisualKind::Line
    } else {
        VisualKind::Char
    });
    Vec::new()
}

// ---------------------------------------------------------------------
// `o`/`O`: swap ends / block corners.
// ---------------------------------------------------------------------

fn swap_ends(engine: &mut VimEngine, other_corner: bool) {
    let sel = *engine.selections.primary();
    let swapped = if other_corner && matches!(engine.mode, Mode::Visual(VisualKind::Block)) {
        // `:h v_O`: in blockwise Visual, `O` swaps only the column,
        // keeping each end's own row.
        Selection::new(
            Pos::new(sel.anchor.line, sel.head.col),
            Pos::new(sel.head.line, sel.anchor.col),
        )
    } else {
        Selection::new(sel.head, sel.anchor)
    };
    engine.selections = Selections::single(swapped);
}

// ---------------------------------------------------------------------
// Operators over the selection — charwise/linewise dispatch, reusing
// `crate::operator`'s own range primitives.
// ---------------------------------------------------------------------

/// `d`/`x`/`y`/`c`/`s`/`~`/`u`/`U`/`g?`/`<`/`>`/`=`: applies `op` over the
/// selection, charwise or linewise per the active [`VisualKind`] (a block
/// selection has its own dispatch, [`block_operator`]).
fn apply_charwise_op<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    op: Op,
    register: Option<char>,
    count: usize,
) -> Vec<Effect> {
    let kind = match engine.mode {
        Mode::Visual(kind) => kind,
        _ => return Vec::new(),
    };
    if kind == VisualKind::Block {
        return block_operator(engine, buf, ctx, reg, op, register, true);
    }
    if matches!(op, Op::ShiftLeft | Op::ShiftRight) {
        // `:h v_<`: a count before Visual's own `<`/`>` means this many
        // `'shiftwidth'`s — unlike Normal mode's doubled `<<`/`>>`, where a
        // count instead means this many *lines* (already folded into the
        // line range by the time `operator::apply_linewise` gets there).
        let (start, end) = linewise_bounds(engine);
        exit_for_operator(engine);
        return operator_shift_join::shift_lines(
            engine,
            buf,
            ctx,
            start,
            end,
            op == Op::ShiftRight,
            count,
        );
    }
    let pending = operator::Pending {
        op,
        count: None,
        register,
        force: None,
    };
    if kind == VisualKind::Line {
        if op == Op::Change {
            exit_for_operator(engine);
            let (start, end) = linewise_bounds(engine);
            engine.set_primary_cursor(Pos::new(start, 0));
            return operator_change::change_lines(engine, buf, ctx, reg, end - start + 1, register);
        }
        let sel = *engine.selections.primary();
        // `:h v_y`: unlike `d`/`c` (which always land on `start`'s own
        // display column — the text they acted on is gone, so the cursor
        // has to be placed there regardless), a Visual yank changes
        // nothing, so Vim only moves the cursor when the selection was
        // built by extending strictly *upward* past the anchor (`Vky`):
        // the head is already resting on `start` from that motion, so it
        // stays exactly there (whatever column `curswant` left it on).
        // Every other case — a single line, or extending downward — gets
        // an explicit jump back to `start`, column `0` flat, not wherever
        // `curswant` or the selection's own column would put it.
        let preserve_col = sel.head.line < sel.anchor.line;
        exit_for_operator(engine);
        let (start, end) = linewise_bounds(engine);
        let effects = operator::apply_linewise(engine, buf, ctx, reg, pending, start, end);
        if op == Op::Yank && !preserve_col {
            engine.curswant = None;
            engine.set_primary_cursor(Pos::new(start, 0));
        }
        return effects;
    }
    exit_for_operator(engine);
    let range = charwise_range(buf, engine);
    // `false`: `:h d`'s `op_delete()` linewise exception never fires for a
    // Visual-mode delete, even though `exit_for_operator` already left
    // `pending.force` at `None` the same as an unforced Normal-mode
    // operator-pending delete.
    operator::apply_charwise(engine, buf, ctx, reg, pending, range, true, false, false)
}

/// `D`/`X`/`Y`: always linewise, whatever [`VisualKind`] is active (`:h
/// v_D`).
fn apply_forced_linewise<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    op: Op,
    register: Option<char>,
) -> Vec<Effect> {
    exit_for_operator(engine);
    let (start, end) = linewise_bounds(engine);
    let pending = operator::Pending {
        op,
        count: None,
        register,
        force: None,
    };
    operator::apply_linewise(engine, buf, ctx, reg, pending, start, end)
}

/// `C`/`S`/`R`: always a linewise change, `cc`'s own indent-preserving
/// shape (`:h v_C`).
fn apply_forced_linewise_change<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    register: Option<char>,
) -> Vec<Effect> {
    exit_for_operator(engine);
    let (start, end) = linewise_bounds(engine);
    engine.set_primary_cursor(Pos::new(start, 0));
    operator_change::change_lines(engine, buf, ctx, reg, end - start + 1, register)
}

/// `J`/`gJ`: joins every line the selection touches.
fn join_selection<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    with_space: bool,
) -> Vec<Effect> {
    let (start, end) = linewise_bounds(engine);
    exit_for_operator(engine);
    engine.set_primary_cursor(Pos::new(start, 0));
    let count = (end - start + 1).max(2);
    if with_space {
        operator_shift_join::join_lines(engine, buf, ctx, count)
    } else {
        operator_shift_join::join_lines_no_space(engine, buf, count)
    }
}

/// `r{char}`/`r<CR>`: replaces every selected character with `char`
/// (`<CR>` — a literal carriage return for charwise/linewise, `:h r<CR>`'s
/// "really special" case), never crossing an actual line break.
fn apply_replace<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
) -> Vec<Effect> {
    let kind = match engine.mode {
        Mode::Visual(kind) => kind,
        _ => return Vec::new(),
    };
    let enter = matches!(key, Key::Named(NamedKey::Enter));
    let Some(ch) = (match key {
        Key::Char(c) => Some(c),
        Key::Named(NamedKey::Enter) => Some('\r'),
        _ => None,
    }) else {
        return Vec::new();
    };

    let mut effects = vec![Effect::UndoGroupBegin];
    let landing = if kind == VisualKind::Block {
        let rows = block_rows(buf, ctx, engine);
        let (top, _, left, _) = block_bounds(buf, ctx, engine);
        // Bottom-to-top: a `<CR>` split inserts a line below its own row,
        // shifting every *later* row's line number down by one — working
        // from the end keeps every not-yet-processed row's own index valid.
        for (line, l, r) in rows.iter().rev() {
            if l >= r {
                continue;
            }
            if enter {
                // `:h v_b_r`: a literal `<CR>` really does split each row
                // at the replaced column instead of inserting the escape
                // character `r<CR>` otherwise would.
                let _ = buf.apply(Edit::delete(Range::new(
                    Pos::new(*line, *l),
                    Pos::new(*line, l + 1),
                )));
                let _ = buf.apply(Edit::insert(Pos::new(*line, *l), "\n".to_string()));
            } else {
                let rep: String = std::iter::repeat_n(ch, r - l).collect();
                let _ = buf.apply(Edit::delete(Range::new(
                    Pos::new(*line, *l),
                    Pos::new(*line, *r),
                )));
                let _ = buf.apply(Edit::insert(Pos::new(*line, *l), rep));
            }
        }
        // A `<CR>` split can shrink the top row past `left` (`:h v_b_r`'s
        // cursor still lands on the block's own left column otherwise).
        operator::clamp_cursor_col(buf, Pos::new(top, left))
    } else {
        let (lo, hi) = bounds(engine);
        for line in lo.line..=hi.line {
            let start_col = if kind == VisualKind::Line || line != lo.line {
                0
            } else {
                lo.col
            };
            let line_len = buf.line_len(line);
            let end_col = if kind == VisualKind::Line {
                line_len
            } else if line == hi.line {
                (hi.col + 1).min(line_len)
            } else {
                line_len
            };
            if start_col >= end_col {
                continue;
            }
            let rep: String = std::iter::repeat_n(ch, end_col - start_col).collect();
            let _ = buf.apply(Edit::delete(Range::new(
                Pos::new(line, start_col),
                Pos::new(line, end_col),
            )));
            let _ = buf.apply(Edit::insert(Pos::new(line, start_col), rep));
        }
        // `:h v_r`: lands on the selection's first column — the first
        // *line*'s first column for a linewise selection, regardless of
        // where the cursor sat on it when `V` was pressed.
        Pos::new(lo.line, if kind == VisualKind::Line { 0 } else { lo.col })
    };
    record_visual_marks(engine);
    if let Mode::Visual(kind) = engine.mode {
        engine.last_visual_kind = Some(kind);
    }
    engine.mode = Mode::Normal;
    engine.curswant = None;
    engine.set_primary_cursor(landing);
    effects.push(Effect::UndoGroupEnd);
    effects
}

// ---------------------------------------------------------------------
// `p`/`P`: paste over the selection, swapping the old text into the
// unnamed register (`:h v_p`).
// ---------------------------------------------------------------------

fn paste_over_selection<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    register: Option<char>,
) -> Vec<Effect> {
    let kind = match engine.mode {
        Mode::Visual(kind) => kind,
        _ => return Vec::new(),
    };
    let name = register.unwrap_or(crate::register::UNNAMED);
    // `:h v_p`: pasting an empty (or unreadable) register over a
    // selection still deletes it — Vim's own put of zero characters,
    // not a no-op the way a *Normal*-mode `p` from an empty register is
    // (nothing to put, nothing to replace either).
    let (paste_text, paste_shape) =
        crate::register::read_shaped(reg, name, &engine.last_inserted_text)
            .unwrap_or_else(|| (String::new(), register::Shape::Char));
    let paste_linewise = paste_shape == register::Shape::Line;

    exit_for_operator(engine);
    let mut effects = vec![Effect::UndoGroupBegin];
    let (deleted, start) = if kind == VisualKind::Block {
        let rows = block_rows(buf, ctx, engine);
        let (top, _, left, _) = block_bounds(buf, ctx, engine);
        let mut text = String::new();
        for (i, (line, l, r)) in rows.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            if l < r {
                text.push_str(&operator::text_in_range(
                    buf,
                    Range::new(Pos::new(*line, *l), Pos::new(*line, *r)),
                ));
                let _ = buf.apply(Edit::delete(Range::new(
                    Pos::new(*line, *l),
                    Pos::new(*line, *r),
                )));
            }
        }
        (text, Pos::new(top, left))
    } else if kind == VisualKind::Line {
        let (start_line, end_line) = linewise_bounds(engine);
        let text = operator::text_of_lines(buf, start_line, end_line);
        let _ = operator::delete_lines(buf, start_line, end_line);
        (
            text,
            Pos::new(start_line.min(buf.line_count().saturating_sub(1)), 0),
        )
    } else {
        let range = charwise_range(buf, engine);
        let text = operator::text_in_range(buf, range);
        let _ = buf.apply(Edit::delete(range));
        (text, range.start)
    };

    let deleted_shape = match kind {
        VisualKind::Line => register::Shape::Line,
        VisualKind::Block => register::Shape::Block,
        VisualKind::Char => register::Shape::Char,
    };
    effects.extend(register::record_delete_shaped(
        reg,
        None,
        &deleted,
        deleted_shape,
        deleted_shape == register::Shape::Line || deleted.contains('\n'),
    ));

    engine.curswant = None;
    if paste_text.is_empty() {
        // Nothing to put back — the delete above already did the whole
        // job, land where a plain Visual `d` would.
        engine.set_primary_cursor(if kind == VisualKind::Line {
            motion::first_non_blank(buf, start.line)
        } else {
            operator::clamp_cursor_col(buf, start)
        });
    } else if paste_shape == register::Shape::Block && kind != VisualKind::Line {
        // `:h v_p`: a blockwise register over a charwise/blockwise
        // selection puts back as a block, its top-left corner where the
        // selection started. Over a linewise selection it falls through
        // to the rows-as-their-own-lines arm below instead, Vim's
        // `PUT_LINE` for that combination.
        operator::put_blockwise(engine, buf, &paste_text, 1, start, false);
    } else if paste_linewise {
        let mut text = paste_text;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        if kind == VisualKind::Line {
            // A clean whole-line delete already left nothing to split off
            // either side of `start`.
            let _ = buf.apply(Edit::insert(start, text));
            engine.set_primary_cursor(motion::first_non_blank(buf, start.line));
        } else {
            // `:h v_p`: pasting a linewise register over a charwise/
            // blockwise selection still splits the line at the deletion
            // point — the leading `\n` opens a (possibly empty) line for
            // whatever sat before `start`, pushing the pasted lines (and
            // whatever sat after `start` on the same line) below it.
            let _ = buf.apply(Edit::insert(start, format!("\n{text}")));
            engine.set_primary_cursor(motion::first_non_blank(buf, start.line + 1));
        }
    } else {
        let mut text = paste_text;
        if kind == VisualKind::Line {
            // `:h v_p`: a charwise/blockwise register pasted over a
            // linewise selection still becomes its own line, not merged
            // into whatever the deleted lines' successor now is.
            text.push('\n');
            let _ = buf.apply(Edit::insert(start, text));
            engine.set_primary_cursor(Pos::new(start.line, 0));
        } else if text.contains('\n') {
            // A block (or `v$`-ragged) register's content joins its rows
            // with `\n` — same shape as a multi-line charwise yank, which
            // also lands back on the insertion point rather than its own
            // last character (`operator::put_charwise`'s own doc comment).
            let _ = buf.apply(Edit::insert(start, text));
            engine.set_primary_cursor(operator::clamp_cursor_col(buf, start));
        } else {
            let past_end = operator::end_of_insert(start, &text);
            let _ = buf.apply(Edit::insert(start, text));
            // `:h p`: lands on the pasted text's own last character, same
            // as a plain Normal-mode charwise `p`/`P`.
            engine.set_primary_cursor(operator::clamp_cursor_col(buf, step_left(buf, past_end)));
        }
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

// ---------------------------------------------------------------------
// Block `I`/`A`/`c`: one Insert session on the first row, replayed onto
// the rest at `<Esc>`.
// ---------------------------------------------------------------------

/// `I`/`A` on a block: opens Insert on the first qualifying row at the
/// block's left edge (`I`) or right edge (`A`, padding a short row with
/// spaces first), and remembers the rest for [`replay_block_insert`].
/// `:h v_b_I`: a row shorter than the left edge is skipped entirely for
/// `I` (no padding); `:h v_b_A` always pads every row.
fn block_insert<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    append: bool,
    count: usize,
) -> Vec<Effect> {
    if !matches!(engine.mode, Mode::Visual(VisualKind::Block)) {
        // `:h v_b_I`/`:h v_b_A`: `I`/`A` are blockwise-only — charwise and
        // linewise Visual have no binding for them.
        return Vec::new();
    }
    let (top, bottom, left_vcol, right_vcol) = block_vcols(buf, ctx, engine);
    let (_, _, left, _) = block_bounds(buf, ctx, engine);
    let ragged = block_ragged(engine);
    let mut targets = Vec::new();
    for line in top..=bottom {
        let len = buf.line_len(line);
        if append {
            // `A` always pads a short row out to the block's own right
            // edge rather than skipping it (`:h v_b_A`) — [`vcol_target`]
            // extends past the row's own end with single-width spaces for
            // exactly that, rather than [`block_rows`]' own clamp to `len`
            // (right for a *delete*/*yank* span, which has nothing past
            // the row's own text to select).
            let col = if ragged {
                len
            } else {
                vcol_target(buf, ctx, line, right_vcol)
            };
            targets.push((line, col));
        } else {
            // `I` skips a row too short to reach the block's left edge at
            // all (`:h v_b_I`), rather than padding it the way `A` does.
            let total_vcol = motion::display_col(buf, ctx, Pos::new(line, len));
            if left_vcol <= total_vcol {
                targets.push((line, vcol_target(buf, ctx, line, left_vcol)));
            }
        }
    }
    exit_for_operator(engine);
    if targets.is_empty() {
        return Vec::new();
    }
    // No `UndoGroupBegin`/`End` wrapping of this function's own — unlike
    // `block_operator`'s own immediately-completing ops, this opens an
    // Insert session a *later* key's `<Esc>` closes
    // (`crate::insert::end_session`'s own `Effect::UndoGroupEnd`), so an
    // extra pair here would leave its `Begin` permanently unmatched: a
    // host's own per-key undo-group nesting would never see its depth
    // return to zero, and `u` afterwards could never undo again. The
    // padding edits below are covered by the host's own per-key wrap
    // instead (same as `o`/`O`'s own newline, applied before their own
    // Insert session opens too), and the session itself opens its own
    // group right after.
    let mut effects = Vec::new();
    for &(line, col) in &targets {
        let len = buf.line_len(line);
        if col > len {
            let pad = " ".repeat(col - len);
            let _ = buf.apply(Edit::insert(Pos::new(line, len), pad));
        }
    }
    let first = targets[0];
    let rest: Vec<Pos> = targets[1..]
        .iter()
        .map(|&(line, col)| Pos::new(line, col))
        .collect();
    engine.block_insert_rows = Some(rest);
    engine.block_insert_anchor = Some(Pos::new(top, left));
    effects.extend(insert::enter_insert_at(
        engine,
        buf,
        ctx,
        Pos::new(first.0, first.1),
        count,
    ));
    effects
}

/// Replays a just-finished block `I`/`A`/`c` session's typed text onto
/// every row [`block_insert`] remembered, padding a short row with spaces
/// first — called once `<Esc>` has closed the session on the first row.
/// `engine.last_inserted_text` already holds a counted session's *full*
/// repeated text (`2Ix<Esc>` records `"xx"`, not `"x"` — `InsertState`'s own
/// repeat replay pushes every repeat's keys through the same recorder), so
/// it replays here exactly as typed, no further repeating needed. Skips the
/// replay (and the usual block-wide landing below) when nothing was typed,
/// or it included a newline: `:h v_b_I`'s literal `<CR>` mid-session falls
/// back to a plain, single-row Insert instead of replaying, so the cursor
/// stays wherever that single-row split naturally left it too.
///
/// Applies through a [`crate::marks::TrackedBuffer`] of its own, same as
/// every other edit path (`crate::marks::TrackedBuffer`'s own doc comment)
/// — this replay happens after `handle_key_mod_with_registers`'s own
/// dispatch (and its own `TrackedBuffer`) has already returned, so without
/// this, user marks wouldn't move for rows 2..N, and `` `] ``/`.`/the
/// change list would stay on the first row forever. Extends the session's
/// own `` `[ ``/`` `] `` span ([`crate::marks::extend_edit_batch`]) rather
/// than recording a fresh one, so `` `[ `` keeps naming the block's top-left
/// corner (where `handle_key_mod_with_registers` already left it) and only
/// `` `] `` moves, to this replay's own last edit.
pub(crate) fn replay_block_insert<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    rows: &[Pos],
) -> Vec<Effect> {
    let anchor = engine.block_insert_anchor.take();
    let text = engine.last_inserted_text.clone();
    if text.contains('\n') {
        return Vec::new();
    }
    let mut effects = Vec::new();
    if !text.is_empty() && !rows.is_empty() {
        let mut applied = Vec::new();
        let mut tracked = crate::marks::TrackedBuffer::new(buf, &mut applied);
        effects.push(Effect::UndoGroupBegin);
        for &target in rows {
            let len = tracked.line_len(target.line);
            if target.col > len {
                let pad = " ".repeat(target.col - len);
                let _ = tracked.apply(Edit::insert(Pos::new(target.line, len), pad));
            }
            let _ = tracked.apply(Edit::insert(target, text.clone()));
        }
        effects.push(Effect::UndoGroupEnd);
        crate::marks::extend_edit_batch(&mut engine.marks, &applied, engine.document_id.as_deref());
    }
    // `:h v_b_I`/`:h v_b_A`: the cursor always lands on the block's own
    // top-left corner, never wherever the typed text ended up.
    if let Some(pos) = anchor {
        engine.set_primary_cursor(operator::clamp_cursor_col(buf, pos));
    }
    effects
}

// ---------------------------------------------------------------------
// Block operators: `d`/`x`/`y`/`c`/`s`/`r`/`~`/`u`/`U`/`<`/`>`/`=`.
// ---------------------------------------------------------------------

pub(crate) fn block_operator<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    op: Op,
    register: Option<char>,
    record: bool,
) -> Vec<Effect> {
    match op {
        Op::HostIndent => {
            // `=` is host-owned reindentation, always linewise — a column
            // doesn't mean anything to a syntax-aware indenter.
            let (top, bottom, _, _) = block_bounds(buf, ctx, engine);
            exit_block(engine, record);
            let pending = operator::Pending {
                op,
                count: None,
                register,
                force: None,
            };
            return operator::apply_linewise(engine, buf, ctx, reg, pending, top, bottom);
        }
        Op::ShiftLeft | Op::ShiftRight => {
            // `:h v_b_<`/`:h v_b_>`: unlike Char/Line Visual's `<`/`>`
            // (whole-line, indent-aware), a block's shift happens *at its
            // own left column* — `>` inserts one `'shiftwidth'` there, `<`
            // removes up to one `'shiftwidth'` of literal whitespace
            // starting there, stopping at the first non-blank.
            let (top, _, left, _) = block_bounds(buf, ctx, engine);
            let rows = block_left_cols(buf, ctx, engine);
            exit_block(engine, record);
            let mut effects = vec![Effect::UndoGroupBegin];
            if op == Op::ShiftRight {
                indent_block(buf, ctx, &rows);
            } else {
                dedent_block(buf, ctx, &rows);
            }
            let landing = operator::clamp_cursor_col(buf, Pos::new(top, left));
            engine.set_primary_cursor(landing);
            effects.push(Effect::UndoGroupEnd);
            return effects;
        }
        _ => {}
    }

    let rows = block_rows(buf, ctx, engine);
    let (top, _, left, _) = block_bounds(buf, ctx, engine);
    exit_block(engine, record);
    let mut text = String::new();
    for (i, (line, l, r)) in rows.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        if l < r {
            text.push_str(&operator::text_in_range(
                buf,
                Range::new(Pos::new(*line, *l), Pos::new(*line, *r)),
            ));
        }
    }
    let multiline = rows.len() > 1;

    if op == Op::Change {
        // Unlike every other arm below, this one opens an Insert session
        // that a *later* key's own `<Esc>` closes (`crate::insert::
        // end_session`'s `Effect::UndoGroupEnd`) — wrapping it in an outer
        // `UndoGroupBegin`/`UndoGroupEnd` pair of this function's own here
        // would either leave that outer `Begin` permanently unmatched (a
        // host's own per-key undo-group nesting, the same one
        // `crate::insert::begin_session` already relies on for every
        // other `i`/`a`/`c`/… session, would never see its matching depth
        // return to zero) or close the session's own `Begin` early instead
        // — either way, `u` afterwards would be unable to ever undo again.
        let mut effects =
            register::record_delete_shaped(reg, register, &text, register::Shape::Block, multiline);
        for (line, l, r) in &rows {
            if l < r {
                let _ = buf.apply(Edit::delete(Range::new(
                    Pos::new(*line, *l),
                    Pos::new(*line, *r),
                )));
            }
        }
        // `:h v_b_c` skips a row shorter than the block's left edge
        // entirely, same as `:h v_b_I` — `block_rows` already clamped
        // `l` to `left.min(line_len)`, so `l == left` is exactly the rows
        // that weren't short (checked against each row's own pre-delete
        // length, since the deletes just applied above have since
        // shortened every row that *did* qualify).
        let rest: Vec<Pos> = rows[1..]
            .iter()
            .filter(|(_, l, _)| *l == left)
            .map(|&(line, _, _)| Pos::new(line, left))
            .collect();
        engine.block_insert_rows = Some(rest);
        // Unlike `I`/`A` (`:h v_b_I`/`:h v_b_A`, always "first character
        // of the block"), `c`'s own landing is whatever a plain change's
        // Insert-exit naturally leaves — on the last typed character,
        // same as a one-line `c` (`:h v_b_c` doesn't force it) — so no
        // `block_insert_anchor` override here.
        effects.extend(crate::operator_change::begin_change_insert(
            engine,
            buf,
            ctx,
            Pos::new(top, left),
        ));
        return effects;
    }

    let mut effects = vec![Effect::UndoGroupBegin];
    match op {
        Op::Yank => {
            effects.extend(register::record_yank_shaped(
                reg,
                register,
                &text,
                register::Shape::Block,
            ));
            engine.set_primary_cursor(operator::clamp_cursor_col(buf, Pos::new(top, left)));
        }
        Op::Delete => {
            effects.extend(register::record_delete_shaped(
                reg,
                register,
                &text,
                register::Shape::Block,
                multiline,
            ));
            for (line, l, r) in &rows {
                if l < r {
                    let _ = buf.apply(Edit::delete(Range::new(
                        Pos::new(*line, *l),
                        Pos::new(*line, *r),
                    )));
                }
            }
            // A ragged (`D`/`X`, or `$`-sticky) block delete can shrink the
            // top row past `left` — land on its new last character, not a
            // column the row no longer has (`:h v_b_D`).
            engine.set_primary_cursor(operator::clamp_cursor_col(buf, Pos::new(top, left)));
        }
        Op::Change => unreachable!("handled above, before this function's own undo group opens"),
        Op::CaseToggle | Op::CaseLower | Op::CaseUpper | Op::Rot13 => {
            for (line, l, r) in &rows {
                if l >= r {
                    continue;
                }
                let row_text = operator::text_in_range(
                    buf,
                    Range::new(Pos::new(*line, *l), Pos::new(*line, *r)),
                );
                let _ = buf.apply(Edit::delete(Range::new(
                    Pos::new(*line, *l),
                    Pos::new(*line, *r),
                )));
                let _ = buf.apply(Edit::insert(
                    Pos::new(*line, *l),
                    operator_case::transform(op, &row_text),
                ));
            }
            engine.curswant = None;
            engine.set_primary_cursor(operator::clamp_cursor_col(buf, Pos::new(top, left)));
        }
        // Visual mode's own `g`-command dispatch (`handle_g_key` above)
        // never produces `Op::Discard` — an unrecognised Visual `g` command
        // swallows one key through `Pending::Swallow` directly, not through
        // this crate's operator grammar.
        Op::ShiftLeft | Op::ShiftRight | Op::HostIndent | Op::Format { .. } | Op::Discard => {
            unreachable!()
        }
    }
    effects.push(Effect::UndoGroupEnd);
    effects
}

// ---------------------------------------------------------------------
// `Ctrl-A`/`Ctrl-X`/`g Ctrl-A`/`g Ctrl-X`: add/subtract a number per
// selected line, confined to the selection's own columns.
// ---------------------------------------------------------------------

fn addsub_selection<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    delta: i64,
    progressive: bool,
) -> Vec<Effect> {
    let kind = match engine.mode {
        Mode::Visual(kind) => kind,
        _ => return Vec::new(),
    };
    // Every kind lands the cursor on the selection's own start afterwards
    // (`:h v_CTRL-A`), not wherever the last row's own edit left it —
    // Block's start is its top-left corner, Char/Line's is `lo`.
    let start_pos = if kind == VisualKind::Block {
        let (top, _, left, _) = block_bounds(buf, ctx, engine);
        Pos::new(top, left)
    } else {
        bounds(engine).0
    };
    let rows: Vec<(usize, usize, usize)> = if kind == VisualKind::Block {
        block_rows(buf, ctx, engine)
    } else {
        let (lo, hi) = bounds(engine);
        (lo.line..=hi.line)
            .map(|line| {
                let len = buf.line_len(line);
                let start = if kind == VisualKind::Char && line == lo.line {
                    lo.col
                } else {
                    0
                };
                let end = if kind == VisualKind::Char && line == hi.line {
                    (hi.col + 1).min(len)
                } else {
                    len
                };
                (line, start, end)
            })
            .collect()
    };
    exit_for_operator(engine);
    let mut effects = vec![Effect::UndoGroupBegin];
    let mut multiplier = 1i64;
    for (line, l, r) in &rows {
        if l >= r {
            continue;
        }
        let step = if progressive {
            delta * multiplier
        } else {
            delta
        };
        if crate::addsub::addsub_on_line(engine, buf, ctx, *line, *l, step, Some(r - l)).is_some() {
            multiplier += 1;
        }
    }
    // `addsub_on_line`'s own per-row cursor move is for Normal mode's `g
    // Ctrl-A` sweeping a count of lines, not this.
    engine.set_primary_cursor(operator::clamp_cursor_col(buf, start_pos));
    effects.push(Effect::UndoGroupEnd);
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn key(c: char) -> (Key, Modifiers) {
        (Key::Char(c), Modifiers::default())
    }

    fn ctrl(c: char) -> (Key, Modifiers) {
        (
            Key::Char(c),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        )
    }

    fn esc() -> (Key, Modifiers) {
        (Key::Named(NamedKey::Escape), Modifiers::default())
    }

    /// A minimal stand-in for a host's own undo storage — mirrors
    /// `tests/conformance.rs`'s own `UndoHistory`: one snapshot per
    /// committed group, keyed on `Effect::UndoGroupBegin`/`End` depth
    /// rather than one per key, so a session spanning several keys (an
    /// Insert session, a blockwise `I`'s replay) still commits as one
    /// step for `u` to undo in one go.
    #[derive(Default)]
    struct UndoHistory {
        past: Vec<String>,
        depth: usize,
        start: Option<String>,
    }

    impl UndoHistory {
        fn begin(&mut self, snapshot: String) {
            if self.depth == 0 {
                self.start = Some(snapshot);
            }
            self.depth += 1;
        }
        fn end(&mut self, snapshot: String) {
            self.depth = self.depth.saturating_sub(1);
            if self.depth == 0 {
                if let Some(before) = self.start.take() {
                    if before != snapshot {
                        self.past.push(before);
                    }
                }
            }
        }
        fn undo(&mut self) -> Option<String> {
            if self.depth > 0 {
                return None;
            }
            self.past.pop()
        }
    }

    /// Drives one key through `engine`, wrapping it in `history`'s own
    /// outer group the same way a host's `Editor::drive_keymap` wraps
    /// every `Keymap::handle_key` call (`tests/conformance.rs`'s
    /// `drive_key_through_history` doc comment) — proves a key's own
    /// internal `UndoGroupBegin`/`End` nests inside this without ever
    /// leaving the depth counter stuck above zero.
    fn drive(
        engine: &mut VimEngine,
        buf: &mut VecBuffer,
        history: &mut UndoHistory,
        k: (Key, Modifiers),
    ) {
        history.begin(buf.text());
        let effects = engine.handle_key_mod(buf, &HostContext::default(), k.0, k.1);
        // `Editor::run_keymap_effects`'s split rule: an `End` followed by a
        // group still open when the key returns also closes and reopens the
        // wrap's own level; every other `End` commits with the wrap.
        let mut opens_after = vec![0isize; effects.len()];
        let mut net = 0isize;
        for (i, effect) in effects.iter().enumerate().rev() {
            opens_after[i] = net;
            match effect {
                Effect::UndoGroupBegin => net += 1,
                Effect::UndoGroupEnd => net -= 1,
                _ => {}
            }
        }
        for (effect, opens_after) in effects.into_iter().zip(opens_after) {
            match effect {
                Effect::UndoGroupBegin => history.begin(buf.text()),
                Effect::UndoGroupEnd => {
                    history.end(buf.text());
                    if opens_after > 0 {
                        history.end(buf.text());
                        history.begin(buf.text());
                    }
                }
                _ => {}
            }
        }
        history.end(buf.text());
    }

    #[test]
    fn vjd_deletes_charwise_as_one_undo_group() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        assert_eq!(engine.mode(), Mode::Visual(VisualKind::Char));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());

        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('d'), Modifiers::default());
        assert_eq!(buf.text(), "d");
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(effects[0], Effect::UndoGroupBegin);
        // The undo group closes over the edit, then the host hears that
        // the operator left Visual mode.
        assert_eq!(
            effects[effects.len() - 2..],
            [
                Effect::UndoGroupEnd,
                Effect::ModeChanged("Normal".to_string())
            ]
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == Effect::UndoGroupBegin)
                .count(),
            1,
            "vjd is one undo group, not one per internal edit"
        );
    }

    #[test]
    fn charwise_delete_swallows_an_empty_line_the_anchor_rests_on_when_selecting_upward() {
        // `charwise_range`'s "onemore" check only ever compares the
        // selection's own ordered upper bound against its line's length —
        // it never asks whether that endpoint happens to be `head` or
        // `anchor`. Starting Visual on an empty line and extending *up*
        // past it (`v` then `k`) leaves the anchor, not the head, resting
        // on that empty line, so this exercises the same "onemore" path a
        // downward extension (`vjd`, above) does, from the other endpoint.
        let mut buf = VecBuffer::from_text("ab\n\ncd");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.set_primary_cursor(Pos::new(1, 0));

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        assert_eq!(engine.mode(), Mode::Visual(VisualKind::Char));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('k'), Modifiers::default());

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('d'), Modifiers::default());
        assert_eq!(buf.text(), "cd");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn v3gg_goes_to_the_absolute_line_not_the_first() {
        // `v3gg` must land on line 3 (`:h gg`'s `[count]`), not fall back
        // to the first line the way an uncounted `gg` does — the count
        // typed before `g` has to survive into `Pending::G` and reach
        // `goto_line` instead of being dropped in favour of a hardcoded
        // `None`.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for k in [key('v'), key('3'), key('g'), key('g')] {
            engine.handle_key_mod(&mut buf, &ctx, k.0, k.1);
        }
        assert_eq!(engine.primary_pos(), Pos::new(2, 0));
    }

    #[test]
    fn v3g_capital_already_honours_its_count() {
        // `V3G` already passed its typed count through `goto_line`
        // directly — a regression guard alongside the `v3gg` fix above.
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        for k in [key('V'), key('3'), key('G')] {
            engine.handle_key_mod(&mut buf, &ctx, k.0, k.1);
        }
        assert_eq!(engine.primary_pos(), Pos::new(2, 0));
    }

    #[test]
    fn block_yank_puts_back_as_a_block_in_one_undo_group() {
        let mut buf = VecBuffer::from_text("ab\ncd\nxy");
        let mut engine = VimEngine::new();
        let mut history = UndoHistory::default();
        for k in [ctrl('v'), key('j'), key('y'), key('G'), key('p')] {
            drive(&mut engine, &mut buf, &mut history, k);
        }
        // Each row of the block lands on its own line, one column right of
        // the cursor, and the buffer grows a padded row past its end.
        assert_eq!(buf.text(), "ab\ncd\nxay\n c");
        assert_eq!(engine.primary_pos(), Pos::new(2, 1));
        assert_eq!(history.undo().as_deref(), Some("ab\ncd\nxy"));
    }

    #[test]
    fn v_p_with_an_empty_register_still_deletes_the_selection() {
        // `:h v_p` with nothing in the unnamed register: a no-op `p`
        // would leave the selection untouched, but Vim still carries out
        // the delete half of the put.
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(0, 4));
        for c in "vp".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "foo ar baz");
        assert_eq!(engine.primary_pos(), Pos::new(0, 4));

        let mut buf = VecBuffer::from_text("foo bar baz");
        let mut engine = VimEngine::new();
        for c in "Vp".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "");
    }

    #[test]
    fn blockwise_delete_uses_display_columns_not_character_columns() {
        // `:h blockwise-visual`: a tab on one row shifts which characters
        // of another, tab-free row the same display columns cover —
        // started on `b` (display column 8) and widened one column right
        // by `l`, the two display columns 8..9 land on `bc` where row 0's
        // tab pushes everything right, but on `op` (columns 8..9 of its
        // own, tab-free text) on row 1 — not the character columns 2..3
        // `b`/`c` themselves sit at.
        let mut buf = VecBuffer::from_text("a\tbcdef\nghijklmnop");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(0, 2));
        for (k, mods) in [ctrl('v'), key('j'), key('l'), key('d')] {
            engine.handle_key_mod(&mut buf, &ctx, k, mods);
        }
        assert_eq!(buf.text(), "a\tdef\nghijklmn");
    }

    #[test]
    fn block_paste_over_a_block_swaps_the_replaced_block_into_the_register() {
        let mut buf = VecBuffer::from_text("ab\ncd\nef\ngh");
        let mut engine = VimEngine::new();
        let mut history = UndoHistory::default();
        for k in [
            ctrl('v'),
            key('j'),
            key('y'),
            key('2'),
            key('j'),
            ctrl('v'),
            key('j'),
            key('p'),
        ] {
            drive(&mut engine, &mut buf, &mut history, k);
        }
        assert_eq!(buf.text(), "ab\ncd\naf\nch");
        // The replaced `e`/`g` block is now the unnamed register, still a
        // block: `P` at the top-left corner threads it back across rows.
        for k in [key('g'), key('g'), key('P')] {
            drive(&mut engine, &mut buf, &mut history, k);
        }
        assert_eq!(buf.text(), "eab\ngcd\naf\nch");
    }

    #[test]
    fn vjy_yanks_linewise_without_mutating_the_buffer() {
        let mut buf = VecBuffer::from_text("ab\ncd\nef");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('V'), Modifiers::default());
        assert_eq!(engine.mode(), Mode::Visual(VisualKind::Line));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('y'), Modifiers::default());

        // A yank never edits the buffer — only the register.
        assert_eq!(buf.text(), "ab\ncd\nef");
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(engine.primary_pos(), Pos::new(0, 0));

        // The yanked lines are readable back through a plain `p`.
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('p'), Modifiers::default());
        assert_eq!(buf.text(), "ab\nab\ncd\ncd\nef");
    }

    #[test]
    fn block_insert_replays_across_rows_as_one_undo_group() {
        let mut buf = VecBuffer::from_text("a\na\na");
        let mut engine = VimEngine::new();
        let mut history = UndoHistory::default();

        for k in [
            ctrl('v'),
            key('j'),
            key('j'),
            key('I'),
            key('f'),
            key('o'),
            key('o'),
            esc(),
        ] {
            drive(&mut engine, &mut buf, &mut history, k);
        }
        assert_eq!(buf.text(), "fooa\nfooa\nfooa");
        assert_eq!(engine.mode(), Mode::Normal);

        // One `u` undoes the whole block insert — the first row's own
        // Insert session and its replay onto the other rows are not two
        // separate committed steps.
        let before = history.undo().expect("one committed undo group");
        assert!(
            history.undo().is_none(),
            "the whole <C-v>jjIfoo<Esc> is a single undo group"
        );
        buf = VecBuffer::from_text(&before);
        assert_eq!(buf.text(), "a\na\na");
    }

    #[test]
    fn block_insert_replay_moves_bracket_marks_across_the_whole_block() {
        // `<C-v>jjIfoo<Esc>` — the replay onto rows 2 and 3 goes through
        // its own `TrackedBuffer`, so `` `] `` moves to the *last* row's
        // own edit instead of staying wherever the first row's own Insert
        // session left it, while `` `[ `` keeps naming the block's
        // top-left corner.
        let mut buf = VecBuffer::from_text("a\na\na");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        for k in [
            ctrl('v'),
            key('j'),
            key('j'),
            key('I'),
            key('f'),
            key('o'),
            key('o'),
            esc(),
        ] {
            engine.handle_key_mod(&mut buf, &ctx, k.0, k.1);
        }
        assert_eq!(buf.text(), "fooa\nfooa\nfooa");

        assert_eq!(
            engine.resolve_mark('['),
            Some(Pos::new(0, 0)),
            "`[` still names the block's own top-left corner"
        );
        let close = engine.resolve_mark(']').expect("`]` set after an insert");
        assert_eq!(
            close.line, 2,
            "`]` spans the whole block through the replay, not just the first row"
        );
    }

    #[test]
    fn block_append_pads_a_short_top_row_without_shifting_a_longer_row() {
        // `:h v_b_A`: a block from a short top row still appends every
        // row at the block's own right display column — padding the top
        // row out to it, never clamping every *other* row down to the top
        // row's own (short) length.
        let mut buf = VecBuffer::from_text("ab\nabcdefgh");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.move_to(Pos::new(0, 1));
        for k in [
            ctrl('v'),
            key('j'),
            key('l'),
            key('l'),
            key('l'),
            key('l'),
            key('A'),
            key('X'),
            esc(),
        ] {
            engine.handle_key_mod(&mut buf, &ctx, k.0, k.1);
        }
        assert_eq!(buf.text(), "ab    X\nabcdefXgh");
    }

    #[test]
    fn block_insert_left_edge_maps_per_row_not_from_the_top_rows_tab() {
        // `:h v_b_I`: a tab on the top row shifts where that row's own
        // display column lands, but must not shift a different, tab-free
        // row's own left edge along with it.
        let mut buf = VecBuffer::from_text("a\tbcdef\nghijklmnop");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();
        engine.move_to(Pos::new(0, 2));
        for k in [ctrl('v'), key('j'), key('I'), key('X'), esc()] {
            engine.handle_key_mod(&mut buf, &ctx, k.0, k.1);
        }
        assert_eq!(buf.text(), "a\tXbcdef\nghijklmnXop");
    }

    #[test]
    fn escape_in_visual_mode_cancels_a_pending_search_but_stays_in_visual() {
        // `:h /<Esc>`: cancelling a search mid-type from Visual mode only
        // cancels the search — it does not also leave Visual, and it does
        // not leave `pending_search` behind to swallow later keys.
        let mut buf = VecBuffer::from_text("ab\ncd\nef");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('/'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('a'), Modifiers::default());
        assert!(engine.pending_search.is_some());

        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );
        assert_eq!(engine.mode(), Mode::Visual(VisualKind::Char));
        assert!(engine.pending_search.is_none());

        // The key right after cancelling the search is a plain motion
        // again, not more search text.
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        assert_eq!(engine.primary_pos(), Pos::new(1, 0));
    }

    #[test]
    fn escape_in_visual_mode_clears_pending_state_instead_of_leaking_it() {
        // `vf<Esc>` must not leave `visual_pending = Find` behind for the
        // next Visual session's first key to be eaten by, and `v3<Esc>j`
        // must not let the stale count move `j` three lines.
        let mut buf = VecBuffer::from_text("a\na\na\na\na");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('f'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(engine.visual_pending, Pending::None);

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('3'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );
        assert_eq!(engine.pending_count, None);

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        assert_eq!(
            engine.primary_pos(),
            Pos::new(1, 0),
            "no leaked count from the cancelled v3<Esc> moves this j more than one line"
        );
    }

    #[test]
    fn visual_ctrl_a_lands_on_the_selections_own_start() {
        // `Vjj<C-a>` on `1/1/1` — every kind lands the cursor back at the
        // selection's own start (`:h v_CTRL-A`), not wherever the last
        // row's own `addsub_on_line` call left it.
        let mut buf = VecBuffer::from_text("1\n1\n1");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('V'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Char('a'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );

        assert_eq!(buf.text(), "2\n2\n2");
        assert_eq!(engine.primary_pos(), Pos::new(0, 0));
    }

    /// `vj<C-d>` — this issue's own Visual-mode regression row: `Ctrl-D`
    /// scrolls (and moves the selection's `head` along with it, same as
    /// any other motion here), it never deletes the selection the way a
    /// bare `d` falling through to its unmodified binding would.
    #[test]
    fn vj_ctrl_d_scrolls_instead_of_deleting() {
        let lines: Vec<String> = (0..80).map(|n| n.to_string()).collect();
        let mut buf = VecBuffer::from_text(&lines.join("\n"));
        let mut engine = VimEngine::new();
        let ctx = HostContext {
            viewport_rows: 20,
            ..HostContext::default()
        };
        let before = buf.text();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('j'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Char('d'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );

        assert_eq!(buf.text(), before, "Ctrl-D must never delete the selection");
        assert!(
            matches!(engine.mode(), Mode::Visual(_)),
            "Ctrl-D stays in Visual mode"
        );
        assert!(engine.scroll_top() > 0, "Ctrl-D still scrolls the viewport");
    }

    /// `v<C-c>` — this issue's own Visual-mode regression row: `Ctrl-C`
    /// leaves Visual mode the same way `<Esc>` does, rather than falling
    /// through to `c`'s unmodified change-selection binding.
    #[test]
    fn v_ctrl_c_leaves_visual_instead_of_changing() {
        let mut buf = VecBuffer::from_text("abc");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Char('c'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );

        assert_eq!(buf.text(), "abc");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    /// `vr<C-d>` — `Ctrl-D` while `r` is waiting for its replacement
    /// character cancels the replace the same way every other pending
    /// Visual state does, rather than replacing the whole selection with
    /// the chord's own letter.
    #[test]
    fn vr_ctrl_d_cancels_replace_without_editing() {
        let mut buf = VecBuffer::from_text("abc");
        let mut engine = VimEngine::new();
        let ctx = HostContext::default();

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('l'), Modifiers::default());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), Modifiers::default());
        engine.handle_key_mod(
            &mut buf,
            &ctx,
            Key::Char('d'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );

        assert_eq!(buf.text(), "abc");
        assert!(matches!(engine.mode(), Mode::Visual(_)));
    }

    /// macOS Option composing a printable character (`alt` set, no `cmd`)
    /// and Windows AltGr composing one (`ctrl`+`alt` together) must still
    /// run as that character's own unmodified Visual-mode binding — `{`
    /// still moves by paragraph — rather than being swallowed.
    #[test]
    fn alt_composed_punctuation_still_moves_by_paragraph_in_visual_mode() {
        for mods in [
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                ctrl: true,
                alt: true,
                ..Modifiers::default()
            },
        ] {
            let mut buf = VecBuffer::from_text("a\n\nb\n\nc");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('}'), mods);
            assert_eq!(
                engine.selections().primary().head,
                Pos::new(1, 0),
                "{mods:?}+'}}' must still move by paragraph, not be swallowed"
            );
        }
    }

    /// Every `Ctrl`/`Alt`/`Cmd` + printable key in Visual mode either has a
    /// binding already exercised elsewhere in this module, or leaves text
    /// and the selection's mode untouched — mirrors
    /// `crate::engine::tests::unbound_modifier_chords_in_normal_mode_never_edit_or_change_mode`.
    #[test]
    fn unbound_modifier_chords_in_visual_mode_never_edit() {
        // `c`/`[` leave Visual (Escape's own spelling) — bound, excluded.
        const CTRL_BOUND: &[char] = &['v', 'a', 'x', 'd', 'u', 'f', 'b', 'e', 'y', 'c', '['];
        let printable: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();

        for &mods in &[
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                cmd: true,
                ..Modifiers::default()
            },
        ] {
            for &c in &printable {
                if mods.ctrl && CTRL_BOUND.contains(&c) {
                    continue;
                }
                let mut buf = VecBuffer::from_text("abc");
                let ctx = HostContext::default();
                let mut engine = VimEngine::new();
                engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), Modifiers::default());
                engine.handle_key_mod(&mut buf, &ctx, Key::Char(c), mods);
                assert_eq!(
                    buf.text(),
                    "abc",
                    "{mods:?}+{c:?} edited the buffer in Visual mode"
                );
                assert!(
                    matches!(engine.mode(), Mode::Visual(_)),
                    "{mods:?}+{c:?} left Visual mode"
                );
            }
        }
    }
}
