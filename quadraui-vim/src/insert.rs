//! Insert and Replace mode: entry (`i I a A o O gi gI`, `R`), the editing
//! keys typed while in either (`<BS> <Del> Ctrl-W Ctrl-U Ctrl-H Ctrl-T
//! Ctrl-D Ctrl-R{reg} Ctrl-A Ctrl-@ Ctrl-V{char} Ctrl-K{digraph}
//! Ctrl-O{cmd}`, the arrows), and the host hooks their grammar reads
//! ([`HostContext::autoindent`], [`HostContext::abbrev_lookup`],
//! [`HostContext::register_lookup`]; completion keys are passed through
//! verbatim as [`Effect::HostCommand`] since this crate owns no completion
//! engine).
//!
//! A session's typed keys are recorded (see [`InsertState`]) for two
//! things: the count given to its entry key (`3ix<Esc>` inserts `x` three
//! times) and `.` ([`repeat_last_change`]), which replays the same keys at
//! the cursor's new position. Both are cancelled by an arrow key during
//! the session — Vim can't safely re-expand a session whose cursor moved
//! around inside it — which also ends the session's undo group early
//! ([`Effect::UndoGroupEnd`]) instead of at `<Esc>`.

use std::collections::HashMap;

use quadraui_text::{Edit, Effect, Key, Modifiers, NamedKey, Pos, Range, TextBuffer};

use crate::digraphs;
use crate::engine::{HostContext, Mode, VimEngine};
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

/// One Insert/Replace session's transient state: multi-key input waiting
/// for its next key, the keys typed so far, and whether an arrow key broke
/// the count/`.`-repeat.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InsertState {
    is_replace: bool,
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
}

impl InsertState {
    fn new(is_replace: bool, count: usize, session_start: Pos) -> Self {
        Self {
            is_replace,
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

/// The session replayed by `.` — what [`repeat_last_change`] needs: which
/// mode it was, how many times it repeats, and the keys typed in it
/// (everything after the entry key, up to but not including `<Esc>`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LastChange {
    is_replace: bool,
    count: usize,
    keys: Vec<(Key, Modifiers)>,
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
    let target = match kind {
        EntryKind::I => pos,
        EntryKind::UpperI => motion::first_non_blank(buf, pos.line),
        EntryKind::A => Pos::new(pos.line, (pos.col + 1).min(buf.line_len(pos.line))),
        EntryKind::UpperA => Pos::new(pos.line, buf.line_len(pos.line)),
        EntryKind::O | EntryKind::UpperO => pos,
    };
    match kind {
        EntryKind::O => return open_line(engine, buf, ctx, pos.line, true, count),
        EntryKind::UpperO => return open_line(engine, buf, ctx, pos.line, false, count),
        _ => {}
    }
    begin_session(engine, target, false, count)
}

/// `gi`/`gI`: insert at an explicit `target` position (where `gi`/`gI`
/// computed it already needs no buffer edit, unlike `o`/`O`).
pub(crate) fn enter_insert_at<B: TextBuffer>(
    engine: &mut VimEngine,
    _buf: &mut B,
    _ctx: &HostContext,
    target: Pos,
    count: usize,
) -> Vec<Effect> {
    begin_session(engine, target, false, count)
}

/// `R` with `count`.
pub(crate) fn enter_replace<B: TextBuffer>(
    engine: &mut VimEngine,
    _buf: &mut B,
    _ctx: &HostContext,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    begin_session(engine, pos, true, count)
}

fn begin_session(
    engine: &mut VimEngine,
    target: Pos,
    is_replace: bool,
    count: usize,
) -> Vec<Effect> {
    engine.set_primary_cursor(target);
    engine.curswant = None;
    engine.mode = if is_replace {
        Mode::Replace
    } else {
        Mode::Insert
    };
    engine.insert = Some(InsertState::new(is_replace, count.max(1), target));
    vec![
        Effect::UndoGroupBegin,
        Effect::ModeChanged(engine.mode.to_string()),
    ]
}

/// `o`/`O`: opens a new, empty line below/above `line` and starts a
/// session on it, auto-indented from `line`'s current text
/// ([`HostContext::autoindent`]).
fn open_line<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    line: usize,
    below: bool,
    count: usize,
) -> Vec<Effect> {
    let indent = ctx
        .autoindent
        .map(|f| f(&buf.line(line).unwrap_or_default()))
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
        return Vec::new();
    }
    let new_line = if below { line + 1 } else { line };
    let target = Pos::new(new_line, indent.chars().count());
    let effects = begin_session(engine, target, false, count);
    if let Some(state) = engine.insert.as_mut() {
        if !indent.is_empty() {
            state.pending_autoindent = Some((new_line, indent));
        }
    }
    effects
}

