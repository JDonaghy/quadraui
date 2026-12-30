//! Insert and Replace mode: entry (`i I a A o O gi gI`, `R`), the editing
//! keys typed while in either (`<BS> <Del> Ctrl-W Ctrl-U Ctrl-H Ctrl-T
//! Ctrl-D Ctrl-R{reg} Ctrl-A Ctrl-@ Ctrl-V{char} Ctrl-K{digraph}
//! Ctrl-O{cmd} Ctrl-E Ctrl-Y Ctrl-G{u,U}`, the arrows), and the host hooks
//! their grammar reads
//! ([`HostContext::resolve_autoindent`], [`HostContext::resolve_abbrev_lookup`],
//! [`HostContext::resolve_before_insert_char`] (autopairs, run just before a
//! literal character lands) and [`HostContext::resolve_completion_trigger`]
//! (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`); a completion-trigger key falls back to
//! [`Effect::HostCommand`] when no host hook claims it, since this crate
//! owns no completion engine of its own). `Ctrl-R{reg}` reads the same
//! [`RegisterStore`] every other register read goes through (`reg`, passed
//! down from [`crate::engine::VimEngine::handle_key_mod_with_registers`]),
//! not a host callback — a register an operator filled earlier in the same
//! session is visible to it.
//!
//! A session's typed keys are recorded (see [`InsertState`]) for the count
//! given to its entry key (`3ix<Esc>` inserts `x` three times) —
//! `.`'s own repeat is a generic keystroke replay owned by
//! [`crate::repeat`], which treats the whole entry key plus this session's
//! typed keys plus `<Esc>` as one recorded command, the same as any other.
//! A buffer edit `before_insert_char`/`completion_trigger` makes lands
//! inside the same keystroke's dispatch, so it folds into that same
//! recording with no special-casing: `.` replaying the triggering key
//! calls the hook again, live, at the new cursor, the same as it re-types
//! a plain character. The count repeat is cancelled by an arrow key during
//! the session — Vim can't safely re-expand a session whose cursor moved
//! around inside it — which also closes the session's undo group early
//! ([`Effect::UndoGroupEnd`]) and opens a fresh one, so edits typed after
//! the arrow still end up inside a group `<Esc>` can close.

use std::collections::HashMap;

use quadraui_text::{
    Edit, Effect, Key, Modifiers, NamedKey, Pos, Range, RegisterStore, TextBuffer,
};

use crate::digraphs;
use crate::engine::{self, HostContext, Mode, VimEngine};
use crate::motion;

// ---------------------------------------------------------------------
// Entry.
// ---------------------------------------------------------------------

/// Which Normal-mode command opened the current Insert session — how
/// [`enter_insert`] positions the cursor, and what `.` re-enters with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    /// `i`: insert before the cursor.
    I,
    /// `I`: insert before the line's first non-blank.
    UpperI,
    /// `a`: insert after the cursor.
    A,
    /// `A`: insert after the line's last character.
    UpperA,
    /// `o`: open a new line below and insert on it.
    O,
    /// `O`: open a new line above and insert on it.
    UpperO,
}

/// How a session was entered — what a counted or `.`-repeated session
/// re-runs instead of always behaving like `i` ([`EntryKind`] for
/// Insert's own commands; Replace (`R`/`gR`) has no `EntryKind` of its
/// own, so this carries that case too, with whether it's the `gR` form:
/// Virtual Replace mode (`:h gR`), which expands a `<Tab>` under the
/// cursor to its full screen width before overwriting it, the same way
/// Insert mode's own `<Tab>` does, instead of overwriting it as a single
/// character the way plain `R` does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionEntry {
    Insert(EntryKind),
    Replace { virtual_replace: bool },
}

impl SessionEntry {
    fn is_replace(self) -> bool {
        matches!(self, SessionEntry::Replace { .. })
    }

    fn is_virtual_replace(self) -> bool {
        matches!(
            self,
            SessionEntry::Replace {
                virtual_replace: true
            }
        )
    }
}

/// One Insert/Replace session's transient state: multi-key input waiting
/// for its next key, the keys typed so far, and whether an arrow key broke
/// the count/`.`-repeat.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InsertState {
    entry: SessionEntry,
    count: usize,
    recorded: Vec<(Key, Modifiers)>,
    broken: bool,
    undo_group_open: bool,
    /// The line and exact text an autoindent inserted, while the line
    /// still holds nothing else — cleared the moment anything else
    /// changes it. If still set when the line is left (another `<CR>`, or
    /// `<Esc>`), that whitespace-only indent is removed (`:h 'autoindent'`).
    pending_autoindent: Option<(usize, String)>,
    /// Set right after a literal `0`/`^` is typed, for `Ctrl-D`'s
    /// `0 Ctrl-D`/`^ Ctrl-D` — undo that placeholder before shifting.
    zero_caret_marker: bool,
    pending: Pending,
    /// Replace mode's undo stack: one entry per typed character, in
    /// typing order, popped by `<BS>`.
    replace_stack: Vec<ReplaceUndo>,
    /// Text actually inserted this session (what `Ctrl-A`/`Ctrl-@`
    /// reinsert next time).
    typed_text: String,
    /// Where the cursor was when this session began — `Ctrl-U`'s first
    /// press deletes back to here before falling back to the indent
    /// (`:h i_CTRL-U`).
    session_start: Pos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplaceUndo {
    /// Overwrote a character that was there — restore it.
    Char(Option<char>),
    /// `<CR>` split the line — rejoin on undo.
    Newline,
    /// `gR` expanded a `<Tab>` under the cursor into this many spaces and
    /// overwrote the first — collapse them all back into the one `<Tab>`
    /// they came from.
    Tab(usize),
}

/// Multi-key input mid-session, waiting for its next key(s).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    None,
    /// `Ctrl-O{cmd}`: hands keys to Normal mode until one full command
    /// completes, then returns here.
    OneShotNormal,
    /// `Ctrl-V`, about to read what follows.
    CtrlV,
    /// `Ctrl-V` reading a decimal/hex code point.
    CtrlVCode {
        collected: String,
        needed: usize,
        radix: u32,
    },
    /// `Ctrl-K{digraph}`, having read 0 or 1 of its two characters.
    CtrlK {
        first: Option<char>,
    },
    /// `Ctrl-X`, waiting for the completion sub-command.
    CtrlX,
    /// `Ctrl-R`, waiting for the register letter.
    RegisterWait,
    /// `Ctrl-G`, waiting for `u`/`U` (`i_CTRL-G_u`); any other key is
    /// swallowed, same as an unrecognised `Ctrl-X` sub-command.
    CtrlG,
}

impl InsertState {
    fn new(entry: SessionEntry, count: usize, session_start: Pos) -> Self {
        Self {
            entry,
            count,
            recorded: Vec::new(),
            broken: false,
            undo_group_open: true,
            pending_autoindent: None,
            zero_caret_marker: false,
            pending: Pending::None,
            replace_stack: Vec::new(),
            typed_text: String::new(),
            session_start,
        }
    }
}

/// Where `kind` positions the cursor for `i`/`I`/`a`/`A`, relative to
/// `pos` — `o`/`O` open a new line instead ([`insert_open_line`]), so
/// they aren't covered here. Shared by a fresh entry key and `.`'s
/// re-entry, so both apply the same rule (`:h .`: `.` re-enters with the
/// original command, not always `i`).
fn entry_target<B: TextBuffer>(buf: &B, kind: EntryKind, pos: Pos) -> Pos {
    match kind {
        EntryKind::I => pos,
        EntryKind::UpperI => motion::first_non_blank(buf, pos.line),
        EntryKind::A => Pos::new(pos.line, (pos.col + 1).min(buf.line_len(pos.line))),
        EntryKind::UpperA => Pos::new(pos.line, buf.line_len(pos.line)),
        EntryKind::O | EntryKind::UpperO => pos,
    }
}

/// `i`/`I`/`a`/`A`/`o`/`O` with `count` (the Normal-mode count prefix,
/// `3` in `3ix<Esc>` — defaulted to `1` by the caller).
pub(crate) fn enter_insert<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    kind: EntryKind,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    match kind {
        EntryKind::O => return open_line(engine, buf, ctx, pos.line, true, count),
        EntryKind::UpperO => return open_line(engine, buf, ctx, pos.line, false, count),
        _ => {}
    }
    let target = entry_target(buf, kind, pos);
    begin_session(engine, target, SessionEntry::Insert(kind), count)
}

/// `gi`/`gI`: insert at an explicit `target` position (where `gi`/`gI`
/// computed it already needs no buffer edit, unlike `o`/`O`). Recorded as
/// a plain `i`-style entry for `.`'s purposes: `.` after `gi`/`gI`
/// continues typing from the cursor, the same as `.` after `i`.
pub(crate) fn enter_insert_at<B: TextBuffer>(
    engine: &mut VimEngine,
    _buf: &mut B,
    _ctx: &HostContext,
    target: Pos,
    count: usize,
) -> Vec<Effect> {
    begin_session(engine, target, SessionEntry::Insert(EntryKind::I), count)
}

/// Registers `indent` on `line` as the just-entered session's own
/// [`InsertState::pending_autoindent`], for a caller (`cc`/`S`'s
/// [`crate::operator_change::change_lines`]) that kept it itself rather
/// than through [`insert_open_line`] — same cleanup `open_line`
/// registers for `o`/`O`: `<Esc>` with nothing else typed removes it
/// again (`:h 'autoindent'`). A no-op once `indent` is empty, or with no
/// session open to register it against.
pub(crate) fn remember_pending_autoindent(engine: &mut VimEngine, line: usize, indent: String) {
    if indent.is_empty() {
        return;
    }
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = Some((line, indent));
    }
}

/// `R` with `count`.
pub(crate) fn enter_replace<B: TextBuffer>(
    engine: &mut VimEngine,
    _buf: &mut B,
    _ctx: &HostContext,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    begin_session(
        engine,
        pos,
        SessionEntry::Replace {
            virtual_replace: false,
        },
        count,
    )
}

/// `gR` with `count` — Virtual Replace mode (`:h gR`).
pub(crate) fn enter_virtual_replace<B: TextBuffer>(
    engine: &mut VimEngine,
    _buf: &mut B,
    _ctx: &HostContext,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    begin_session(
        engine,
        pos,
        SessionEntry::Replace {
            virtual_replace: true,
        },
        count,
    )
}

fn begin_session(
    engine: &mut VimEngine,
    target: Pos,
    entry: SessionEntry,
    count: usize,
) -> Vec<Effect> {
    engine.set_primary_cursor(target);
    engine.curswant = None;
    engine.mode = if entry.is_replace() {
        Mode::Replace
    } else {
        Mode::Insert
    };
    engine.insert = Some(InsertState::new(entry, count.max(1), target));
    vec![
        Effect::UndoGroupBegin,
        Effect::mode_changed(engine.mode.id()),
    ]
}

