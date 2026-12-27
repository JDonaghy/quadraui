//! Search motions on top of [`crate::vim_regex`]: `/`, `?`, `n`, `N`, `*`,
//! `#`, `g*`, `g#`, search offsets (`/pat/e+1`, `:h search-offset`), and
//! `d`/`y`/`c`/… composed with any of these as an operator's motion
//! (`d/pat<CR>`, `dn`). `gn`/`gN` ([`gn_select`]/[`apply_operator_over_gn`],
//! `:h gn`) are a different motion family from `n`/`N`: if the cursor
//! already sits inside the last search pattern's match, that match is the
//! one they act on (in either direction); otherwise they search like
//! `n`/`N` and act on whatever they land on. Standalone, they select the
//! match as a Visual selection; `dgn`/`cgn`/`ygn` take it as the
//! operator's own text object, and (being a plain motion replayed by
//! keystroke, not a cached range) `cgn`/`dgn` dot-repeat onto the *next*
//! match the same way Neovim's own `*cgnX<Esc>.` does.
//!
//! `/` and `?` collect their pattern a key at a time in Normal mode
//! ([`PendingSearch`], driven by [`handle_pending_search_key`]) ended by
//! `<CR>`/`<Esc>`, the same way [`crate::engine::VimEngine`]'s other
//! multi-key chords (`f`, `g`, an operator's own `i`/`a` text object, …) do.
//! A host with its own command-line UI — a prompt widget that already
//! collects the typed pattern — skips that and calls
//! [`crate::engine::VimEngine::submit_search`] directly with the finished
//! text instead of replaying it key by key.
//!
//! Every search command shares one last-pattern/offset/direction state on
//! [`crate::engine::VimEngine`] (`last_search_*`), which `n`/`N` read and
//! every other command here writes — Vim's own single "last search
//! pattern" (`:h quote/`). `*`/`#`/`g*`/`g#` build their own pattern from
//! the word under the cursor, word-bounded (`\<word\>`) for `*`/`#`, bare
//! for `g*`/`g#` (`:h star`), and never consult `'smartcase'` even when a
//! typed `/`/`?` pattern does (`:h 'smartcase'`).
//!
//! An operator composed with a search motion (`d/pat<CR>`, `dn`) always
//! shifts the numbered register (`:h registers`, like `%`), is an entry in
//! the same motion table every other motion is (`n`/`N` through
//! [`repeat_motion`]) and funnels through [`crate::operator::apply_motion`]
//! like them — so `v`/`V`/`Ctrl-V` force it too — and
//! an `e[+-N]` search offset makes the range inclusive of the match's last
//! character instead of the usual exclusive motion.

use quadraui_text::{
    Effect, Key, NamedKey, Pos, Range, RegisterStore, Selection, Selections, TextBuffer,
};

use crate::engine::{HostContext, Mode, VimEngine, VisualKind};
use crate::motion;
use crate::operator;
use crate::vim_regex;

/// `/` or `?` waiting for the rest of its pattern, one key at a time.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PendingSearch {
    forward: bool,
    text: String,
    /// The operator this search is `d`/`y`/`c`/…'s own motion for
    /// (`d/pat<CR>`) — `None` for a plain `/`/`?` jump.
    operator: Option<operator::Pending>,
    /// The count typed before `/`/`?` (`3/pat<CR>`) or before the operator
    /// that owns this search (`2d/pat<CR>`) — how many times the search
    /// itself repeats once submitted (`:h count-search`), not a multiplier
    /// on the pattern.
    count: usize,
}

impl PendingSearch {
    pub(crate) fn new(forward: bool, count: usize) -> Self {
        Self {
            forward,
            text: String::new(),
            operator: None,
            count: count.max(1),
        }
    }

    pub(crate) fn for_operator(forward: bool, operator: operator::Pending, count: usize) -> Self {
        Self {
            forward,
            text: String::new(),
            operator: Some(operator),
            count: count.max(1),
        }
    }

    /// A pending search whose pattern is already fully typed — a host's
    /// own command-line UI handing the finished text straight to
    /// [`crate::engine::VimEngine::submit_search`] instead of replaying it
    /// key by key into [`handle_pending_search_key`].
    pub(crate) fn with_text(forward: bool, text: &str, count: usize) -> Self {
        Self {
            forward,
            text: text.to_string(),
            operator: None,
            count: count.max(1),
        }
    }

    /// Like [`Self::with_text`], but also carries the operator that was
    /// still pending when a host's own prompt widget took over the `/`/`?`
    /// keypress (`VimEngine::host_may_open_prompt`) instead of letting
    /// [`handle_pending_search_key`] collect the pattern itself —
    /// [`crate::engine::VimEngine::submit_search_with_registers`]'s own
    /// counterpart to [`Self::for_operator`] for that case, so `d/pat<CR>`
    /// still deletes through the match once the host hands `pat` back.
    pub(crate) fn for_operator_with_text(
        forward: bool,
        text: &str,
        operator: operator::Pending,
        count: usize,
    ) -> Self {
        Self {
            forward,
            text: text.to_string(),
            operator: Some(operator),
            count: count.max(1),
        }
    }
}