// ---------------------------------------------------------------------
// Per-key dispatch (live — records keys for the count/`.` repeat).
// ---------------------------------------------------------------------

pub(crate) fn handle_insert_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if matches!(key, Key::Named(NamedKey::Escape)) {
        return end_session(engine, buf, ctx);
    }
    if one_shot_active(engine) {
        return run_one_shot(engine, buf, ctx, key);
    }
    if let Some(state) = engine.insert.as_mut() {
        state.recorded.push((key.clone(), mods));
    }
    type_insert_key(engine, buf, ctx, key, mods)
}

pub(crate) fn handle_replace_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if matches!(key, Key::Named(NamedKey::Escape)) {
        return end_session(engine, buf, ctx);
    }
    if one_shot_active(engine) {
        return run_one_shot(engine, buf, ctx, key);
    }
    if let Some(state) = engine.insert.as_mut() {
        state.recorded.push((key.clone(), mods));
    }
    type_replace_key(engine, buf, ctx, key, mods)
}

fn one_shot_active(engine: &VimEngine) -> bool {
    matches!(
        engine.insert.as_ref().map(|s| &s.pending),
        Some(Pending::OneShotNormal)
    )
}

/// `Ctrl-O{cmd}`'s one key: feeds `key` to Normal mode's own dispatcher,
/// returning to Insert/Replace once that leaves no pending prefix or count
/// behind — i.e. once one whole command has run.
fn run_one_shot<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
) -> Vec<Effect> {
    let is_dollar = matches!(key, Key::Char('$'));
    engine.handle_normal_key(buf, ctx, key);
    if is_dollar {
        // `:h i_CTRL-O`: `Ctrl-O $` leaves the cursor after the last
        // character (as `A` would), not on it, so insertion still appends.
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

fn end_session<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
) -> Vec<Effect> {
    let Some(state) = engine.insert.clone() else {
        return Vec::new();
    };
    let is_replace = state.is_replace;
    if !is_replace {
        let kw = motion::Keyword::parse(&ctx.iskeyword);
        maybe_expand_abbrev(engine, buf, ctx, &kw);
    }
    let repeats = if state.broken { 1 } else { state.count };
    for _ in 1..repeats {
        for (key, mods) in state.recorded.clone() {
            apply_typed_key(engine, buf, ctx, key, mods, is_replace);
        }
    }
    finish_untyped_autoindent(engine, buf);
    let mut effects = Vec::new();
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
    engine.last_change = Some(LastChange {
        is_replace,
        count: repeats,
        keys: state.recorded,
    });
    engine.insert = None;
    engine.mode = Mode::Normal;
    engine.clamp_cursor_to_normal(buf);
    effects.push(Effect::ModeChanged(engine.mode.to_string()));
    effects
}

/// `.`: replays the last completed Insert/Replace session's typed keys at
/// the current cursor, `count_override` times if given (otherwise the
/// session's own recorded count).
pub(crate) fn repeat_last_change<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    count_override: Option<usize>,
) -> Vec<Effect> {
    let Some(last) = engine.last_change.clone() else {
        return Vec::new();
    };
    let times = count_override.unwrap_or(last.count).max(1);
    let pos = engine.primary_pos();
    engine.mode = if last.is_replace {
        Mode::Replace
    } else {
        Mode::Insert
    };
    engine.insert = Some(InsertState::new(last.is_replace, times, pos));
    engine.set_primary_cursor(pos);
    let mut effects = vec![Effect::UndoGroupBegin];
    for _ in 0..times {
        for (key, mods) in &last.keys {
            apply_typed_key(engine, buf, ctx, key.clone(), *mods, last.is_replace);
        }
    }
    finish_untyped_autoindent(engine, buf);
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
    effects.push(Effect::ModeChanged(engine.mode.to_string()));
    effects
}

fn apply_typed_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    mods: Modifiers,
    is_replace: bool,
) {
    if is_replace {
        type_replace_key(engine, buf, ctx, key, mods);
    } else {
        type_insert_key(engine, buf, ctx, key, mods);
    }
}

/// `:h 'autoindent'`: an indent inserted by `<CR>`/`o`/`O` that nothing
/// else was typed onto is removed again when the line is left (another
/// `<CR>`, or here, at `<Esc>`/session end).
fn finish_untyped_autoindent<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    strip_stale_autoindent(engine, buf);
}

// ---------------------------------------------------------------------
// Insert mode's own keys.
// ---------------------------------------------------------------------