/// The shared edit behind `o`/`O`: inserts a new, empty line below/above
/// `line`, auto-indented from its current text
/// ([`HostContext::resolve_autoindent`]), and moves the cursor onto it.
/// Returns the new line's number and its indent text, or `None` if the
/// edit failed. Used both for a fresh `o`/`O` entry and for each later
/// repeat of a counted or `.`-repeated one ([`repeat_open_line`],
/// [`reenter`]).
fn insert_open_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    line: usize,
    below: bool,
) -> Option<(usize, String)> {
    let indent = ctx
        .resolve_autoindent(&buf.line(line).unwrap_or_default())
        .unwrap_or_default();
    let (insert_at, text) = if below {
        let mut text = String::from('\n');
        text.push_str(&indent);
        (Pos::new(line, buf.line_len(line)), text)
    } else {
        // Inserting the indent *before* the `\n` keeps the original line
        // intact, pushed down to the next line; the other order would
        // instead splice the indent onto the front of it.
        let mut text = indent.clone();
        text.push('\n');
        (Pos::new(line, 0), text)
    };
    if buf.apply(Edit::insert(insert_at, text)).is_err() {
        return None;
    }
    let new_line = if below { line + 1 } else { line };
    engine.set_primary_cursor(Pos::new(new_line, indent.chars().count()));
    Some((new_line, indent))
}

/// `o`/`O`: opens a new, empty line below/above `line` and starts a
/// session on it, auto-indented from `line`'s current text.
fn open_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    line: usize,
    below: bool,
    count: usize,
) -> Vec<Effect> {
    let kind = if below {
        EntryKind::O
    } else {
        EntryKind::UpperO
    };
    let Some((new_line, indent)) = insert_open_line(engine, buf, ctx, line, below) else {
        return Vec::new();
    };
    let target = Pos::new(new_line, indent.chars().count());
    let effects = begin_session(engine, target, SessionEntry::Insert(kind), count);
    if let Some(state) = engine.insert.as_mut() {
        if !indent.is_empty() {
            state.pending_autoindent = Some((new_line, indent));
        }
    }
    effects
}

/// Opens another autoindented line for the next repeat of a counted
/// `o`/`O` session (`3ofoo<Esc>`), reusing [`insert_open_line`]'s edit —
/// unlike [`open_line`], the session already exists, so this only updates
/// its `pending_autoindent`.
fn repeat_open_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    below: bool,
) {
    let line = engine.primary_pos().line;
    let Some((new_line, indent)) = insert_open_line(engine, buf, ctx, line, below) else {
        return;
    };
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = if indent.is_empty() {
            None
        } else {
            Some((new_line, indent))
        };
    }
}

/// Upper bound, in bytes, on the text one counted Insert/Replace session's
/// repeat (`times` in `3ix<Esc>`) may generate — a huge typed count
/// (`99999999999999999999ix<Esc>`) otherwise replays the session's own
/// recorded keys that many times, which either spins for an effectively
/// unbounded time or grows the buffer without limit, the same hazard
/// `operator::MAX_PUT_LEN` guards against for a huge paste. This is this
/// module's own backstop against that, reported back as a message rather
/// than silently clamping the count or letting the process hang.
const MAX_REPLAY_LEN: usize = 100_000_000;

/// Whether replaying a pass that types `typed_len` bytes, `times` total
/// times, would stay within [`MAX_REPLAY_LEN`] — `saturating_mul` so an
/// already-huge `times` (already saturated while it was typed a digit at a
/// time) compares cleanly instead of overflowing. `typed_len` is floored to
/// `1` so a session that typed no text at all (an entry immediately closed
/// by `<Esc>`, or one that only moved the cursor) is still bounded by
/// `times` alone, rather than treating it as free to replay indefinitely.
fn replay_fits(typed_len: usize, times: usize) -> bool {
    typed_len.max(1).saturating_mul(times) <= MAX_REPLAY_LEN
}

/// Replays `keys` for `times - 1` more repeats beyond the one already
/// applied (live, by the time `<Esc>` runs), reopening a new autoindented
/// line before each one when `entry` is `o`/`O` — a plain `i`/`a`/`A`
/// repeat instead just continues typing wherever the previous one left the
/// cursor.
fn replay_repeats<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    entry: SessionEntry,
    times: usize,
    keys: &[(Key, Modifiers)],
) {
    let is_replace = entry.is_replace();
    let open_below = match entry {
        SessionEntry::Insert(EntryKind::O) => Some(true),
        SessionEntry::Insert(EntryKind::UpperO) => Some(false),
        _ => None,
    };
    for _ in 1..times {
        if let Some(below) = open_below {
            repeat_open_line(engine, buf, ctx, below);
        }
        for (key, mods) in keys {
            apply_typed_key(engine, buf, ctx, reg, key.clone(), *mods, is_replace);
        }
    }
}

/// Replays one recorded key for [`replay_repeats`]'s own further repeats
/// (`3ix<Esc>`'s second and third pass), returning only the undo-group
/// effects it produced (an arrow key's `UndoGroupEnd` + `UndoGroupBegin`
/// split) so each pass keeps the same undo grouping the first one had.
fn apply_typed_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
    is_replace: bool,
) -> Vec<Effect> {
    let effects = if is_replace {
        type_replace_key(engine, buf, ctx, reg, key, mods)
    } else {
        type_insert_key(engine, buf, ctx, reg, key, mods)
    };
    effects
        .into_iter()
        .filter(|e| matches!(e, Effect::UndoGroupBegin | Effect::UndoGroupEnd))
        .collect()
}

// ---------------------------------------------------------------------
// Per-key dispatch (live — records keys for the session's own count
// repeat at `<Esc>`; `crate::engine::VimEngine::handle_key_mod_with_registers`
// separately records every key for `.`, see `crate::repeat`).
// ---------------------------------------------------------------------

pub(crate) fn handle_insert_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if is_escape_chord(&key, mods) {
        return end_session(engine, buf, ctx, reg);
    }
    if one_shot_active(engine) {
        return run_one_shot(engine, buf, ctx, reg, key);
    }
    if is_ctrl_at(engine, &key, mods) {
        reinsert(engine, buf, engine.last_inserted_text.clone());
        return end_session(engine, buf, ctx, reg);
    }
    if let Some(state) = engine.insert.as_mut() {
        state.recorded.push((key.clone(), mods));
    }
    type_insert_key(engine, buf, ctx, reg, key, mods)
}

pub(crate) fn handle_replace_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if is_escape_chord(&key, mods) {
        return end_session(engine, buf, ctx, reg);
    }
    if one_shot_active(engine) {
        return run_one_shot(engine, buf, ctx, reg, key);
    }
    if is_ctrl_at(engine, &key, mods) {
        reinsert(engine, buf, engine.last_inserted_text.clone());
        return end_session(engine, buf, ctx, reg);
    }
    if let Some(state) = engine.insert.as_mut() {
        state.recorded.push((key.clone(), mods));
    }
    type_replace_key(engine, buf, ctx, reg, key, mods)
}

/// `<Esc>`, or its other spellings `Ctrl-C` (`:h i_CTRL-C`) and `Ctrl-[`
/// (`:h i_CTRL-[`) — every one of them ends an Insert/Replace session the
/// same way.
fn is_escape_chord(key: &Key, mods: Modifiers) -> bool {
    matches!(key, Key::Named(NamedKey::Escape))
        || (mods.ctrl && matches!(key, Key::Char('c' | '[')))
}

fn one_shot_active(engine: &VimEngine) -> bool {
    matches!(
        engine.insert.as_ref().map(|s| &s.pending),
        Some(Pending::OneShotNormal)
    )
}

/// `Ctrl-@`: Vim's own special case, not a key that can be replayed —
/// reinserts the previous session's text and ends this one immediately.
/// Intercepted here, before the key is recorded, so it never reaches
/// [`ctrl_char`] (and so never ends up in a counted or `.`-repeated
/// session's keys, which would otherwise call [`end_session`] again
/// while the first call is still replaying, recursing without end).
/// While a multi-key sequence (`Ctrl-V`, `Ctrl-K`, `Ctrl-R`, `Ctrl-X`) is
/// waiting for its next key, `Ctrl-@` is that key, not this command, so it
/// is left to [`continue_pending`] (`Ctrl-V Ctrl-@` inserts `@` literally).
fn is_ctrl_at(engine: &VimEngine, key: &Key, mods: Modifiers) -> bool {
    let no_pending = engine
        .insert
        .as_ref()
        .is_none_or(|s| matches!(s.pending, Pending::None));
    no_pending && mods.ctrl && matches!(key, Key::Char('@'))
}

/// `Ctrl-O{cmd}`'s one key: feeds `key` to Normal mode's own dispatcher
/// (through `reg`, the same register store the surrounding Insert session
/// is otherwise not using, so a `y`/`d` typed earlier through that store
/// is still visible to a `p` run this way), returning to Insert/Replace
/// once that leaves no pending prefix or count behind — i.e. once one
/// whole command has run.
fn run_one_shot<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
) -> Vec<Effect> {
    let is_dollar = matches!(key, Key::Char('$'));
    let line_before = engine.primary_pos().line;
    let is_put = matches!(key, Key::Char('p' | 'P'));
    let effects = engine.handle_normal_key(buf, ctx, reg, key, Modifiers::default());
    if is_dollar
        || (is_put
            && effects.contains(&Effect::UndoGroupBegin)
            && engine.primary_pos().line == line_before)
    {
        // `:h i_CTRL-O`: `Ctrl-O $` leaves the cursor after the last
        // character (as `A` would), not on it, so insertion still appends.
        // `Ctrl-O p`/`Ctrl-O P` have the same documented quirk for a
        // same-line (charwise) paste that actually pasted something — the
        // cursor ends up one column further right than a plain Normal
        // `p`/`P` would leave it, which is what makes `<Esc>`'s own "step
        // one left" land back on the pasted text's last character.
        let pos = engine.primary_pos();
        engine.set_primary_cursor(Pos::new(pos.line, pos.col + 1));
    }
    if engine.pending_count.is_none() && !engine.has_normal_pending() {
        if let Some(state) = engine.insert.as_mut() {
            state.pending = Pending::None;
        }
    }
    Vec::new()
}

// ---------------------------------------------------------------------
// Session end (`<Esc>`) and `.`.
// ---------------------------------------------------------------------