/// The key after `/`/`?` while [`PendingSearch`] is collecting its pattern —
/// [`crate::engine::VimEngine::handle_normal_key`]'s dispatch once
/// [`crate::engine::VimEngine::pending_search`] is waiting.
pub(crate) fn handle_pending_search_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    mut pending: PendingSearch,
    key: Key,
) -> Vec<Effect> {
    match key {
        Key::Named(NamedKey::Enter) => submit(engine, buf, ctx, reg, pending),
        Key::Named(NamedKey::Escape) => Vec::new(),
        Key::Named(NamedKey::Backspace) => {
            if pending.text.is_empty() {
                return Vec::new();
            }
            pending.text.pop();
            engine.pending_search = Some(pending);
            Vec::new()
        }
        Key::Char(c) => {
            pending.text.push(c);
            engine.pending_search = Some(pending);
            Vec::new()
        }
        _ => {
            engine.pending_search = Some(pending);
            Vec::new()
        }
    }
}

/// Finishes a search: parses `pending`'s typed text into pattern/offset/
/// chained-search (`:h //;`), records it as the engine's last search,
/// repeats the jump `pending.count` times, and — when `pending.operator` is
/// set — applies that operator over the motion from wherever the cursor
/// started to wherever the search landed.
pub(crate) fn submit<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: PendingSearch,
) -> Vec<Effect> {
    let delim = if pending.forward { '/' } else { '?' };
    let parsed = split_search_cmdline(&pending.text, delim);
    let pattern = if parsed.pattern.is_empty() {
        // A bare `/<CR>`/`?<CR>` (or `//`/`??`) reuses the last pattern.
        engine.last_search_pattern.clone()
    } else {
        parsed.pattern
    };
    if pattern.is_empty() {
        // Vim's own bell-on-failure — read back by a macro replay to abort
        // (`crate::macros`), the same as any other failing motion.
        engine.command_failed = true;
        return vec![Effect::Message(
            "E35: No previous regular expression".to_string(),
        )];
    }

    let start = engine.primary_pos();
    engine.last_search_pattern = pattern;
    engine.last_search_offset = parsed.offset;
    engine.last_search_smartcase_applies = true;
    engine.last_search_forward = pending.forward;

    let mut effects = step(engine, buf, ctx, pending.forward, pending.count);

    if let Some(op) = pending.operator {
        // The operator's range runs from where the cursor started — put it
        // back there (the search already moved it), so a linewise `y`
        // restores the column it started on.
        let end = engine.primary_pos();
        engine.set_primary_cursor(start);
        if end != start {
            let m = search_motion(end, &engine.last_search_offset, Vec::new());
            effects.extend(operator::apply_motion(engine, buf, ctx, reg, op, start, m));
        }
    }

    if let Some((forward, rest)) = parsed.chained {
        let next = PendingSearch::with_text(forward, &rest, 1);
        effects.extend(submit(engine, buf, ctx, reg, next));
    }

    effects
}

/// `n` (`forward == true` already folds in whether the last search itself
/// went forward) / `N`, repeated `count` times — shared by the plain
/// Normal-mode motion and `*`/`#`/`g*`/`g#`'s own first jump.
pub(crate) fn step<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> Vec<Effect> {
    let original = engine.primary_pos();
    let (pos, effects) = step_target(engine, buf, ctx, forward, count);
    // `/`, `?`, `n`, `N`, `*`, `#` all set the pcmark and push a jump-list
    // entry once per command, regardless of `count` (`:h jumplist`) — a
    // no-op when the search failed outright (`pos` never moved) or landed
    // on the same line it started from.
    engine.record_jump(original, pos.line);
    engine.set_primary_cursor(pos);
    engine.curswant = None;
    effects
}

/// Where [`step`] lands, without moving the cursor: the last match found
/// before any failure (the cursor's own position when the first one
/// fails), and the messages on the way. A failure sets
/// [`VimEngine::command_failed`].
fn step_target<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> (Pos, Vec<Effect>) {
    let original = engine.primary_pos();
    if engine.last_search_pattern.is_empty() {
        // Vim's own bell-on-failure — read back by a macro replay to abort
        // (`crate::macros`), the same as any other failing motion.
        engine.command_failed = true;
        return (original, Vec::new());
    }
    let pattern = engine.last_search_pattern.clone();
    let offset = engine.last_search_offset.clone();
    let smartcase_applies = engine.last_search_smartcase_applies;
    let mut pos = original;
    let mut effects = Vec::new();
    for _ in 0..count.max(1) {
        match find_next(buf, ctx, &pattern, smartcase_applies, pos, forward) {
            Ok(Hit::Found {
                start,
                end,
                wrapped,
            }) => {
                if wrapped {
                    effects.push(Effect::Message(wrap_message(forward)));
                }
                let landing = offset_cursor(buf, &offset, start, end).unwrap_or(start);
                pos = operator::clamp_cursor_col(buf, landing);
            }
            Ok(Hit::NoMatchInDirection) => {
                effects.push(Effect::Message(no_match_in_direction_message(
                    forward, &pattern,
                )));
                // Vim's own bell-on-failure — read back by a macro replay
                // to abort (`crate::macros`), the same as any other
                // failing motion.
                engine.command_failed = true;
                break;
            }
            Ok(Hit::NoMatchAtAll) => {
                effects.push(Effect::Message(format!(
                    "E486: Pattern not found: {pattern}"
                )));
                engine.command_failed = true;
                break;
            }
            Err(msg) => {
                effects.push(Effect::Message(msg));
                engine.command_failed = true;
                break;
            }
        }
    }
    (pos, effects)
}

/// `n`/`N` as an entry in the motion table ([`operator::resolve_key`]):
/// the last search repeated `count` times from the cursor. Nothing to move
/// to when it lands back where it started.
pub(crate) fn repeat_motion<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> operator::Resolved {
    let from = engine.primary_pos();
    let (to, effects) = step_target(engine, buf, ctx, forward, count);
    if to == from {
        return operator::Resolved::Failed(effects);
    }
    operator::Resolved::Motion(search_motion(to, &engine.last_search_offset, effects))
}