fn type_insert_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if let Some(effects) = continue_pending(engine, buf, ctx, &key, false) {
        return effects;
    }
    match key {
        Key::Named(NamedKey::Left) => move_horizontal(engine, buf, -1),
        Key::Named(NamedKey::Right) => move_horizontal(engine, buf, 1),
        Key::Named(NamedKey::Up) => {
            break_session(engine);
            engine.move_v(buf, ctx, 1, false);
        }
        Key::Named(NamedKey::Down) => {
            break_session(engine);
            engine.move_v(buf, ctx, 1, true);
        }
        Key::Named(NamedKey::Home) => {
            engine.set_primary_cursor(Pos::new(engine.primary_pos().line, 0))
        }
        Key::Named(NamedKey::End) => {
            let pos = engine.primary_pos();
            engine.set_primary_cursor(Pos::new(pos.line, buf.line_len(pos.line)));
        }
        Key::Named(NamedKey::Backspace) => backspace(engine, buf),
        Key::Named(NamedKey::Delete) => delete_forward_char(engine, buf),
        Key::Named(NamedKey::Enter) => newline(engine, buf, ctx),
        Key::Named(NamedKey::Tab) => insert_tab(engine, buf, ctx),
        Key::Char(c) if mods.ctrl => return ctrl_char(engine, buf, ctx, c),
        Key::Char(c) => insert_literal(engine, buf, ctx, c),
        _ => {}
    }
    mark_zero_caret(engine, &key, mods);
    Vec::new()
}

/// Arrow keys (and only arrow keys) break the session's count/`.`-repeat
/// and close its undo group early.
fn break_session(engine: &mut VimEngine) {
    if let Some(state) = engine.insert.as_mut() {
        state.broken = true;
        state.undo_group_open = false;
    }
}

fn move_horizontal<B: TextBuffer>(engine: &mut VimEngine, buf: &B, delta: isize) {
    break_session(engine);
    let pos = engine.primary_pos();
    let max_col = buf.line_len(pos.line);
    let col = if delta < 0 {
        pos.col.saturating_sub(1)
    } else {
        (pos.col + 1).min(max_col)
    };
    engine.set_primary_cursor(Pos::new(pos.line, col));
}

fn insert_literal<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, c: char) {
    let kw = motion::Keyword::parse(&ctx.iskeyword);
    if motion::utf_class(c, &kw) != 2 {
        maybe_expand_abbrev(engine, buf, ctx, &kw);
    }
    engine.insert_char(buf, c);
    if let Some(state) = engine.insert.as_mut() {
        state.typed_text.push(c);
        state.pending_autoindent = None;
    }
}