fn end_session<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
) -> Vec<Effect> {
    let Some(state) = engine.insert.clone() else {
        return Vec::new();
    };
    let is_replace = state.entry.is_replace();
    if !is_replace {
        let kw = motion::Keyword::parse(&ctx.iskeyword);
        maybe_expand_abbrev(engine, buf, ctx, &kw);
    }
    let repeats = if state.broken { 1 } else { state.count };
    let mut effects = Vec::new();
    if replay_fits(state.typed_text.len(), repeats) {
        replay_repeats(engine, buf, ctx, reg, state.entry, repeats, &state.recorded);
    } else {
        effects.push(Effect::Message(format!(
            "insert repeat of {repeats} would exceed the {MAX_REPLAY_LEN}-byte limit; repeat cancelled"
        )));
    }
    strip_stale_autoindent(engine, buf);
    if let Some(state) = engine.insert.as_ref() {
        if state.undo_group_open {
            effects.push(Effect::UndoGroupEnd);
        }
    }
    engine.last_inserted_text = engine
        .insert
        .as_ref()
        .map(|s| s.typed_text.clone())
        .unwrap_or_default();
    engine.last_insert_left_pos = Some(engine.primary_pos());
    engine.insert = None;
    engine.mode = Mode::Normal;
    engine.clamp_cursor_to_normal(buf);
    effects.push(Effect::mode_changed(engine.mode.id()));
    effects
}

// ---------------------------------------------------------------------
// Insert mode's own keys.
// ---------------------------------------------------------------------

fn type_insert_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if let Some(effects) = continue_pending(engine, buf, ctx, reg, &key, false) {
        return effects;
    }
    let mut effects = Vec::new();
    match key {
        Key::Named(NamedKey::Left) => effects = move_horizontal(engine, buf, -1),
        Key::Named(NamedKey::Right) => effects = move_horizontal(engine, buf, 1),
        Key::Named(NamedKey::Up) => {
            effects = break_session(engine);
            engine.move_v(buf, ctx, 1, false);
        }
        Key::Named(NamedKey::Down) => {
            effects = break_session(engine);
            engine.move_v(buf, ctx, 1, true);
        }
        Key::Named(NamedKey::Home) => {
            engine.set_primary_cursor(Pos::new(engine.primary_pos().line, 0))
        }
        Key::Named(NamedKey::End) => {
            let pos = engine.primary_pos();
            engine.set_primary_cursor(Pos::new(pos.line, buf.line_len(pos.line)));
        }
        Key::Named(NamedKey::Backspace) => backspace(engine, buf, ctx),
        Key::Named(NamedKey::Delete) => delete_forward_char(engine, buf),
        Key::Named(NamedKey::Enter) => newline(engine, buf, ctx),
        Key::Named(NamedKey::Tab) => insert_tab(engine, buf, ctx),
        // Windows AltGr reaches here as `Ctrl`+`Alt` together
        // (`engine::is_composed_text`'s own doc) — excluded so its composed
        // character (an umlaut, `{`, `@`, …) falls through to the literal
        // arm below instead of `ctrl_char`'s own Ctrl-bound verbs.
        Key::Char(c) if mods.ctrl && !engine::is_composed_text(&key, mods) => {
            return ctrl_char(engine, buf, ctx, c)
        }
        // `Alt`/`Cmd` have no Insert-mode bindings of their own — held
        // alongside a character, that character must not be typed as a
        // literal either (`Cmd-S`/`Cmd-V` must not insert `s`/`v`) — unless
        // it's macOS Option composing a printable character of its own
        // (`engine::is_composed_text`), which must still type normally.
        Key::Char(_) if engine::is_unbound_chord(&key, mods) => {}
        Key::Char(c) => insert_literal(engine, buf, ctx, c),
        _ => {}
    }
    mark_zero_caret(engine, &key, mods);
    effects
}

/// Arrow keys (and only arrow keys) break the session's count/`.`-repeat
/// and close its undo group early — then reopen a fresh one, so
/// whatever's typed after the arrow still ends up inside a group
/// `<Esc>` can close, rather than one the host never hears the end of.
fn break_session(engine: &mut VimEngine) -> Vec<Effect> {
    let Some(state) = engine.insert.as_mut() else {
        return Vec::new();
    };
    state.broken = true;
    if state.undo_group_open {
        vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin]
    } else {
        Vec::new()
    }
}

fn move_horizontal<B: TextBuffer>(engine: &mut VimEngine, buf: &B, delta: isize) -> Vec<Effect> {
    let effects = break_session(engine);
    let pos = engine.primary_pos();
    let max_col = buf.line_len(pos.line);
    let col = if delta < 0 {
        pos.col.saturating_sub(1)
    } else {
        (pos.col + 1).min(max_col)
    };
    engine.set_primary_cursor(Pos::new(pos.line, col));
    effects
}

fn insert_literal<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, c: char) {
    let kw = motion::Keyword::parse(&ctx.iskeyword);
    if motion::utf_class(c, &kw) != 2 {
        maybe_expand_abbrev(engine, buf, ctx, &kw);
    }
    // `HostHooks::before_insert_char`'s autopairs seam: an autopairs host
    // edits `buf` itself (a matching closer alongside `c`, or nothing at
    // all to skip over one already there) and reports back the cursor
    // position that edit leaves, in place of this crate's own literal
    // insert — landed inside this same keystroke's dispatch, so a later
    // `.` replaying the key that triggered it calls the hook again, live,
    // at the new cursor, rather than needing its own replay logic.
    let pos = engine.primary_pos();
    match ctx.resolve_before_insert_char(buf, pos, c) {
        Some(new_pos) => engine.set_primary_cursor(new_pos),
        None => engine.insert_char(buf, c),
    }
    if let Some(state) = engine.insert.as_mut() {
        state.typed_text.push(c);
        state.pending_autoindent = None;
    }
}

/// [`HostContext::resolve_abbrev_lookup`]'s trigger: right before a
/// non-keyword character (this fn's caller) or a session boundary
/// (`<CR>`/`<Esc>`) would otherwise land next to the word just typed,
/// looks it up and, if it names an abbreviation, replaces it with the
/// expansion in place. A `Ctrl-V`-escaped character never reaches here
/// (it inserts through its own path), which is what suppresses expansion
/// right after one.
fn maybe_expand_abbrev<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    kw: &motion::Keyword,
) {
    let pos = engine.primary_pos();
    let chars: Vec<char> = buf.line(pos.line).unwrap_or_default().chars().collect();
    if pos.col == 0 || pos.col > chars.len() {
        return;
    }
    let last_class = motion::utf_class(chars[pos.col - 1], kw);
    if last_class == 0 {
        return;
    }
    let mut start = pos.col;
    while start > 0 && motion::utf_class(chars[start - 1], kw) == last_class {
        start -= 1;
    }
    let word: String = chars[start..pos.col].iter().collect();
    let Some(expansion) = ctx.resolve_abbrev_lookup(&word) else {
        return;
    };
    let from = Pos::new(pos.line, start);
    if buf.apply(Edit::delete(Range::new(from, pos))).is_err() {
        return;
    }
    if buf.apply(Edit::insert(from, expansion.clone())).is_err() {
        return;
    }
    engine.set_primary_cursor(Pos::new(pos.line, start + expansion.chars().count()));
}

fn newline<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    // The new line's indent is computed from the line's content *before*
    // this `<CR>` strips a previous, still-untyped autoindent off it (an
    // immediately repeated `<CR>` keeps indenting from the original line,
    // even though the line it's leaving ends up empty).
    let kw = motion::Keyword::parse(&ctx.iskeyword);
    maybe_expand_abbrev(engine, buf, ctx, &kw);

    let pos_before = engine.primary_pos();
    let indent_source = buf.line(pos_before.line).unwrap_or_default().into_owned();
    let indent = ctx.resolve_autoindent(&indent_source).unwrap_or_default();

    strip_stale_autoindent(engine, buf);
    let pos = engine.primary_pos();
    let line_text = buf.line(pos.line).unwrap_or_default().into_owned();
    let chars: Vec<char> = line_text.chars().collect();
    let remainder: String = chars
        .get(pos.col..)
        .unwrap_or(&[])
        .iter()
        .skip_while(|c| **c == ' ' || **c == '\t')
        .collect();

    let delete_to = Pos::new(pos.line, chars.len());
    if pos.col < delete_to.col && buf.apply(Edit::delete(Range::new(pos, delete_to))).is_err() {
        return;
    }
    let mut text = String::from('\n');
    text.push_str(&indent);
    text.push_str(&remainder);
    if buf.apply(Edit::insert(pos, text)).is_err() {
        return;
    }
    let new_line = pos.line + 1;
    let new_col = indent.chars().count();
    engine.set_primary_cursor(Pos::new(new_line, new_col));
    if let Some(state) = engine.insert.as_mut() {
        state.typed_text.push('\n');
        state.typed_text.push_str(&indent);
        state.pending_autoindent = if indent.is_empty() && remainder.is_empty() {
            None
        } else if remainder.is_empty() {
            Some((new_line, indent))
        } else {
            None
        };
    }
}

/// `:h 'autoindent'`: an indent inserted by `<CR>`/`o`/`O` that nothing
/// else was typed onto is removed again when the line is left — another
/// `<CR>`, or (this fn's other call sites) `<Esc>`/session end. Clears
/// the pending autoindent and, if it's still untouched, deletes the
/// line's whitespace-only content.
fn strip_stale_autoindent<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let Some(state) = engine.insert.as_mut() else {
        return;
    };
    let Some((line, indent)) = state.pending_autoindent.take() else {
        return;
    };
    let pos = engine.primary_pos();
    if pos.line != line || pos.col != indent.chars().count() {
        return;
    }
    if buf.line(line).map(|t| t.into_owned()).as_deref() != Some(indent.as_str()) {
        return;
    }
    if buf
        .apply(Edit::delete(Range::new(
            Pos::new(line, 0),
            Pos::new(line, indent.chars().count()),
        )))
        .is_ok()
    {
        engine.set_primary_cursor(Pos::new(line, 0));
    }
}

/// `:h 'softtabstop'`: with `'noexpandtab'`, a `<Tab>` that rounds to a
/// `'softtabstop'`/`'shiftwidth'` stop narrower than `'tabstop'` fills with
/// spaces until a literal `'\t'` from the cursor's current display column
/// would land exactly on that stop — Vim's "it uses a <Tab> if the result is
/// the same as using spaces" ("turns them into tabs once a full tabstop is
/// covered"). Once enough of those space-filled presses accumulate to cover
/// a whole `'tabstop'`, the next press's own `'\t'` jumps the rest of the
/// way, so the run ends up a mix of leading spaces and trailing tabs that
/// [`rounded_backspace_start`] unwinds the same way it was built.
fn insert_tab<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    let pos = engine.primary_pos();
    let vcol = display_col_at_insert(buf, ctx, pos);
    let unit = tab_rounding_unit(buf, ctx, pos);
    let width = unit - vcol % unit;
    if ctx.expandtab {
        for _ in 0..width {
            insert_literal(engine, buf, ctx, ' ');
        }
        return;
    }
    let ts = ctx.tabstop.max(1);
    let tab_width_here = ts - vcol % ts;
    if tab_width_here == width {
        insert_literal(engine, buf, ctx, '\t');
    } else {
        for _ in 0..width {
            insert_literal(engine, buf, ctx, ' ');
        }
    }
}