/// A search landing on `to` as a motion (`:h search-offset`): linewise
/// exactly when the offset is a line offset (`/pat/+1`), inclusive with an
/// `e[+-N]` offset, otherwise exclusive. Always shifts the numbered
/// register, even on one line (`:h registers`, same as `%`).
fn search_motion(to: Pos, offset: &str, effects: Vec<Effect>) -> operator::Motion {
    let kind = if search_offset_is_linewise(offset) {
        operator::MotionKind::Linewise
    } else if offset.trim().starts_with('e') {
        operator::MotionKind::Inclusive
    } else {
        operator::MotionKind::Exclusive
    };
    let mut m = operator::Motion::new(to, kind, operator::Landing::Jump).numbered();
    m.effects = effects;
    m
}

/// `*`/`#` (`whole_word`) or `g*`/`g#` (not) — builds a pattern from the
/// word nearest the cursor (`:h star`) and jumps to it `count` times, the
/// same as submitting that pattern through `/`/`?` would.
pub(crate) fn search_word_under_cursor<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    whole_word: bool,
    count: usize,
) -> Vec<Effect> {
    let pos = engine.primary_pos();
    let Some((word, start)) = star_word_under_cursor(buf, ctx, pos) else {
        // Vim's own bell-on-failure — read back by a macro replay to abort
        // (`crate::macros`), the same as any other failing motion.
        engine.command_failed = true;
        return vec![Effect::Message("E348: No string under cursor".to_string())];
    };
    // Vim places the cursor on the identified word's start first, so the
    // search finds the *next* occurrence rather than this one.
    engine.set_primary_cursor(start);
    engine.curswant = None;
    let escaped = vim_regex::escape_vim_literal(&word, true);
    engine.last_search_pattern = if whole_word {
        format!("\\<{escaped}\\>")
    } else {
        escaped
    };
    engine.last_search_offset.clear();
    engine.last_search_smartcase_applies = false;
    engine.last_search_forward = forward;
    step(engine, buf, ctx, forward, count)
}

/// `gn`/`gN`'s own match, `count` times — like [`step`], but reports the
/// match's own span (for selecting/operating on its exact text) rather
/// than moving the cursor there. `None` on the same failures `step` has
/// (no pattern, no match in the requested direction without `'wrapscan'`,
/// no match anywhere), having already set [`VimEngine::command_failed`].
///
/// Differs from a plain `/`/`n`/`N` in one way (`:h gn`): if the cursor
/// already sits *inside* a match — not just at its start — that match is
/// the one `gn`/`gN` act on, in either direction, rather than a plain
/// `n`/`N`'s own "always skip whatever's under the cursor" rule. Only the
/// *first* of a counted `gn`/`gN` checks this; every repeat after that
/// must move past whatever it just found, same as `n`/`N` always do.
fn gn_match<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> Option<(Pos, Pos)> {
    if engine.last_search_pattern.is_empty() {
        engine.command_failed = true;
        return None;
    }
    let pattern = engine.last_search_pattern.clone();
    let smartcase_applies = engine.last_search_smartcase_applies;
    let compiled = match compile_pattern(ctx, &pattern, smartcase_applies) {
        Ok(compiled) => compiled,
        Err(_) => {
            engine.command_failed = true;
            return None;
        }
    };
    let text = buf.text();
    let mut pos = engine.primary_pos();
    let mut found = None;
    for i in 0..count.max(1) {
        let pos_byte = pos_to_byte(buf, pos);
        let on_match = (i == 0)
            .then(|| match_containing(&compiled, &text, pos_byte))
            .flatten();
        let next = on_match.or_else(|| {
            if forward {
                next_match_after(&compiled, &text, pos_byte).or_else(|| {
                    ctx.wrapscan
                        .then(|| first_match_at_or_after(&compiled, &text, 0))
                        .flatten()
                })
            } else {
                let (last_before, any_match) = last_match_before(&compiled, &text, pos_byte);
                last_before.or_else(|| {
                    (any_match && ctx.wrapscan)
                        .then(|| last_match_overall(&compiled, &text))
                        .flatten()
                })
            }
        });
        let Some((start_byte, end_byte)) = next else {
            engine.command_failed = true;
            return None;
        };
        let (start, end) = (byte_to_pos(&text, start_byte), byte_to_pos(&text, end_byte));
        found = Some((start, end));
        pos = start;
    }
    found
}

/// Standalone `gn`/`gN` (`:h gn`): selects the match as a Visual selection,
/// the same as a fresh `v{motion}` would.
pub(crate) fn gn_select<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> Vec<Effect> {
    let Some((start, end)) = gn_match(engine, buf, ctx, forward, count) else {
        return Vec::new();
    };
    engine.selections = Selections::single(Selection::new(start, last_char_of(buf, end)));
    engine.mode = Mode::Visual(VisualKind::Char);
    engine.curswant = None;
    vec![Effect::ModeChanged(engine.mode.to_string())]
}