/// `HostContext::abbrev_lookup`'s trigger: right before a non-keyword
/// character (this fn's caller) or a session boundary (`<CR>`/`<Esc>`)
/// would otherwise land next to the word just typed, looks it up and, if
/// it names an abbreviation, replaces it with the expansion in place. A
/// `Ctrl-V`-escaped character never reaches here (it inserts through its
/// own path), which is what suppresses expansion right after one.
fn maybe_expand_abbrev<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    kw: &motion::Keyword,
) {
    let Some(lookup) = ctx.abbrev_lookup else {
        return;
    };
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
    let Some(expansion) = lookup(&word) else {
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
    let indent = ctx
        .autoindent
        .map(|f| f(&indent_source))
        .unwrap_or_default();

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

/// Clears and, if the recorded autoindent is still untouched, deletes
/// line `line`'s whitespace-only content.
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

fn insert_tab<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext) {
    let pos = engine.primary_pos();
    let vcol = display_col_at_insert(buf, ctx, pos);
    let tabstop = ctx.tabstop.max(1);
    let width = tabstop - vcol % tabstop;
    if ctx.expandtab {
        for _ in 0..width {
            insert_literal(engine, buf, ctx, ' ');
        }
    } else {
        insert_literal(engine, buf, ctx, '\t');
    }
}

/// The display column the cursor sits at, for a position that may not
/// name an existing character (unlike [`motion::display_col`], which
/// looks one up) — what a `<Tab>` inserted right there expands against.
fn display_col_at_insert<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> usize {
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

fn backspace<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let pos = engine.primary_pos();
    if pos.col > 0 {
        let from = Pos::new(pos.line, pos.col - 1);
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
            delete_to_indent_or_start(engine, buf);
            Vec::new()
        }
        'h' | 'H' => {
            backspace(engine, buf);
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
        '@' => {
            reinsert(engine, buf, engine.last_inserted_text.clone());
            end_session(engine, buf, ctx)
        }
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
        'n' => vec![Effect::HostCommand("completion.next".into(), Vec::new())],
        'p' => vec![Effect::HostCommand("completion.prev".into(), Vec::new())],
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
        'e' | 'E' | 'y' | 'Y' => Vec::new(),
        _ => Vec::new(),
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
        backspace(engine, buf);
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
fn delete_to_indent_or_start<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let pos = engine.primary_pos();
    if pos.line > 0 && pos.col == 0 {
        backspace(engine, buf);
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
fn continue_pending<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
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
            if let Key::Char(reg) = key {
                let text = ctx
                    .register_lookup
                    .and_then(|f| f(*reg))
                    .unwrap_or_default();
                reinsert_mode_aware(engine, buf, text, is_replace);
            }
        }
        Pending::CtrlV => {
            if let Some(state) = engine.insert.as_mut() {
                state.pending = Pending::None;
            }
            match key {
                Key::Named(NamedKey::Tab) => {
                    reinsert_mode_aware(engine, buf, "\t".into(), is_replace)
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
                Key::Char(c) => reinsert_mode_aware(engine, buf, c.to_string(), is_replace),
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
                        reinsert_mode_aware(engine, buf, ch.to_string(), is_replace);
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
                        reinsert_mode_aware(engine, buf, ch.to_string(), is_replace);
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
            return Some(vec![Effect::HostCommand(
                format!("completion.{sub}"),
                Vec::new(),
            )]);
        }
    }
    Some(Vec::new())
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
    text: String,
    is_replace: bool,
) {
    if is_replace {
        for c in text.chars() {
            replace_char(engine, buf, c);
        }
    } else {
        reinsert(engine, buf, text);
    }
}

// ---------------------------------------------------------------------
// Replace mode's own keys.
// ---------------------------------------------------------------------

fn type_replace_key<B: TextBuffer>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    if let Some(effects) = continue_pending(engine, buf, ctx, &key, true) {
        return effects;
    }
    match key {
        Key::Named(NamedKey::Left) => move_horizontal(engine, buf, -1),
        Key::Named(NamedKey::Right) => move_horizontal(engine, buf, 1),
        Key::Named(NamedKey::Up) => {
            break_session(engine);
            engine.move_v(buf, ctx, 1, false);
        }
        Key::Named(NamedKey::Down) => {
            break_session(engine);
            engine.move_v(buf, ctx, 1, true);
        }
        Key::Named(NamedKey::Home) => {
            engine.set_primary_cursor(Pos::new(engine.primary_pos().line, 0))
        }
        Key::Named(NamedKey::End) => {
            let pos = engine.primary_pos();
            engine.set_primary_cursor(Pos::new(pos.line, buf.line_len(pos.line)));
        }
        Key::Named(NamedKey::Backspace) => replace_backspace(engine, buf),
        Key::Named(NamedKey::Delete) => delete_forward_char(engine, buf),
        Key::Named(NamedKey::Enter) => replace_newline(engine, buf),
        Key::Named(NamedKey::Tab) => replace_char(engine, buf, '\t'),
        Key::Char(c) if mods.ctrl => return ctrl_char(engine, buf, ctx, c),
        Key::Char(c) => replace_char(engine, buf, c),
        _ => {}
    }
    mark_zero_caret(engine, &key, mods);
    Vec::new()
}

fn replace_char<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, c: char) {
    let pos = engine.primary_pos();
    let orig = buf.char_at(pos);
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

fn replace_backspace<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B) {
    let Some(state) = engine.insert.as_mut() else {
        return;
    };
    let Some(undo) = state.replace_stack.pop() else {
        backspace(engine, buf);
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
    }
}

#[cfg(test)]
mod tests {
    use quadraui_text::{Key, Modifiers, NamedKey, Pos, Selection, TextBuffer, VecBuffer};

    use crate::{HostContext, Mode, VimEngine};

    fn keys(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext, s: &str) {
        for c in s.chars() {
            engine.handle_key(buf, ctx, Key::Char(c));
        }
    }

    /// `Ctrl-` held alongside whichever [`Key::Char`] the test sends next.
    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn esc(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext) {
        engine.handle_key(buf, ctx, Key::Named(NamedKey::Escape));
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
    fn ctrl_r_inserts_the_hosts_register_text() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext {
            register_lookup: Some(|c| (c == '"').then(|| "XY".to_string())),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "i");
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), ctrl());
        engine.handle_key(&mut buf, &ctx, Key::Char('"'));
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "XYab");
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

    #[test]
    fn abbrev_lookup_expands_on_a_trigger_character() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext {
            abbrev_lookup: Some(|w| (w == "teh").then(|| "the".to_string())),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "iteh ");
        esc(&mut engine, &mut buf, &ctx);
        assert_eq!(buf.text(), "the ");
    }

    #[test]
    fn abbrev_lookup_expands_on_esc_with_nothing_typed_after() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext {
            abbrev_lookup: Some(|w| (w == "teh").then(|| "the".to_string())),
            ..HostContext::default()
        };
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
}