/// The column interval `<Tab>` rounds up to (and `<BS>` rounds down to,
/// [`rounded_backspace_start`]) at display column `vcol`: `'softtabstop'`
/// when it's non-zero, `'shiftwidth'` when `'smarttab'` is on and every
/// character before `pos` on the line is blank (`:h 'smarttab'`'s "a
/// <Tab> in front of a line"/"a <BS> ... at the start of the line"),
/// `'tabstop'` otherwise.
fn tab_rounding_unit<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> usize {
    if ctx.softtabstop > 0 {
        ctx.softtabstop
    } else if ctx.smarttab && cursor_in_leading_indent(buf, pos) {
        ctx.shiftwidth.max(1)
    } else {
        ctx.tabstop.max(1)
    }
}

/// Whether every character on `pos`'s line before it is blank (space or
/// tab) — Vim's "in front of a line"/"at the start of the line" (`:h
/// 'smarttab'`), including a cursor at column `0`, which is vacuously
/// true.
fn cursor_in_leading_indent<B: TextBuffer>(buf: &B, pos: Pos) -> bool {
    buf.line(pos.line)
        .map(|line| line.chars().take(pos.col).all(|c| c == ' ' || c == '\t'))
        .unwrap_or(true)
}

/// The display column the cursor sits at, for a position that may not
/// name an existing character (unlike [`motion::display_col`], which
/// looks one up) — what a `<Tab>` inserted right there expands against,
/// in Insert mode's own `<Tab>` or `gR`/`r<Tab>`'s tab-width overwrite
/// (`crate::operator_change::replace_chars`).
pub(crate) fn display_col_at_insert<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> usize {
    let mut vcol = 0;
    if let Some(line) = buf.line(pos.line) {
        for c in line.chars().take(pos.col) {
            vcol += if c == '\t' {
                let ts = ctx.tabstop.max(1);
                ts - vcol % ts
            } else {
                (ctx.display_width)(c)
            };
        }
    }
    vcol
}

fn backspace<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    let pos = engine.primary_pos();
    if pos.col > 0 {
        let from = rounded_backspace_start(buf, ctx, pos)
            .unwrap_or_else(|| Pos::new(pos.line, pos.col - 1));
        if buf.apply(Edit::delete(Range::new(from, pos))).is_err() {
            return;
        }
        engine.set_primary_cursor(from);
    } else if pos.line > 0 {
        let prev_len = buf.line_len(pos.line - 1);
        let from = Pos::new(pos.line - 1, prev_len);
        if buf.apply(Edit::delete(Range::new(from, pos))).is_err() {
            return;
        }
        engine.set_primary_cursor(from);
    }
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = None;
    }
}

/// `<BS>`'s start position when [`tab_rounding_unit`]'s rounding applies:
/// the previous `'softtabstop'`/`'shiftwidth'` stop below the cursor's
/// display column, provided every character between there and the cursor
/// is blank (space or tab) — a run of anything else (plain text, or a
/// `'tabstop'`-only stop with nothing special to round to) falls back to
/// `None`, so the caller deletes one character instead.
fn rounded_backspace_start<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Option<Pos> {
    if ctx.softtabstop == 0 && !(ctx.smarttab && cursor_in_leading_indent(buf, pos)) {
        return None;
    }
    let unit = tab_rounding_unit(buf, ctx, pos);
    let vcol = display_col_at_insert(buf, ctx, pos);
    if vcol == 0 {
        return None;
    }
    let target_vcol = ((vcol - 1) / unit) * unit;
    let chars: Vec<char> = buf.line(pos.line).unwrap_or_default().chars().collect();
    let mut col = 0;
    let mut at = 0;
    while col < pos.col && at < target_vcol {
        at += if chars[col] == '\t' {
            let ts = ctx.tabstop.max(1);
            ts - at % ts
        } else {
            (ctx.display_width)(chars[col])
        };
        col += 1;
    }
    if at != target_vcol || chars[col..pos.col].iter().any(|c| *c != ' ' && *c != '\t') {
        return None;
    }
    Some(Pos::new(pos.line, col))
}

fn delete_forward_char<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let pos = engine.primary_pos();
    let line_len = buf.line_len(pos.line);
    if pos.col < line_len {
        let to = Pos::new(pos.line, pos.col + 1);
        let _ = buf.apply(Edit::delete(Range::new(pos, to)));
    } else if pos.line + 1 < buf.line_count() {
        let to = Pos::new(pos.line + 1, 0);
        let _ = buf.apply(Edit::delete(Range::new(pos, to)));
    }
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = None;
    }
}

fn mark_zero_caret(engine: &mut VimEngine, key: &Key, mods: Modifiers) {
    let Some(state) = engine.insert.as_mut() else {
        return;
    };
    state.zero_caret_marker = !mods.ctrl && matches!(key, Key::Char('0') | Key::Char('^'));
}

fn ctrl_char<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    c: char,
) -> Vec<Effect> {
    match c {
        'w' | 'W' => {
            delete_word_back(engine, buf, ctx);
            Vec::new()
        }
        'u' | 'U' => {
            delete_to_indent_or_start(engine, buf, ctx);
            Vec::new()
        }
        'h' | 'H' => {
            backspace(engine, buf, ctx);
            Vec::new()
        }
        't' | 'T' => {
            shift_indent(engine, buf, ctx, true);
            Vec::new()
        }
        'd' | 'D' => {
            shift_indent(engine, buf, ctx, false);
            Vec::new()
        }
        'r' | 'R' => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::RegisterWait;
            }
            Vec::new()
        }
        'a' | 'A' => {
            reinsert(engine, buf, engine.last_inserted_text.clone());
            Vec::new()
        }
        // `Ctrl-@` is intercepted in `handle_insert_key`/`handle_replace_key`
        // before a key ever reaches here.
        'v' | 'V' => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::CtrlV;
            }
            Vec::new()
        }
        'k' | 'K' => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::CtrlK { first: None };
            }
            Vec::new()
        }
        'o' | 'O' => {
            engine.clamp_col_to_line(buf);
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::OneShotNormal;
            }
            Vec::new()
        }
        'n' => trigger_completion(engine, buf, ctx, "completion.next"),
        'p' => trigger_completion(engine, buf, ctx, "completion.prev"),
        'x' | 'X' => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::CtrlX;
            }
            Vec::new()
        }
        // `Ctrl-J`/`Ctrl-M` are Vim's other spellings of `<NL>`/`<CR>`.
        'j' | 'J' | 'm' | 'M' => {
            newline(engine, buf, ctx);
            Vec::new()
        }
        'e' => {
            copy_char_from_adjacent_line(engine, buf, ctx, 1);
            Vec::new()
        }
        'y' => {
            copy_char_from_adjacent_line(engine, buf, ctx, -1);
            Vec::new()
        }
        'g' | 'G' => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::CtrlG;
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// `Ctrl-E`/`Ctrl-Y` (`:h i_CTRL-E`/`i_CTRL-Y`): copies the character at
/// the cursor's display column on the line below (`delta` `1`) or above
/// (`-1`) into the buffer at the cursor, same as typing it literally.
/// Nothing happens when that line doesn't exist or is too short to have
/// a character at that column.
fn copy_char_from_adjacent_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    delta: isize,
) {
    let pos = engine.primary_pos();
    let Some(other_line) = pos.line.checked_add_signed(delta) else {
        return;
    };
    if other_line >= buf.line_count() {
        return;
    }
    let vcol = display_col_at_insert(buf, ctx, pos);
    let Some(c) = char_at_display_col(buf, ctx, other_line, vcol) else {
        return;
    };
    insert_literal(engine, buf, ctx, c);
}

/// The character on `line` covering display column `vcol`, or `None` if
/// the line has no character reaching that far (`copy_char_from_adjacent_line`'s
/// "nothing happens").
fn char_at_display_col<B: TextBuffer>(
    buf: &B,
    ctx: &HostContext,
    line: usize,
    vcol: usize,
) -> Option<char> {
    let text = buf.line(line)?;
    let mut at = 0;
    for c in text.chars() {
        let w = if c == '\t' {
            let ts = ctx.tabstop.max(1);
            ts - at % ts
        } else {
            (ctx.display_width)(c)
        };
        if vcol < at + w {
            return Some(c);
        }
        at += w;
    }
    None
}

/// [`HostHooks::completion_trigger`]'s call site, shared by `Ctrl-N`/
/// `Ctrl-P` here and `Ctrl-X{sub}` in [`continue_pending`]: a host
/// completion engine edits `buf` directly and reports back the cursor
/// position to land on, landed inside this keystroke's own dispatch so
/// dot-repeat folds it in the same way a typed character is; with no
/// such host hook (or one that declines), falls back to forwarding
/// `trigger` as [`Effect::HostCommand`], unchanged from before this hook
/// existed.
fn trigger_completion<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    trigger: &str,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    match ctx.resolve_completion_trigger(buf, pos, trigger) {
        Some(new_pos) => {
            engine.set_primary_cursor(new_pos);
            Vec::new()
        }
        None => vec![Effect::host_command(trigger, Vec::new())],
    }
}

fn reinsert<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, text: String) {
    for c in text.chars() {
        if c == '\n' {
            engine.insert_char(buf, '\n');
        } else {
            engine.insert_char(buf, c);
        }
        if let Some(state) = engine.insert.as_mut() {
            state.typed_text.push(c);
        }
    }
}

/// `Ctrl-W`: deletes back to the start of the previous word
/// ([`motion::word_backward`]) — never crossing a line boundary on its
/// own; at column 0 it instead joins with the previous line, same as
/// `<BS>`.
fn delete_word_back<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    let pos = engine.primary_pos();
    if pos.col == 0 {
        backspace(engine, buf, ctx);
        return;
    }
    let mut target = motion::word_backward(buf, ctx, pos, 1, false);
    if target.line != pos.line {
        target = Pos::new(pos.line, 0);
    }
    if buf.apply(Edit::delete(Range::new(target, pos))).is_err() {
        return;
    }
    engine.set_primary_cursor(target);
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = None;
    }
}