/// Visual-mode `gn`/`gN` (`:h gn`): extends the selection's `head` to the
/// last character of the next match (`gn`) or the start of the previous
/// one (`gN`), keeping the anchor and the Visual kind. A match the head
/// already sits inside, short of the end it extends to, is the one it
/// extends over; each repeat moves on to the next.
pub(crate) fn gn_extend<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    ctx: &HostContext,
    forward: bool,
    count: usize,
) -> Vec<Effect> {
    if engine.last_search_pattern.is_empty() {
        engine.command_failed = true;
        return Vec::new();
    }
    let pattern = engine.last_search_pattern.clone();
    let smartcase_applies = engine.last_search_smartcase_applies;
    let matches = match find_matches(buf, ctx, &pattern, smartcase_applies) {
        Ok(matches) if !matches.is_empty() => matches,
        Ok(_) | Err(_) => {
            engine.command_failed = true;
            return Vec::new();
        }
    };
    let mut head = engine.primary_pos();
    for _ in 0..count.max(1) {
        let next = if forward {
            matches
                .iter()
                .map(|&(_, end)| last_char_of(buf, end))
                .find(|&last| last > head)
                .or_else(|| ctx.wrapscan.then(|| last_char_of(buf, matches[0].1)))
        } else {
            matches
                .iter()
                .rev()
                .map(|&(start, _)| start)
                .find(|&start| start < head)
                .or_else(|| ctx.wrapscan.then(|| matches.last().expect("non-empty").0))
        };
        let Some(next) = next else {
            engine.command_failed = true;
            return Vec::new();
        };
        head = next;
    }
    engine.set_primary_cursor(head);
    engine.curswant = None;
    Vec::new()
}

/// `dgn`/`cgn`/`ygn` and their `gN` equivalents: applies `pending`'s
/// operator over the match's own exact span, inclusive both ends — never
/// the `:h exclusive-linewise` adjustment a plain exclusive motion gets,
/// since a search match is never promoted to linewise.
pub(crate) fn apply_operator_over_gn<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    pending: operator::Pending,
    forward: bool,
    count: usize,
) -> Vec<Effect> {
    let Some((start, end)) = gn_match(engine, buf, ctx, forward, count) else {
        return Vec::new();
    };
    operator::apply_charwise(
        engine,
        buf,
        ctx,
        reg,
        pending,
        Range::new(start, end),
        true,
        false,
    )
}

/// `end` (exclusive, possibly at column 0 of the line after the match's
/// last character) pulled back onto the match's own last character —
/// [`gn_select`]'s own Visual `head`, which (unlike an operator's
/// exclusive-end `Range`) names a character, not a splice point.
fn last_char_of<B: TextBuffer + ?Sized>(buf: &B, end: Pos) -> Pos {
    if end.col == 0 && end.line > 0 {
        let prev = end.line - 1;
        Pos::new(prev, buf.line_len(prev).saturating_sub(1))
    } else {
        Pos::new(end.line, end.col.saturating_sub(1))
    }
}

// ---------------------------------------------------------------------
// Matching: `vim_regex` over the whole buffer, converted to `Pos`.
// ---------------------------------------------------------------------

/// One search attempt's outcome: a landing match (`wrapped` when it only
/// exists because `'wrapscan'` let the search continue from the other end
/// of the buffer), every match existing but none in the requested
/// direction without wrapping, or no match anywhere at all.
enum Hit {
    Found { start: Pos, end: Pos, wrapped: bool },
    NoMatchInDirection,
    NoMatchAtAll,
}

/// The next/previous match of `pattern` from `from`, honouring
/// `'wrapscan'`. `Err` is a pattern compile error (an invalid regex), not a
/// missing match.
///
/// Unlike [`find_matches`], this never materializes every match in the
/// buffer: `n`/`N`/`*`/`#` only ever land on the one match nearest `from`,
/// so a forward search runs [`vim_regex::Compiled::captures_at`]
/// straight from `from` — cost proportional to the distance to that match,
/// not the buffer's size or its total match count — and a backward search
/// stops as soon as it passes `from`, falling through to a full scan only
/// for the rarer case of wrapping around to the buffer's last match.
fn find_next<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pattern: &str,
    smartcase_applies: bool,
    from: Pos,
    forward: bool,
) -> Result<Hit, String> {
    let compiled = compile_pattern(ctx, pattern, smartcase_applies)?;
    let text = buf.text();
    let from_byte = pos_to_byte(buf, from);
    if forward {
        if let Some((start, end)) = next_match_after(&compiled, &text, from_byte) {
            return Ok(found_at(&text, start, end, false));
        }
        return Ok(match first_match_at_or_after(&compiled, &text, 0) {
            Some((start, end)) if ctx.wrapscan => found_at(&text, start, end, true),
            Some(_) => Hit::NoMatchInDirection,
            None => Hit::NoMatchAtAll,
        });
    }
    let (last_before, any_match) = last_match_before(&compiled, &text, from_byte);
    if let Some((start, end)) = last_before {
        return Ok(found_at(&text, start, end, false));
    }
    if !any_match {
        return Ok(Hit::NoMatchAtAll);
    }
    if !ctx.wrapscan {
        return Ok(Hit::NoMatchInDirection);
    }
    let (start, end) =
        last_match_overall(&compiled, &text).expect("`any_match` confirmed a match exists");
    Ok(found_at(&text, start, end, true))
}

/// [`Hit::Found`] for a match reported as byte offsets into `text`.
fn found_at(text: &str, start: usize, end: usize, wrapped: bool) -> Hit {
    Hit::Found {
        start: byte_to_pos(text, start),
        end: byte_to_pos(text, end),
        wrapped,
    }
}

/// Compiles `pattern` against `ctx`'s case-folding and `'iskeyword'`
/// settings — the shared first step of every match-finding path in this
/// module ([`find_matches`], [`find_next`], `gn_match`).
fn compile_pattern(
    ctx: &HostContext,
    pattern: &str,
    smartcase_applies: bool,
) -> Result<vim_regex::Compiled, String> {
    let keyword = motion::Keyword::parse(&ctx.iskeyword);
    let (class, class_no_digits) = keyword.regex_class_bodies();
    vim_regex::compile_with_keyword_class(
        pattern,
        ctx.ignorecase,
        ctx.smartcase,
        smartcase_applies,
        "",
        None,
        (&class, &class_no_digits),
        true,
    )
}