/// `Ctrl-U`: deletes back to where this session's insert started; a
/// second press (or one with nothing left to undo back to) deletes back
/// to the indent instead, keeping it (`:h i_CTRL-U`).
fn delete_to_indent_or_start<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
) {
    let pos = engine.primary_pos();
    if pos.line > 0 && pos.col == 0 {
        backspace(engine, buf, ctx);
        return;
    }
    let indent_end = buf
        .line(pos.line)
        .map(|t| t.chars().take_while(|c| *c == ' ' || *c == '\t').count())
        .unwrap_or(0);
    let session_start_col = engine
        .insert
        .as_ref()
        .filter(|s| s.session_start.line == pos.line)
        .map(|s| s.session_start.col);
    // The first press deletes back to where this session's insert began
    // (if that's still ahead of the indent); once there (or with nothing
    // typed at all), it falls back to the indent instead.
    let target_col = match session_start_col {
        Some(start) if start > indent_end && pos.col > start => start,
        _ => indent_end.min(pos.col),
    };
    if target_col >= pos.col {
        return;
    }
    let target = Pos::new(pos.line, target_col);
    if buf.apply(Edit::delete(Range::new(target, pos))).is_err() {
        return;
    }
    engine.set_primary_cursor(target);
    if let Some(state) = engine.insert.as_mut() {
        state.pending_autoindent = None;
    }
}

/// `Ctrl-T`/`Ctrl-D`: shifts the current line's indent by one
/// `'shiftwidth'`, rebuilding it from tabs/spaces per `'expandtab'`.
/// `0`/`^` typed immediately before a `Ctrl-D` (`:h i_CTRL-D`) undoes that
/// placeholder character first.
fn shift_indent<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, grow: bool) {
    let mut pos = engine.primary_pos();
    if !grow {
        if let Some(state) = engine.insert.as_mut() {
            if state.zero_caret_marker {
                state.zero_caret_marker = false;
                if pos.col > 0 {
                    let from = Pos::new(pos.line, pos.col - 1);
                    if buf.apply(Edit::delete(Range::new(from, pos))).is_ok() {
                        pos = from;
                        engine.set_primary_cursor(pos);
                    }
                }
            }
        }
    }
    let line_text = buf.line(pos.line).unwrap_or_default().into_owned();
    let old_indent: String = line_text
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let old_len = old_indent.chars().count();
    let old_cols = indent_cols(&old_indent, ctx);
    let sw = ctx.shiftwidth.max(1);
    let new_cols = if grow {
        old_cols + sw
    } else {
        old_cols.saturating_sub(sw)
    };
    let new_indent = build_indent(new_cols, ctx);
    let new_len = new_indent.chars().count();
    if buf
        .apply(Edit::delete(Range::new(
            Pos::new(pos.line, 0),
            Pos::new(pos.line, old_len),
        )))
        .is_err()
    {
        return;
    }
    if buf
        .apply(Edit::insert(Pos::new(pos.line, 0), new_indent))
        .is_err()
    {
        return;
    }
    let delta = new_len as isize - old_len as isize;
    let new_col = if pos.col >= old_len {
        (pos.col as isize + delta).max(new_len as isize) as usize
    } else {
        new_len
    };
    engine.set_primary_cursor(Pos::new(pos.line, new_col));
}

fn indent_cols(indent: &str, ctx: &HostContext) -> usize {
    let ts = ctx.tabstop.max(1);
    let mut vcol = 0;
    for c in indent.chars() {
        vcol += if c == '\t' { ts - vcol % ts } else { 1 };
    }
    vcol
}

fn build_indent(cols: usize, ctx: &HostContext) -> String {
    if ctx.expandtab {
        " ".repeat(cols)
    } else {
        let ts = ctx.tabstop.max(1);
        let tabs = cols / ts;
        let spaces = cols % ts;
        let mut s = "\t".repeat(tabs);
        s.push_str(&" ".repeat(spaces));
        s
    }
}

/// Keys continuing a multi-key sequence (`Ctrl-V{char}`, `Ctrl-K{digraph}`,
/// `Ctrl-X{sub}`, a register letter after `Ctrl-R`). `is_replace` selects
/// which mode's overwrite-vs-insert semantics apply to the final inserted
/// text. `None` when `key` doesn't continue anything, so the caller falls
/// through to its own per-key dispatch.
fn continue_pending<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: &Key,
    is_replace: bool,
) -> Option<Vec<Effect>> {
    let pending = engine.insert.as_ref().map(|s| s.pending.clone())?;
    match pending {
        Pending::None | Pending::OneShotNormal => return None,
        Pending::RegisterWait => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::None;
            }
            if let Key::Char(name) = key {
                if let Some((text, _shape)) =
                    crate::register::read_shaped(reg, *name, &engine.last_inserted_text)
                {
                    reinsert_mode_aware(engine, buf, ctx, text, is_replace);
                }
            }
        }
        Pending::CtrlV => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::None;
            }
            match key {
                Key::Named(NamedKey::Tab) => {
                    reinsert_mode_aware(engine, buf, ctx, "\t".into(), is_replace)
                }
                Key::Char(c) if c.is_ascii_digit() => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::CtrlVCode {
                            collected: c.to_string(),
                            // 3 decimal digits total, the first already in
                            // `collected`.
                            needed: 3,
                            radix: 10,
                        };
                    }
                }
                Key::Char('x') | Key::Char('X') => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::CtrlVCode {
                            collected: String::new(),
                            needed: 2,
                            radix: 16,
                        };
                    }
                }
                Key::Char('u') => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::CtrlVCode {
                            collected: String::new(),
                            needed: 4,
                            radix: 16,
                        };
                    }
                }
                Key::Char('U') => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::CtrlVCode {
                            collected: String::new(),
                            needed: 8,
                            radix: 16,
                        };
                    }
                }
                Key::Char(c) => reinsert_mode_aware(engine, buf, ctx, c.to_string(), is_replace),
                _ => {}
            }
        }
        Pending::CtrlVCode {
            mut collected,
            needed,
            radix,
        } => {
            if let Key::Char(c) = key {
                collected.push(*c);
            }
            if collected.chars().count() >= needed {
                if let Some(state) = engine.insert.as_mut() {
                    state.pending = Pending::None;
                }
                if let Ok(n) = u32::from_str_radix(&collected, radix) {
                    if let Some(ch) = char::from_u32(n) {
                        reinsert_mode_aware(engine, buf, ctx, ch.to_string(), is_replace);
                    }
                }
            } else if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::CtrlVCode {
                    collected,
                    needed,
                    radix,
                };
            }
        }
        Pending::CtrlK { first } => {
            let Key::Char(c) = key else {
                if let Some(state) = engine.insert.as_mut() {
                    state.pending = Pending::None;
                }
                return Some(Vec::new());
            };
            match first {
                None => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::CtrlK { first: Some(*c) };
                    }
                }
                Some(c1) => {
                    if let Some(state) = engine.insert.as_mut() {
                        state.pending = Pending::None;
                    }
                    if let Some(ch) = digraphs::lookup(c1, *c, &HashMap::new()) {
                        reinsert_mode_aware(engine, buf, ctx, ch.to_string(), is_replace);
                    }
                }
            }
        }
        Pending::CtrlX => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::None;
            }
            let sub = match key {
                Key::Char(c) if is_ctrl_x_char(ctx, c) => c.to_string(),
                _ => "custom".to_string(),
            };
            return Some(trigger_completion(
                engine,
                buf,
                ctx,
                &format!("completion.{sub}"),
            ));
        }
        Pending::CtrlG => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::None;
            }
            if matches!(key, Key::Char('u') | Key::Char('U')) {
                return Some(split_undo_sequence(engine));
            }
        }
    }
    Some(Vec::new())
}

/// `Ctrl-G u`/`Ctrl-G U` (`:h i_CTRL-G_u`): ends the session's undo
/// group early and reopens a fresh one, so edits made before and after
/// it undo separately — unlike an arrow key's own [`break_session`],
/// this leaves the session's count/`.`-repeat alone.
fn split_undo_sequence(engine: &mut VimEngine) -> Vec<Effect> {
    let Some(state) = engine.insert.as_mut() else {
        return Vec::new();
    };
    if state.undo_group_open {
        vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin]
    } else {
        Vec::new()
    }
}

fn is_ctrl_x_char(_ctx: &HostContext, c: &char) -> bool {
    matches!(
        c,
        'f' | 'l' | 'n' | 'p' | 'o' | 'k' | 'd' | 'v' | 't' | 's' | 'u'
    )
}

fn reinsert_mode_aware<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    text: String,
    is_replace: bool,
) {
    if is_replace {
        for c in text.chars() {
            replace_char(engine, buf, ctx, c);
        }
    } else {
        reinsert(engine, buf, text);
    }
}

// ---------------------------------------------------------------------
// Replace mode's own keys.
// ---------------------------------------------------------------------

fn type_replace_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if let Some(effects) = continue_pending(engine, buf, ctx, reg, &key, true) {
        return effects;
    }
    let mut effects = Vec::new();
    match key {
        Key::Named(NamedKey::Left) => effects = move_horizontal(engine, buf, -1),
        Key::Named(NamedKey::Right) => effects = move_horizontal(engine, buf, 1),
        Key::Named(NamedKey::Up) => {
            effects = break_session(engine);
            engine.move_v(buf, ctx, 1, false);
        }
        Key::Named(NamedKey::Down) => {
            effects = break_session(engine);
            engine.move_v(buf, ctx, 1, true);
        }
        Key::Named(NamedKey::Home) => {
            engine.set_primary_cursor(Pos::new(engine.primary_pos().line, 0))
        }
        Key::Named(NamedKey::End) => {
            let pos = engine.primary_pos();
            engine.set_primary_cursor(Pos::new(pos.line, buf.line_len(pos.line)));
        }
        Key::Named(NamedKey::Backspace) => replace_backspace(engine, buf, ctx),
        Key::Named(NamedKey::Delete) => delete_forward_char(engine, buf),
        Key::Named(NamedKey::Enter) => replace_newline(engine, buf),
        Key::Named(NamedKey::Tab) => replace_char(engine, buf, ctx, '\t'),
        Key::Char(c) if mods.ctrl && !engine::is_composed_text(&key, mods) => {
            return ctrl_char(engine, buf, ctx, c)
        }
        // `Alt`/`Cmd` have no Replace-mode bindings of their own — see
        // `type_insert_key`'s own matching arm.
        Key::Char(_) if engine::is_unbound_chord(&key, mods) => {}
        Key::Char(c) => replace_char(engine, buf, ctx, c),
        _ => {}
    }
    mark_zero_caret(engine, &key, mods);
    effects
}

fn replace_char<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, c: char) {
    let pos = engine.primary_pos();
    let orig = buf.char_at(pos);
    if orig == Some('\t')
        && engine
            .insert
            .as_ref()
            .is_some_and(|s| s.entry.is_virtual_replace())
    {
        replace_virtual_tab(engine, buf, ctx, pos, c);
        return;
    }
    if let Some(orig) = orig {
        if buf
            .apply(Edit::delete(Range::new(
                pos,
                Pos::new(pos.line, pos.col + 1),
            )))
            .is_err()
        {
            return;
        }
        if buf.apply(Edit::insert(pos, c.to_string())).is_err() {
            return;
        }
        if let Some(state) = engine.insert.as_mut() {
            state.replace_stack.push(ReplaceUndo::Char(Some(orig)));
        }
    } else {
        if buf.apply(Edit::insert(pos, c.to_string())).is_err() {
            return;
        }
        if let Some(state) = engine.insert.as_mut() {
            state.replace_stack.push(ReplaceUndo::Char(None));
        }
    }
    engine.set_primary_cursor(Pos::new(pos.line, pos.col + 1));
    if let Some(state) = engine.insert.as_mut() {
        state.typed_text.push(c);
    }
}