/// Visits every non-overlapping match in `text`, in ascending byte order —
/// the same stepping rule [`find_matches`] uses — until `visit` returns
/// `false`. Never materializes the matches it visits into a `Vec`; a
/// caller that only needs one of them (the first, the last before some
/// byte offset, …) stops the scan the moment it has its answer instead of
/// paying for every remaining match.
///
/// `visit` sees each match's *reported* span (honouring `\zs`/`\ze`, via
/// [`vim_regex::Compiled::span`]), same as [`find_matches`] — but the scan
/// itself still steps past the raw, untrimmed match, the same non-overlap
/// rule [`vim_regex::Compiled::match_spans`] uses.
fn scan_matches(
    compiled: &vim_regex::Compiled,
    text: &str,
    mut visit: impl FnMut(usize, usize) -> bool,
) {
    let mut pos = 0;
    while let Some(caps) = compiled.captures_at(text, pos) {
        let m0 = caps.get(0).expect("group 0 always matches");
        let raw_end = m0.end();
        let (start, end) = compiled.span(&caps);
        if !visit(start, end) {
            return;
        }
        pos = if raw_end > pos { raw_end } else { pos + 1 };
        while pos < text.len() && !text.is_char_boundary(pos) {
            pos += 1;
        }
        if pos > text.len() {
            return;
        }
    }
}

/// The first match starting at-or-after byte offset `at`, as its
/// *reported* `(start, end)` byte-offset span (honouring `\zs`/`\ze`) — one
/// targeted engine search, not a scan.
fn first_match_at_or_after(
    compiled: &vim_regex::Compiled,
    text: &str,
    at: usize,
) -> Option<(usize, usize)> {
    let caps = compiled.captures_at(text, at)?;
    Some(compiled.span(&caps))
}

/// The first *canonical* match (in [`scan_matches`]'s own non-overlapping
/// enumeration order) that starts strictly after byte offset `from` —
/// `n`/`*`'s forward search, and `gn`'s repeat-count iterations after the
/// first.
///
/// Not the same as [`first_match_at_or_after`]`(from + 1)`: a match
/// containing `from` doesn't count, and scanning resumes from *its* end,
/// not from `from + 1`. For a pattern that can also match starting one
/// byte later — `\w\+` on `"foo"`, which the shorter `"oo"` alone also
/// satisfies — searching raw from `from + 1` would find that shorter,
/// overlapping match instead of the next *canonical* one `scan_matches`
/// would ever actually enumerate; `:h search-offset`'s own corpus catches
/// exactly this (`/\w\+` from the `f` in `"foo bar"` must land on `"bar"`,
/// not on `"oo"`). Still stops scanning as soon as it has its answer,
/// rather than continuing to the end of `text`.
fn next_match_after(
    compiled: &vim_regex::Compiled,
    text: &str,
    from: usize,
) -> Option<(usize, usize)> {
    let mut past_from = false;
    let mut result = None;
    scan_matches(compiled, text, |start, end| {
        if past_from {
            result = Some((start, end));
            return false;
        }
        if end <= from {
            return true;
        }
        if start > from {
            result = Some((start, end));
            false
        } else {
            // `from` sits inside this match (or right at its start); the
            // canonical successor — found on the next visit — is the
            // answer, not this one.
            past_from = true;
            true
        }
    });
    result
}

/// The match [`match_containing`] would act on if `byte_pos` falls inside
/// one, plus whether *any* match exists in `text` at all — the two things
/// a backward search needs to decide between landing on a match, reporting
/// no match in that direction, or (with `'wrapscan'`) falling through to
/// [`last_match_overall`]. Stops scanning as soon as it passes `byte_pos`.
fn last_match_before(
    compiled: &vim_regex::Compiled,
    text: &str,
    byte_pos: usize,
) -> (Option<(usize, usize)>, bool) {
    let mut last_before = None;
    let mut any_match = false;
    scan_matches(compiled, text, |start, end| {
        any_match = true;
        if start < byte_pos {
            last_before = Some((start, end));
            true
        } else {
            false
        }
    });
    (last_before, any_match)
}

/// The very last match in `text`, scanning every one of them — only used
/// for the `'wrapscan'` fallback once [`last_match_before`] has already
/// found none before the cursor, so this full scan is never on the common
/// path of a backward search that lands on a nearby earlier match.
fn last_match_overall(compiled: &vim_regex::Compiled, text: &str) -> Option<(usize, usize)> {
    let mut last = None;
    scan_matches(compiled, text, |start, end| {
        last = Some((start, end));
        true
    });
    last
}

/// The match containing `byte_pos` (`start <= byte_pos < end`), or `None`
/// if `byte_pos` falls in a gap between matches — `gn`/`gN`'s own "already
/// inside a match" check (`:h gn`). Matches are non-overlapping and
/// enumerated in ascending order, so the first one ending after `byte_pos`
/// is the only candidate; this stops there rather than scanning further.
fn match_containing(
    compiled: &vim_regex::Compiled,
    text: &str,
    byte_pos: usize,
) -> Option<(usize, usize)> {
    let mut found = None;
    scan_matches(compiled, text, |start, end| {
        if end > byte_pos {
            if start <= byte_pos {
                found = Some((start, end));
            }
            false
        } else {
            true
        }
    });
    found
}

/// `pos`'s byte offset into `buf`'s joined text ([`TextBuffer::text`]'s own
/// `"\n"`-joined shape) — the inverse of [`byte_to_pos`]. Costs
/// O(`pos.line` + `pos.col`): proportional to how far into the document
/// `pos` sits, not to the document's total size.
fn pos_to_byte<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> usize {
    let mut byte = 0;
    for line in 0..pos.line {
        byte += buf.line(line).map_or(0, |l| l.len()) + 1;
    }
    if let Some(line) = buf.line(pos.line) {
        byte += line
            .char_indices()
            .nth(pos.col)
            .map_or(line.len(), |(b, _)| b);
    }
    byte
}

/// The inverse of [`pos_to_byte`]: the [`Pos`] byte offset `byte` names in
/// `text`. A one-shot [`ByteToPosConverter`] scan from byte `0` — cheap
/// enough for the handful of times [`find_next`]/`gn_match` call this per
/// search (once or twice for the match they land on), unlike the O(match
/// count) conversions [`find_matches`] used to need for every match in the
/// buffer.
fn byte_to_pos(text: &str, byte: usize) -> Pos {
    ByteToPosConverter::new(text).convert(byte)
}

/// Every non-overlapping match of `pattern` over the whole buffer, as
/// `(start, end)` [`Pos`] pairs — [`quadraui_text::TextBuffer::text`] joined
/// with `vim_regex`'s own byte-offset matches converted back through
/// [`ByteToPosConverter`].
///
/// Test-only: [`find_next`]/`gn_match` — the production callers this used
/// to have — now use [`scan_matches`] and its callers instead, which never
/// materialize a match list at all. Kept for the two tests below that pin
/// [`ByteToPosConverter`]'s linear-conversion behaviour and its multibyte
/// column counting; both would otherwise need their own ad hoc rebuild of
/// the same whole-buffer-match-list walk.
///
/// [`vim_regex::Compiled::match_spans`] reports matches in ascending,
/// non-overlapping byte order, so every start/end pair this walks is
/// non-decreasing end to end. [`ByteToPosConverter`] exploits that to convert
/// the whole list in one forward pass over `text` rather than rescanning from
/// byte 0 for every offset — the naive approach was O(buffer_len ×
/// match_count).
#[cfg(test)]
fn find_matches<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pattern: &str,
    smartcase_applies: bool,
) -> Result<Vec<(Pos, Pos)>, String> {
    let keyword = motion::Keyword::parse(&ctx.iskeyword);
    let (class, class_no_digits) = keyword.regex_class_bodies();
    let compiled = vim_regex::compile_with_keyword_class(
        pattern,
        ctx.ignorecase,
        ctx.smartcase,
        smartcase_applies,
        "",
        None,
        (&class, &class_no_digits),
        true,
    )?;
    let text = buf.text();
    let mut converter = ByteToPosConverter::new(&text);
    Ok(compiled
        .match_spans(&text)
        .into_iter()
        .map(|(start, end)| (converter.convert(start), converter.convert(end)))
        .collect())
}

/// Converts a non-decreasing sequence of byte offsets into `text` (as
/// [`quadraui_text::TextBuffer::text`] builds it: lines joined with `\n`)
/// into the [`Pos`] (line, `char` column) each names, in one forward pass.
///
/// [`Self::convert`] must be called with byte offsets in non-decreasing
/// order — it resumes scanning from wherever the previous call left off
/// rather than rescanning `text` from byte 0, so the whole sequence costs
/// O(`text.len()`) total instead of O(`text.len()` × calls).
struct ByteToPosConverter<'a> {
    text: &'a str,
    byte: usize,
    line: usize,
    col: usize,
}

impl<'a> ByteToPosConverter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            line: 0,
            col: 0,
        }
    }

    fn convert(&mut self, target: usize) -> Pos {
        let bytes = self.text.as_bytes();
        let target = target.min(bytes.len());
        while self.byte < target {
            let b = bytes[self.byte];
            if b == b'\n' {
                self.line += 1;
                self.col = 0;
            } else if (b & 0xC0) != 0x80 {
                // Count a char at its leading byte; continuation bytes
                // (`10xxxxxx`) belong to the char already counted.
                self.col += 1;
            }
            self.byte += 1;
        }
        Pos::new(self.line, self.col)
    }
}

// ---------------------------------------------------------------------
// Search offsets (`:h search-offset`).
// ---------------------------------------------------------------------

/// Whether `offset` (`self.last_search_offset`/a just-parsed one) is a
/// *line* offset (`/pat/+1`, `/pat/-1`, `/pat/0`) rather than an `e`/`s`/`b`
/// character offset — a line offset makes an operator's search motion
/// linewise instead of charwise (`:h search-offset`).
pub(crate) fn search_offset_is_linewise(offset: &str) -> bool {
    let off = offset.trim();
    !off.is_empty() && !off.starts_with(['e', 's', 'b'])
}

/// Resolves `offset` against a match span into a final cursor [`Pos`], or
/// `None` when there is no offset (land on the match's own start).
fn offset_cursor<B: TextBuffer + ?Sized>(
    buf: &B,
    offset: &str,
    start: Pos,
    end: Pos,
) -> Option<Pos> {
    let off = offset.trim();
    if off.is_empty() {
        return None;
    }
    let (kind, num_str) = match off.chars().next() {
        Some(c @ ('e' | 's' | 'b')) => (c, &off[1..]),
        _ => ('l', off),
    };
    let num = parse_offset_num(num_str);
    if kind == 'l' {
        let max = buf.line_count().saturating_sub(1) as isize;
        let line = (start.line as isize + num).clamp(0, max.max(0)) as usize;
        return Some(motion::first_non_blank(buf, line));
    }
    let base = if kind == 'e' {
        let end_idx = pos_to_char_index(buf, end);
        let start_idx = pos_to_char_index(buf, start);
        end_idx.saturating_sub(1).max(start_idx)
    } else {
        pos_to_char_index(buf, start)
    };
    let total = total_chars(buf);
    let target = (base as isize + num).clamp(0, total as isize) as usize;
    Some(char_index_to_pos(buf, target))
}