/// `gR` overwriting a `<Tab>`: expands it to the screen width a `<Tab>`
/// typed right there would occupy ([`display_col_at_insert`], the same
/// calculation Insert mode's own `<Tab>` uses), then overwrites just the
/// first of those columns with `c` — the rest are left as plain spaces,
/// each in turn overwritten normally by whatever is typed over it next
/// (`:h gR`: "one character in the buffer is sometimes replaced with
/// several characters, as what happens with <Tab>s").
fn replace_virtual_tab<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    pos: Pos,
    c: char,
) {
    let vcol = display_col_at_insert(buf, ctx, pos);
    let tabstop = ctx.tabstop.max(1);
    let width = tabstop - vcol % tabstop;
    let end = Pos::new(pos.line, pos.col + 1);
    if buf.apply(Edit::delete(Range::new(pos, end))).is_err() {
        return;
    }
    if buf.apply(Edit::insert(pos, " ".repeat(width))).is_err() {
        return;
    }
    if buf.apply(Edit::delete(Range::new(pos, end))).is_err() {
        return;
    }
    if buf.apply(Edit::insert(pos, c.to_string())).is_err() {
        return;
    }
    if let Some(state) = engine.insert.as_mut() {
        state.replace_stack.push(ReplaceUndo::Tab(width));
        state.typed_text.push(c);
    }
    engine.set_primary_cursor(end);
}

fn replace_newline<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let pos = engine.primary_pos();
    if buf.apply(Edit::insert(pos, "\n".to_string())).is_err() {
        return;
    }
    engine.set_primary_cursor(Pos::new(pos.line + 1, 0));
    if let Some(state) = engine.insert.as_mut() {
        state.replace_stack.push(ReplaceUndo::Newline);
        state.typed_text.push('\n');
    }
}