fn parse_offset_num(num_str: &str) -> isize {
    if num_str.is_empty() {
        0
    } else if num_str == "+" {
        1
    } else if num_str == "-" {
        -1
    } else {
        let cleaned = num_str.strip_prefix('+').unwrap_or(num_str);
        cleaned.parse().unwrap_or(0)
    }
}

/// `pos`'s index in the buffer's flattened `char` stream (every line's
/// `char`s plus one for each `\n` between lines) — what an `e`/`s`/`b`
/// search offset's character count steps by.
fn pos_to_char_index<B: TextBuffer + ?Sized>(buf: &B, pos: Pos) -> usize {
    let mut idx = 0;
    for line in 0..pos.line {
        idx += buf.line_len(line) + 1;
    }
    idx + pos.col
}

/// The inverse of [`pos_to_char_index`], clamped to the buffer's last
/// position if `idx` overruns it.
fn char_index_to_pos<B: TextBuffer + ?Sized>(buf: &B, mut idx: usize) -> Pos {
    for line in 0..buf.line_count() {
        let len = buf.line_len(line);
        if idx <= len {
            return Pos::new(line, idx);
        }
        idx -= len + 1;
    }
    let last = buf.line_count().saturating_sub(1);
    Pos::new(last, buf.line_len(last))
}

/// The buffer's total flattened `char` count (see [`pos_to_char_index`]).
fn total_chars<B: TextBuffer + ?Sized>(buf: &B) -> usize {
    let mut n = 0;
    let lines = buf.line_count();
    for line in 0..lines {
        n += buf.line_len(line);
        if line + 1 < lines {
            n += 1;
        }
    }
    n
}

fn wrap_message(forward: bool) -> String {
    if forward {
        "search hit BOTTOM, continuing at TOP".to_string()
    } else {
        "search hit TOP, continuing at BOTTOM".to_string()
    }
}

fn no_match_in_direction_message(forward: bool, pattern: &str) -> String {
    if forward {
        format!("E385: search hit BOTTOM without match for: {pattern}")
    } else {
        format!("E384: search hit TOP without match for: {pattern}")
    }
}

// ---------------------------------------------------------------------
// Command-line text: pattern / offset / chained search (`:h //;`).
// ---------------------------------------------------------------------

struct SearchCmdline {
    pattern: String,
    offset: String,
    /// A `;/next` or `;?next` tail (`:h //;`) — the direction for the next
    /// search plus everything after that second delimiter.
    chained: Option<(bool, String)>,
}

/// Splits the text typed after a `/`/`?` (not including that leading
/// delimiter) into its pattern, trailing offset and any `;`-chained second
/// search. `delim` is which of `/`/`?` is the active one, so an escaped
/// `\/` inside a `?`-search pattern (or vice versa) isn't mistaken for the
/// close.
fn split_search_cmdline(raw: &str, delim: char) -> SearchCmdline {
    let chars: Vec<char> = raw.chars().collect();
    let mut pattern = String::new();
    let mut i = 0;
    let mut closed = false;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            pattern.push(chars[i]);
            pattern.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] == delim {
            closed = true;
            i += 1;
            break;
        }
        pattern.push(chars[i]);
        i += 1;
    }

    let mut offset = String::new();
    if closed {
        while i < chars.len() && matches!(chars[i], 'e' | 's' | 'b' | '+' | '-' | '0'..='9') {
            offset.push(chars[i]);
            i += 1;
        }
    }

    let mut chained = None;
    if i < chars.len() && chars[i] == ';' {
        if let Some(&next) = chars.get(i + 1) {
            let dir = match next {
                '/' => Some(true),
                '?' => Some(false),
                _ => None,
            };
            if let Some(forward) = dir {
                chained = Some((forward, chars[i + 2..].iter().collect::<String>()));
            }
        }
    }

    SearchCmdline {
        pattern,
        offset,
        chained,
    }
}

// ---------------------------------------------------------------------
// `*`/`#`/`g*`/`g#`'s own word-under-cursor.
// ---------------------------------------------------------------------

/// The word `*`/`#`/`g*`/`g#` act on: Vim's `nv_ident` doesn't require the
/// cursor to already sit on a keyword character — when it doesn't, it scans
/// forward on the current line for the first one before giving up. Returns
/// the word plus the [`Pos`] of its first character.
fn star_word_under_cursor<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    pos: Pos,
) -> Option<(String, Pos)> {
    let keyword = motion::Keyword::parse(&ctx.iskeyword);
    let line = buf.line(pos.line)?;
    let chars: Vec<char> = line.chars().collect();
    let mut i = pos.col;
    while i < chars.len() && !keyword.contains(chars[i]) {
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let start = (0..=i)
        .rev()
        .take_while(|&j| keyword.contains(chars[j]))
        .last()
        .unwrap_or(i);
    let end = (i..chars.len())
        .take_while(|&j| keyword.contains(chars[j]))
        .last()
        .map(|j| j + 1)
        .unwrap_or(i + 1);
    Some((
        chars[start..end].iter().collect(),
        Pos::new(pos.line, start),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    #[test]
    fn star_wraps_and_reports_it_via_message() {
        // Only two "foo"s on the line; starting from the last one, `*` has
        // nowhere forward to go without wrapping.
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 8));

        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('*'));

        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::Message(m) if m.contains("search hit BOTTOM"))),
            "expected a wrap message, got {effects:?}"
        );
    }

    #[test]
    fn slash_with_no_match_sets_command_failed() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        for c in "/nope".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        // Vim's own bell-on-failure, read back by `crate::macros::play` to
        // abort a macro right here instead of running its later keys as if
        // the search had landed somewhere.
        assert!(engine.command_failed);
    }

    #[test]
    fn n_with_no_previous_pattern_sets_command_failed() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('n'));
        assert!(engine.command_failed);
    }

    #[test]
    fn star_with_no_word_under_cursor_sets_command_failed() {
        let mut buf = VecBuffer::from_text("   ");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('*'));
        assert!(engine.command_failed);
    }

    #[test]
    fn d_search_motion_is_exclusive_and_one_undo_group() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('/')));
        for c in "baz".chars() {
            effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char(c)));
        }
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter)));

        assert_eq!(buf.text(), "baz");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert_eq!(
            effects
                .iter()
                .filter(|e| matches!(e, Effect::UndoGroupBegin))
                .count(),
            1,
            "expected exactly one UndoGroupBegin: {effects:?}"
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| matches!(e, Effect::UndoGroupEnd))
                .count(),
            1,
            "expected exactly one UndoGroupEnd: {effects:?}"
        );
    }

    #[test]
    fn slash_pattern_with_e_offset_lands_on_the_last_matched_character() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        for c in "/bar/e".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 6));
    }

    #[test]
    fn n_repeats_the_last_search_direction() {
        let mut buf = VecBuffer::from_text("foo x foo x foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        for c in "/foo".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 6));
        engine.handle_key(&mut buf, &ctx, Key::Char('n'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 12));
    }

    #[test]
    fn nowrapscan_stays_put_without_a_match_in_direction() {
        let mut buf = VecBuffer::from_text("foo\nx");
        let ctx = HostContext {
            wrapscan: false,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        let effects = engine.submit_search(&mut buf, &ctx, "foo", true, 1);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::Message(m) if m.starts_with("E385"))),
            "expected an E385 message, got {effects:?}"
        );
    }

    #[test]
    fn find_matches_is_linear_in_buffer_size_not_buffer_size_times_match_count() {
        // A few hundred KB with a match on every line is enough to turn an
        // O(buffer_len * match_count) byte_to_pos into a multi-second (or
        // worse) search; a linear conversion finishes well under that.
        let line_count = 20_000;
        let text = "aaaaaaaaaaaaaaaaaaaa e\n".repeat(line_count);
        let mut buf = VecBuffer::from_text(&text);
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        let start = std::time::Instant::now();
        let effects = engine.submit_search(&mut buf, &ctx, "e", true, 1);
        let elapsed = start.elapsed();

        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::Message(m) if m.starts_with("E486"))),
            "expected a match, got {effects:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "search over {line_count} lines took {elapsed:?}; byte_to_pos conversion is no longer O(n)"
        );
    }

    #[test]
    fn find_matches_is_linear_on_one_long_line_with_many_matches() {
        // Every match on the same line: a column recount from the line start
        // per match would be O(line_len * match_count) here.
        let text = "e ".repeat(200_000);
        let buf = VecBuffer::from_text(&text);
        let ctx = HostContext::default();

        let start = std::time::Instant::now();
        let matches = find_matches(&buf, &ctx, "e", true).expect("valid pattern");
        let elapsed = start.elapsed();

        assert_eq!(matches.len(), 200_000);
        assert_eq!(matches[199_999].0, Pos::new(0, 399_998));
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "search over one long line took {elapsed:?}"
        );
    }

    #[test]
    fn find_matches_counts_columns_in_chars_across_multibyte_text() {
        let buf = VecBuffer::from_text("é foo\nüü foo");
        let ctx = HostContext::default();
        let matches = find_matches(&buf, &ctx, "foo", true).expect("valid pattern");
        assert_eq!(
            matches,
            vec![
                (Pos::new(0, 2), Pos::new(0, 5)),
                (Pos::new(1, 3), Pos::new(1, 6)),
            ]
        );
    }

    #[test]
    fn ignorecase_matches_regardless_of_case() {
        let mut buf = VecBuffer::from_text("x FOO foo");
        let ctx = HostContext {
            ignorecase: true,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.submit_search(&mut buf, &ctx, "foo", true, 1);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
    }

    #[test]
    fn forward_search_skips_a_shorter_overlapping_match_under_the_cursor() {
        // `next_match_after` must resume from the end of whatever match
        // contains the cursor, not from one byte past it: `\w\+` also
        // matches "oo" starting one byte into "foo", which a raw
        // at-or-after search from the cursor's next byte would wrongly
        // land on instead of skipping all the way to "bar".
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 0));
        engine.submit_search(&mut buf, &ctx, "\\w\\+", true, 1);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 4));
    }

    #[test]
    fn gn_repeat_skips_a_shorter_overlapping_match_under_the_cursor() {
        // Same bug, through `gn`'s own repeat-count path (`gn_match`'s
        // `forward` branch for `i > 0`, which shares `next_match_after`):
        // landing on "bar" (`i == 0`, the `match_containing` branch) and
        // repeating once more must reach the second "foo", not "ar" — the
        // overlapping match a raw at-or-after search one byte into "bar"
        // would otherwise find.
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 0));
        engine.submit_search(&mut buf, &ctx, "\\w\\+", true, 1);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 4));
        let found = gn_match(&mut engine, &buf, &ctx, true, 2);
        assert_eq!(found, Some((Pos::new(0, 8), Pos::new(0, 11))));
    }
}