fn replace_backspace<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    let Some(state) = engine.insert.as_mut() else {
        return;
    };
    let Some(undo) = state.replace_stack.pop() else {
        backspace(engine, buf, ctx);
        return;
    };
    let pos = engine.primary_pos();
    match undo {
        ReplaceUndo::Newline => {
            if pos.col == 0 && pos.line > 0 {
                let prev_len = buf.line_len(pos.line - 1);
                let from = Pos::new(pos.line - 1, prev_len);
                let _ = buf.apply(Edit::delete(Range::new(from, pos)));
                engine.set_primary_cursor(from);
            }
        }
        ReplaceUndo::Char(orig) => {
            if pos.col == 0 {
                return;
            }
            let from = Pos::new(pos.line, pos.col - 1);
            let to = pos;
            if buf.apply(Edit::delete(Range::new(from, to))).is_err() {
                return;
            }
            if let Some(c) = orig {
                let _ = buf.apply(Edit::insert(from, c.to_string()));
            }
            engine.set_primary_cursor(from);
        }
        ReplaceUndo::Tab(width) => {
            if pos.col == 0 {
                return;
            }
            let from = Pos::new(pos.line, pos.col - 1);
            let to = Pos::new(pos.line, pos.col - 1 + width);
            if buf.apply(Edit::delete(Range::new(from, to))).is_err() {
                return;
            }
            if buf.apply(Edit::insert(from, "\t".to_string())).is_err() {
                return;
            }
            engine.set_primary_cursor(from);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use quadraui_text::{
        Edit, Effect, Key, Modifiers, NamedKey, Pos, Selection, TextBuffer, VecBuffer,
    };

    use crate::{HostContext, HostHooks, Mode, VimEngine};

    fn keys(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext, s: &str) {
        for c in s.chars() {
            engine.handle_key(buf, ctx, Key::Char(c));
        }
    }

    /// Like [`keys`], collecting every keystroke's effects in order.
    fn keys_with_effects(
        engine: &mut VimEngine,
        buf: &mut VecBuffer,
        ctx: &HostContext,
        s: &str,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        for c in s.chars() {
            effects.extend(engine.handle_key(buf, ctx, Key::Char(c)));
        }
        effects
    }

    /// `Ctrl-` held alongside whichever [`Key::Char`] the test sends next.
    fn ctrl() -> Modifiers {
        Modifiers::CTRL
    }

    /// `Alt-` held alongside whichever [`Key::Char`] the test sends next.
    fn alt() -> Modifiers {
        Modifiers::ALT
    }

    /// `Cmd-` held alongside whichever [`Key::Char`] the test sends next.
    fn cmd() -> Modifiers {
        Modifiers::CMD
    }

    fn esc(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext) -> Vec<Effect> {
        engine.handle_key(buf, ctx, Key::Named(NamedKey::Escape))
    }

    fn head(engine: &VimEngine) -> Pos {
        engine.selections().primary().head
    }

    #[test]
    fn a_inserts_after_the_cursor() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "aX");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "aXb");
    }

    #[test]
    fn upper_a_appends_at_line_end() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "AX");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "abX");
    }

    #[test]
    fn upper_i_goes_to_first_non_blank() {
        let mut buf = VecBuffer::from_text("  ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('$'));
        keys(&mut engine, &mut buf, &ctx, "IX");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "  Xab");
    }

    #[test]
    fn o_opens_an_indented_line_below() {
        let mut buf = VecBuffer::from_text("  ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ocd");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "  ab\n  cd");
    }

    #[test]
    fn upper_o_opens_an_indented_line_above() {
        let mut buf = VecBuffer::from_text("  ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "Ocd");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "  cd\n  ab");
    }

    #[test]
    fn a_count_on_o_opens_a_separate_line_per_repeat() {
        // `3ofoo<Esc>` opens three new lines below, each holding "foo" —
        // not one line holding "foofoofoo".
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "3ofoo");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "ab\nfoo\nfoo\nfoo");
    }

    #[test]
    fn a_count_on_upper_o_opens_a_separate_line_per_repeat() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "3Ofoo");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "foo\nfoo\nfoo\nab");
    }

    #[test]
    fn gi_resumes_at_the_position_insert_was_last_left() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "lix");
        esc(&mut engine, &mut buf, &ctx); // "axbc", left at col 1 (on 'x')
        engine.handle_key(&mut buf, &ctx, Key::Char('0'));
        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        assert_eq!(engine.mode(), Mode::Insert);
        assert_eq!(head(&engine), Pos::new(0, 2));
    }

    #[test]
    fn count_repeats_the_inserted_text_at_esc() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('l')); // cursor onto 'b'
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        keys(&mut engine, &mut buf, &ctx, "ix");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "axxbc");
        assert_eq!(head(&engine), Pos::new(0, 2));
    }

    #[test]
    fn an_arrow_key_cancels_the_count_repeat() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Left));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "yxa");
        assert_eq!(head(&engine), Pos::new(0, 0));
    }

    #[test]
    fn an_arrow_key_closes_and_reopens_the_undo_group() {
        // `ix<Left>y<Esc>`: the arrow splits the session's undo group into
        // two, both of which must be closed — the host must never see an
        // `UndoGroupBegin` with no matching `UndoGroupEnd`.
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('x')));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Left)));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('y')));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape)));
        assert_eq!(
            effects,
            vec![
                quadraui_text::Effect::UndoGroupBegin,
                quadraui_text::Effect::ModeChanged("Insert".to_string()),
                quadraui_text::Effect::UndoGroupEnd,
                quadraui_text::Effect::UndoGroupBegin,
                quadraui_text::Effect::UndoGroupEnd,
                quadraui_text::Effect::ModeChanged("Normal".to_string()),
            ]
        );
        assert_eq!(buf.text(), "yxa");
    }

    #[test]
    fn dot_replays_an_arrow_keys_undo_group_split() {
        // `.` (`crate::repeat`) replays the whole recorded command —
        // including the `i` that opened this session — key by key through
        // the engine's own public dispatch, so the replay's effects
        // include `i`'s own `ModeChanged("Insert")` too, not just the
        // session-internal undo-group split and the final return to
        // Normal.
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Left));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        assert_eq!(
            effects,
            vec![
                quadraui_text::Effect::UndoGroupBegin,
                quadraui_text::Effect::ModeChanged("Insert".to_string()),
                quadraui_text::Effect::UndoGroupEnd,
                quadraui_text::Effect::UndoGroupBegin,
                quadraui_text::Effect::UndoGroupEnd,
                quadraui_text::Effect::ModeChanged("Normal".to_string()),
            ]
        );
    }

    #[test]
    fn ctrl_w_deletes_back_to_the_previous_word() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('w'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "foo ");
    }

    #[test]
    fn ctrl_u_deletes_to_session_start_then_to_indent() {
        let mut buf = VecBuffer::from_text("  ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A");
        keys(&mut engine, &mut buf, &ctx, "foo");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('u'), ctrl());
        assert_eq!(buf.text(), "  ab");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('u'), ctrl());
        assert_eq!(buf.text(), "  ");
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn ctrl_t_and_ctrl_d_shift_the_indent_by_one_shiftwidth() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('t'), ctrl());
        assert_eq!(buf.text(), "    a");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('t'), ctrl());
        assert_eq!(buf.text(), "        a");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('d'), ctrl());
        assert_eq!(buf.text(), "    a");
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn ctrl_e_copies_the_character_below_the_cursor() {
        let mut buf = VecBuffer::from_text("a\ncd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A"); // end of "a", col 1
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('e'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "ad\ncd");
        assert_eq!(head(&engine), Pos::new(0, 1));
    }

    #[test]
    fn ctrl_y_copies_the_character_above_the_cursor() {
        let mut buf = VecBuffer::from_text("ab\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(1, 0));
        keys(&mut engine, &mut buf, &ctx, "A"); // end of "c", col 1
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('y'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "ab\ncb");
        assert_eq!(head(&engine), Pos::new(1, 1));
    }

    #[test]
    fn ctrl_e_does_nothing_past_the_line_belows_end() {
        let mut buf = VecBuffer::from_text("abc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A"); // end of "abc", col 3
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('e'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "abc\nd");
    }

    #[test]
    fn ctrl_y_does_nothing_on_the_first_line() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('y'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "ab");
    }

    #[test]
    fn ctrl_g_u_splits_the_undo_group_without_breaking_the_session() {
        // `ifoo<C-g>ubar<Esc>`: `Ctrl-G u` closes and reopens the undo
        // group mid-session, same pair of effects an arrow key's own
        // `break_session` emits — but, unlike an arrow key, leaves the
        // session's count/`.`-repeat alone (`state.broken` stays `false`,
        // so a repeat count given to `i` would still replay in full).
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        effects.extend(keys_with_effects(&mut engine, &mut buf, &ctx, "foo"));
        effects.extend(engine.handle_key_mod(&mut buf, &ctx, Key::Char('g'), ctrl()));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('u')));
        effects.extend(keys_with_effects(&mut engine, &mut buf, &ctx, "bar"));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape)));
        assert_eq!(
            effects,
            vec![
                Effect::UndoGroupBegin,
                Effect::ModeChanged("Insert".to_string()),
                Effect::UndoGroupEnd,
                Effect::UndoGroupBegin,
                Effect::UndoGroupEnd,
                Effect::ModeChanged("Normal".to_string()),
            ]
        );
        assert_eq!(buf.text(), "foobarab");
    }

    #[test]
    fn tab_rounds_to_shiftwidth_in_the_leading_indent_with_smarttab() {
        let mut buf = VecBuffer::from_text("x");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 8,
            ..HostContext::default()
        };
        assert!(ctx.smarttab, "smarttab defaults on, matching Neovim");
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "    x");
    }

    #[test]
    fn tab_uses_tabstop_once_past_the_leading_indent_even_with_smarttab() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "a   ");
    }

    #[test]
    fn backspace_rounds_to_shiftwidth_in_the_leading_indent_with_smarttab() {
        let mut buf = VecBuffer::from_text("      a");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 3));
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            buf.text(),
            "   a",
            "one <BS> removes a whole shiftwidth stop"
        );
    }

    #[test]
    fn softtabstop_takes_priority_over_smarttab_and_tabstop() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 8,
            softtabstop: 2,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 1));
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            buf.text(),
            "a b",
            "sts=2 rounds to its own stop, not sw=4/ts=8"
        );
        engine.set_primary_cursor(Pos::new(0, 2)); // right after the inserted space
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            buf.text(),
            "ab",
            "<BS> removes the whole softtabstop it inserted"
        );
    }

    #[test]
    fn backspace_without_smarttab_or_softtabstop_deletes_one_character() {
        let mut buf = VecBuffer::from_text("    a");
        let ctx = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            smarttab: false,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 4));
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "   a");
    }

    #[test]
    fn tab_and_backspace_round_to_softtabstop_with_noexpandtab() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext {
            tabstop: 8,
            softtabstop: 4,
            expandtab: false,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        assert_eq!(
            engine.primary_pos(),
            Pos::new(0, buf.text().chars().count()),
            "cursor stays at the end of what was typed"
        );
        assert_eq!(
            buf.text(),
            "    ",
            "sts=4 < ts=8: the stop can't be reached with a tab, so it fills with spaces"
        );
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        assert_eq!(
            buf.text(),
            "    \t",
            "the second press's own stop lands on the tabstop, so it closes with one tab"
        );
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            buf.text(),
            "    ",
            "<BS> undoes the tab it closed with, landing back on the first softtabstop stop"
        );
    }

    #[test]
    fn ctrl_v_reads_a_decimal_character_code() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), ctrl());
        keys(&mut engine, &mut buf, &ctx, "065");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "Aa");
    }

    #[test]
    fn ctrl_v_tab_inserts_a_literal_tab() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Tab));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "\ta");
    }

    #[test]
    fn ctrl_k_looks_up_a_digraph() {
        let mut buf = VecBuffer::from_text("x");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('k'), ctrl());
        keys(&mut engine, &mut buf, &ctx, "a:");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "xä");
    }

    #[test]
    fn ctrl_o_runs_one_normal_command_then_returns_to_insert() {
        let mut buf = VecBuffer::from_text("a b c d");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('o'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert_eq!(engine.mode(), Mode::Insert);
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "a b xc d");
    }

    #[test]
    fn ctrl_o_dollar_lands_past_the_last_character() {
        let mut buf = VecBuffer::from_text("foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('o'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Char('$'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "foox");
    }

    #[test]
    fn ctrl_a_reinserts_the_previous_sessions_text() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ifoo");
        esc(&mut engine, &mut buf, &ctx);
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('a'), ctrl());
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "fooabfoo");
    }

    #[test]
    fn ctrl_at_reinserts_and_leaves_insert_mode() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ifoo");
        esc(&mut engine, &mut buf, &ctx);
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(buf.text(), "fooabfoo");
    }

    #[test]
    fn a_count_plus_ctrl_at_does_not_recurse() {
        // `2i<C-@>`: `Ctrl-@` is never recorded, so `end_session`'s count
        // replay can't type it again and re-enter `end_session`.
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(buf.text(), "ab");
    }

    #[test]
    fn ctrl_at_is_not_replayed_by_dot() {
        // `Ctrl-@` ends its own session directly rather than being
        // recorded; `.` later replaying that session's keys must not call
        // `end_session` again mid-replay.
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ifoo");
        esc(&mut engine, &mut buf, &ctx);
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn ctrl_v_ctrl_at_inserts_a_literal_at_and_stays_in_insert() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ifoo");
        esc(&mut engine, &mut buf, &ctx);
        keys(&mut engine, &mut buf, &ctx, "0i");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), ctrl());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        assert_eq!(engine.mode(), Mode::Insert);
        keys(&mut engine, &mut buf, &ctx, "x");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "@xfooab");
    }

    #[test]
    fn ctrl_r_ctrl_at_is_the_register_key_not_ctrl_at() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ifoo");
        esc(&mut engine, &mut buf, &ctx);
        keys(&mut engine, &mut buf, &ctx, "0i");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), ctrl());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        // The register wait consumed the key; no reinsert, still inserting.
        assert_eq!(engine.mode(), Mode::Insert);
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "fooab");
    }

    #[test]
    fn ctrl_v_ctrl_at_in_replace_mode_replaces_with_a_literal_at() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "R");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), ctrl());
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('@'), ctrl());
        assert_eq!(engine.mode(), Mode::Replace);
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "@b");
    }

    /// `Ctrl-R{reg}` reads this crate's own register store (`yw` filled
    /// the unnamed register two keys earlier, in the same session) rather
    /// than a host callback, which would have nothing to answer with
    /// since no host ever set one up here.
    #[test]
    fn ctrl_r_inserts_the_registers_real_content() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "yw");
        keys(&mut engine, &mut buf, &ctx, "A");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Char('"'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "hello worldhello ");
    }

    #[test]
    fn dot_repeats_the_last_insert_session_at_the_new_cursor() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ix");
        esc(&mut engine, &mut buf, &ctx); // "xa", cursor back on 'x' at col 0
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        assert_eq!(buf.text(), "xxxa");
        assert_eq!(head(&engine), Pos::new(0, 0));
    }

    #[test]
    fn dot_repeats_a_lowercase_a_session_inserting_after_the_cursor() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "aX");
        esc(&mut engine, &mut buf, &ctx); // "aXb", cursor back on 'X' (col 1)
        engine.handle_key(&mut buf, &ctx, Key::Char('0')); // back to col 0, on 'a'
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        // `.` re-runs `a`'s own "insert after the cursor" rule, not `i`'s
        // "insert before it" — the new `X` lands after the 'a', not before.
        assert_eq!(buf.text(), "aXXb");
    }

    #[test]
    fn dot_repeats_an_uppercase_a_session_at_the_new_lines_end() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "AX");
        esc(&mut engine, &mut buf, &ctx); // "abX\ncd"
        engine.handle_key(&mut buf, &ctx, Key::Char('0'));
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        // `.` re-runs `A`'s own "append at the line's end" rule on the new
        // line, not wherever `j` happened to leave the cursor.
        assert_eq!(buf.text(), "abX\ncdX");
    }

    #[test]
    fn dot_repeats_an_o_session_by_opening_a_new_line() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ofoo");
        esc(&mut engine, &mut buf, &ctx); // "ab\nfoo"
        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        // `.` re-runs `o`'s own "open a new line" rule instead of typing
        // "foo" onto the line the previous session left the cursor on.
        assert_eq!(buf.text(), "ab\nfoo\nfoo");
    }

    #[test]
    fn replace_mode_overwrites_and_backspace_restores_the_original() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('R'));
        assert_eq!(engine.mode(), Mode::Replace);
        engine.handle_key(&mut buf, &ctx, Key::Char('X'));
        engine.handle_key(&mut buf, &ctx, Key::Char('Y'));
        assert_eq!(buf.text(), "XYc");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        assert_eq!(buf.text(), "Xbc");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn replace_mode_appends_past_the_original_end_of_line() {
        // Typing more characters than the line had overwrites every
        // original one, then starts appending.
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('R'));
        keys(&mut engine, &mut buf, &ctx, "XYZ");
        assert_eq!(buf.text(), "XYZ");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        assert_eq!(buf.text(), "XY");
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn g_upper_r_expands_a_tab_to_its_full_screen_width_before_overwriting() {
        // `gR`: Virtual Replace mode (`:h gR`) — overwriting a `<Tab>`
        // expands it to the screen width it occupies at this column first,
        // so typing exactly that many characters consumes the whole tab
        // with no leftover spaces, unlike plain `R` (which would overwrite
        // the `<Tab>` as a single character).
        let mut buf = VecBuffer::from_text("a\tbc");
        let ctx = HostContext {
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 1));
        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf, &ctx, Key::Char('R'));
        assert_eq!(engine.mode(), Mode::Replace);
        keys(&mut engine, &mut buf, &ctx, "XYZ");
        assert_eq!(buf.text(), "aXYZbc");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(head(&engine), Pos::new(0, 3));
    }

    #[test]
    fn g_upper_r_backspace_collapses_the_expanded_spaces_back_into_the_tab() {
        let mut buf = VecBuffer::from_text("a\tbc");
        let ctx = HostContext {
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 1));
        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf, &ctx, Key::Char('R'));
        engine.handle_key(&mut buf, &ctx, Key::Char('X'));
        assert_eq!(buf.text(), "aX  bc");
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Backspace));
        assert_eq!(buf.text(), "a\tbc");
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn cr_mid_line_autoindents_and_drops_the_remainders_leading_whitespace() {
        let mut buf = VecBuffer::from_text("  foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        for _ in 0..5 {
            engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Right));
        }
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "  foo\n  bar");
    }

    #[test]
    fn untyped_autoindent_is_removed_on_esc() {
        let mut buf = VecBuffer::from_text("    foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(buf.text(), "    foo\n    ");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "    foo\n");
    }

    #[test]
    fn repeated_cr_keeps_the_left_line_empty_but_keeps_indenting() {
        let mut buf = VecBuffer::from_text("    foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "    foo\n\n    x");
    }

    /// A stateful [`HostHooks`] impl — an abbreviation table built at
    /// construction time, the kind of per-host state a bare `fn` pointer
    /// has no way to carry.
    #[derive(Debug)]
    struct AbbrevTable(HashMap<&'static str, &'static str>);

    impl HostHooks for AbbrevTable {
        fn abbrev_lookup(&self, word: &str) -> Option<String> {
            self.0.get(word).map(|expansion| (*expansion).to_string())
        }
    }

    fn abbrev_ctx() -> HostContext {
        let mut table = HashMap::new();
        table.insert("teh", "the");
        HostContext {
            hooks: Some(std::rc::Rc::new(AbbrevTable(table))),
            ..HostContext::default()
        }
    }

    #[test]
    fn abbrev_lookup_expands_on_a_trigger_character() {
        let mut buf = VecBuffer::from_text("");
        let ctx = abbrev_ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "iteh ");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "the ");
    }

    /// Indents every new line with a fixed `">>"`, whatever the line it
    /// leaves.
    #[derive(Debug)]
    struct FixedIndent;

    impl HostHooks for FixedIndent {
        fn autoindent(&self, _line: &str) -> Option<String> {
            Some(">>".to_string())
        }
    }

    #[test]
    fn autoindent_hook_supplies_the_new_line_indent_while_the_option_is_on() {
        let mut buf = VecBuffer::from_text("  a");
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedIndent)),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ob");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "  a\n>>b");
    }

    #[test]
    fn noautoindent_skips_both_the_default_and_the_hook() {
        for hooks in [
            None,
            Some(std::rc::Rc::new(FixedIndent) as std::rc::Rc<dyn HostHooks>),
        ] {
            let mut buf = VecBuffer::from_text("  a");
            let ctx = HostContext {
                autoindent: false,
                hooks,
                ..HostContext::default()
            };
            let mut engine = VimEngine::new();
            keys(&mut engine, &mut buf, &ctx, "ob");
            esc(&mut engine, &mut buf, &ctx);
            assert_eq!(buf.text(), "  a\nb");
        }
    }

    #[test]
    fn abbrev_lookup_expands_on_esc_with_nothing_typed_after() {
        let mut buf = VecBuffer::from_text("");
        let ctx = abbrev_ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "iteh");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "the");
    }

    #[test]
    fn completion_keys_are_forwarded_as_host_commands_and_change_nothing() {
        let mut buf = VecBuffer::from_text("foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('n'), ctrl());
        assert_eq!(
            effects,
            vec![quadraui_text::Effect::HostCommand(
                "completion.next".to_string(),
                Vec::new()
            )]
        );
        assert_eq!(buf.text(), "foo");
        esc(&mut engine, &mut buf, &ctx);
    }

    /// A stateful [`HostHooks`] autopairs impl: `(` inserts the matching
    /// `)` right after itself and leaves the cursor between them; typing
    /// `)` where one is already sitting skips over it instead of
    /// duplicating it.
    #[derive(Debug, Default)]
    struct AutoPairs;

    impl HostHooks for AutoPairs {
        fn before_insert_char(&self, buf: &mut dyn TextBuffer, pos: Pos, c: char) -> Option<Pos> {
            match c {
                '(' => {
                    buf.apply(Edit::insert(pos, "()".to_string())).ok()?;
                    Some(Pos::new(pos.line, pos.col + 1))
                }
                ')' if buf.char_at(pos) == Some(')') => Some(Pos::new(pos.line, pos.col + 1)),
                _ => None,
            }
        }
    }

    fn autopairs_ctx() -> HostContext {
        HostContext {
            hooks: Some(std::rc::Rc::new(AutoPairs)),
            ..HostContext::default()
        }
    }

    #[test]
    fn before_insert_char_hook_autopairs_a_closer_and_leaves_the_cursor_between() {
        let mut buf = VecBuffer::from_text("");
        let ctx = autopairs_ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i(");
        assert_eq!(buf.text(), "()");
        assert_eq!(head(&engine), Pos::new(0, 1));
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn before_insert_char_hook_skips_over_a_matching_closer_already_there() {
        let mut buf = VecBuffer::from_text("");
        let ctx = autopairs_ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i(");
        assert_eq!(buf.text(), "()");
        keys(&mut engine, &mut buf, &ctx, ")");
        assert_eq!(buf.text(), "()", "skip-over must not duplicate the closer");
        assert_eq!(head(&engine), Pos::new(0, 2));
        esc(&mut engine, &mut buf, &ctx);
    }

    /// A stateful [`HostHooks`] completion impl: `Ctrl-N` inserts a fixed
    /// completion, editing the buffer itself rather than leaving it to a
    /// host-driven [`Effect::HostCommand`].
    #[derive(Debug, Default)]
    struct FixedCompletion;

    impl HostHooks for FixedCompletion {
        fn completion_trigger(
            &self,
            buf: &mut dyn TextBuffer,
            pos: Pos,
            trigger: &str,
        ) -> Option<Pos> {
            if trigger != "completion.next" {
                return None;
            }
            buf.apply(Edit::insert(pos, "oo".to_string())).ok()?;
            Some(Pos::new(pos.line, pos.col + 2))
        }
    }

    #[test]
    fn completion_trigger_hook_edits_the_buffer_and_emits_no_host_command() {
        let mut buf = VecBuffer::from_text("f");
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedCompletion)),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('n'), ctrl());
        assert_eq!(effects, Vec::new());
        assert_eq!(buf.text(), "foo");
        assert_eq!(head(&engine), Pos::new(0, 3));
        esc(&mut engine, &mut buf, &ctx);
    }

    /// A completion hook that declines (returns `None`) still falls back
    /// to [`Effect::HostCommand`], the same as having no hook at all.
    #[test]
    fn completion_trigger_hook_declining_falls_back_to_host_command() {
        let mut buf = VecBuffer::from_text("f");
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedCompletion)),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('p'), ctrl());
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "completion.prev".to_string(),
                Vec::new()
            )]
        );
        assert_eq!(buf.text(), "f");
        esc(&mut engine, &mut buf, &ctx);
    }

    #[test]
    fn selection_cursor_round_trip_through_undo_group_effects() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        assert_eq!(
            effects,
            vec![
                quadraui_text::Effect::UndoGroupBegin,
                quadraui_text::Effect::ModeChanged("Insert".to_string()),
            ]
        );
        let effects = esc_effects(&mut engine, &mut buf, &ctx);
        assert_eq!(
            effects,
            vec![
                quadraui_text::Effect::UndoGroupEnd,
                quadraui_text::Effect::ModeChanged("Normal".to_string()),
            ]
        );
        assert_eq!(
            engine.selections().primary(),
            &Selection::cursor(Pos::new(0, 0))
        );
    }

    fn esc_effects(
        engine: &mut VimEngine,
        buf: &mut VecBuffer,
        ctx: &HostContext,
    ) -> Vec<quadraui_text::Effect> {
        engine.handle_key(buf, ctx, Key::Named(NamedKey::Escape))
    }

    /// `ix<C-c>dd` — this issue's own Insert-mode regression row: `Ctrl-C`
    /// ends the session the same way `<Esc>` does, so `dd` runs as a fresh
    /// Normal-mode delete-line rather than `d`/`d` being typed as literal
    /// characters into the still-open session.
    #[test]
    fn ctrl_c_ends_insert_so_dd_deletes_the_line_instead_of_typing_it() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "ix");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('c'), ctrl());
        assert_eq!(engine.mode(), Mode::Normal);
        keys(&mut engine, &mut buf, &ctx, "dd");
        assert_eq!(buf.text(), "cd");
    }

    /// `Ctrl-[` is Escape's other spelling — same effect as `Ctrl-C` above.
    #[test]
    fn ctrl_bracket_also_ends_an_insert_session() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('['), ctrl());
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(buf.text(), "ab");
    }

    /// `Cmd-S`/`Cmd-V`-style chords must never type a literal character —
    /// neither `Alt` nor `Cmd` has an Insert-mode binding of their own.
    #[test]
    fn alt_and_cmd_chords_in_insert_mode_never_type_a_literal() {
        for mods in [alt(), cmd()] {
            let mut buf = VecBuffer::from_text("");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            keys(&mut engine, &mut buf, &ctx, "i");
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('s'), mods);
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('v'), mods);
            assert_eq!(buf.text(), "", "{mods:?} must not type a literal character");
            esc(&mut engine, &mut buf, &ctx);
        }
    }

    /// macOS Option composing a printable character (`alt` set, no `cmd`)
    /// and Windows AltGr composing one (`ctrl`+`alt` together) must still
    /// type as a literal in Insert *and* Replace mode — only `Cmd`, and
    /// `Alt`/`Ctrl`-`Alt` held with an ASCII letter, have no binding and
    /// are swallowed instead (`alt_and_cmd_chords_in_insert_mode_never_type_a_literal`
    /// above covers that half).
    #[test]
    fn alt_composed_punctuation_still_types_in_insert_and_replace_mode() {
        let composed = [alt(), Modifiers::CTRL | Modifiers::ALT];
        for mods in composed {
            let mut buf = VecBuffer::from_text("");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            keys(&mut engine, &mut buf, &ctx, "i");
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('{'), mods);
            assert_eq!(
                buf.text(),
                "{",
                "{mods:?}+'{{' must type a literal character"
            );
            esc(&mut engine, &mut buf, &ctx);
        }
        for mods in composed {
            let mut buf = VecBuffer::from_text("x");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            engine.handle_key(&mut buf, &ctx, Key::Char('R'));
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('{'), mods);
            assert_eq!(
                buf.text(),
                "{",
                "{mods:?}+'{{' must overwrite as a literal character in Replace mode"
            );
            esc(&mut engine, &mut buf, &ctx);
        }
    }

    // -------------------------------------------------------------
    // A huge typed count must fail gracefully, not abort or hang.
    // -------------------------------------------------------------

    #[test]
    fn a_twenty_digit_insert_count_completes_without_hanging_or_aborting() {
        // `99999999999999999999ix<Esc>`-style: a huge typed count must not
        // replay the session's recorded keys that many times — `end_session`
        // reports back with a message instead of attempting it, and the
        // buffer keeps only the one pass already applied live.
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "99999999999999999999ix");
        let effects = esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "xa", "only the live pass must have run");
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::Message(m) if m.contains("repeat cancelled"))),
            "expected a cancellation message, got {effects:?}"
        );
    }

    #[test]
    fn a_twenty_digit_open_line_count_completes_without_hanging_or_aborting() {
        // `99999999999999999999ox<Esc>`-style: same hazard as `i`, but
        // through the `o`/`O` path that reopens a new autoindented line on
        // every repeat instead of just continuing to type.
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "99999999999999999999ox");
        let effects = esc(&mut engine, &mut buf, &ctx);
        assert_eq!(
            buf.line_count(),
            2,
            "only the one line opened live must have run"
        );
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::Message(m) if m.contains("repeat cancelled"))),
            "expected a cancellation message, got {effects:?}"
        );
    }
}
