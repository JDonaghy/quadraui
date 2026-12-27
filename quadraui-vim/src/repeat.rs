//! Dot-repeat (`.`): records every keystroke between one "neutral" moment
//! (`:h .`) — Normal mode, nothing still waiting on a motion, text object,
//! find-char or register name — and the next, and replays it the same
//! way it ran the first time: literally, key by key, through the engine's
//! own per-key dispatch. Re-dispatching the
//! actual keys re-derives an operator's motion, a text object's range, or
//! an Insert session's own entry behaviour (autoindent, blockwise fan-out,
//! …) live at the new cursor, so this one mechanism covers every
//! repeatable command — `dw`, `ci"foo<Esc>`, `>>`, `x`, `~`, `J`, `p`,
//! `A…<Esc>`, a Visual operator — without each needing its own replay
//! logic.
//!
//! [`is_neutral`] + [`record_keystroke`] are called once per keystroke by
//! [`VimEngine::handle_key_mod_with_registers`] (wrapping its own
//! dispatch): a candidate span starts the first time a keystroke leaves
//! neutral and ends the next time it returns, and is kept as the new
//! [`LastChange`] only if some keystroke in it actually edited the buffer
//! — a bare motion, `u`/`Ctrl-R`, a yank or a search never touches
//! [`VimEngine::last_change`], since none of them call `TextBuffer::apply`.
//! [`take_dot_trigger`] intercepts `.` itself ahead of that dispatch (it
//! replays a command, it isn't one) and queues the replay on
//! [`VimEngine::replay`], which the host drains one key at a time through
//! [`VimEngine::step_replay`] — the same host-driven stepping `@{reg}`
//! uses (see [`crate::macros`]'s module doc).
//!
//! A change made by a Visual-mode operator is the one exception to literal
//! replay (`:h visual-repeat`): `.` applies the operator to the same
//! *amount* of text as last time, starting at the cursor, not to whatever
//! the keys that built the original selection (`iw`, `ap`, `j`, …) would
//! select there now. [`crate::visual::handle_visual_key`] measures the
//! selection ([`VisualExtent`]) on the key that leaves Visual mode and
//! notes it through [`note_visual_exit`]; [`finalize`] then keeps only the
//! keys from that operator onward, and [`queue_replay`] rebuilds a
//! selection of that extent at the cursor ([`crate::visual::select_extent`])
//! before queueing them.

use quadraui_text::{Effect, Key, Modifiers, TextBuffer};

use crate::engine::{Mode, VimEngine, VisualKind};
use crate::macros;
use crate::visual;

/// What `.` replays: the last completed command's keys, with any leading
/// count digits split out into `count` so a count typed directly before
/// `.` (`3.`) can override them independently, same as a count typed
/// before the original command would have combined with the rest of it.
///
/// For a Visual-mode change `visual` holds the selection's extent and
/// `keys` start at the operator (preceded by the register and count typed
/// inside Visual mode, if any); `count` is then always `None`, since a
/// count before `.` does not change a Visual repeat (`:h visual-repeat`
/// reuses the original count).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct LastChange {
    count: Option<usize>,
    keys: Vec<(Key, Modifiers)>,
    visual: Option<VisualExtent>,
}

/// The size of a Visual selection, as `:h visual-repeat` reapplies it from
/// the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VisualExtent {
    pub(crate) kind: VisualKind,
    /// Lines spanned, at least 1.
    pub(crate) lines: usize,
    /// Charwise on one line: characters selected. Charwise across lines:
    /// the last line's end column (inclusive). Blockwise: the block's
    /// width. Unused linewise.
    pub(crate) cols: usize,
    /// `$` extended the selection: the end is each line's own end.
    pub(crate) to_eol: bool,
}

/// Where a Visual-mode command begins in [`VimEngine::dot_scratch`] (its
/// first key's index), with the register and count typed in Visual mode
/// ahead of it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct VisualCommand {
    index: usize,
    register: Option<char>,
    count: Option<usize>,
}

/// The Visual operator noted in the dot-repeat candidate still in
/// progress: its extent and the command that applied it.
#[derive(Debug, Clone, PartialEq)]
struct PendingVisual {
    extent: VisualExtent,
    command: VisualCommand,
}

/// [`VimEngine::dot_visual`]: Visual-repeat state between keystrokes.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct VisualDot {
    /// The Visual-mode command whose keys are being typed now.
    command: Option<VisualCommand>,
    pending: Option<PendingVisual>,
    /// The extent a `.` is replaying, read back by [`replay_extent`] when
    /// the replayed operator leaves Visual mode so the new record keeps
    /// the original extent instead of one clamped at the buffer's edge.
    replaying: Option<VisualExtent>,
}

/// The extent a `.` replay selected, if the key now leaving Visual mode is
/// that replay's operator — taken, so it applies once.
pub(crate) fn replay_extent(engine: &mut VimEngine) -> Option<VisualExtent> {
    engine.dot_visual.replaying.take()
}

/// Drops a replay extent left behind by a `.` whose keys never reached
/// their operator — a fresh Visual selection measures its own.
pub(crate) fn clear_replay_extent(engine: &mut VimEngine) {
    engine.dot_visual.replaying = None;
}

/// Called by [`crate::visual::handle_visual_key`] before dispatching a
/// key that begins a Visual-mode command (nothing pending from an earlier
/// key — so the `x` of `rx`, or the `<C-a>` of `g<C-a>`, never begins
/// one): notes where that key will sit in [`VimEngine::dot_scratch`] and
/// the register and count typed ahead of it.
pub(crate) fn note_visual_command_start(engine: &mut VimEngine) {
    engine.dot_visual.command = Some(VisualCommand {
        index: engine.dot_scratch.len(),
        register: engine.pending_register,
        count: engine.pending_count,
    });
}

/// Called by [`crate::visual::handle_visual_key`] when a key has just left
/// Visual mode: notes the selection it measured before the key (`extent`)
/// against the command [`note_visual_command_start`] saw begin.
pub(crate) fn note_visual_exit(engine: &mut VimEngine, extent: VisualExtent) {
    if let Some(command) = engine.dot_visual.command.take() {
        engine.dot_visual.pending = Some(PendingVisual { extent, command });
    }
}

/// True exactly when a brand-new dot-repeatable command could start: Normal
/// mode, with no operator/motion/text-object/find-char/register-name/
/// search/command-line prefix still waiting on its next key. Deliberately
/// ignores a pending count ([`VimEngine::pending_count`]) and a named
/// register ([`VimEngine::pending_register`]) — neither leaves any other
/// trace once the command that follows consumes it, so [`record_keystroke`]
/// instead keeps a candidate alive across either through its own
/// `has_pending_prefix` check.
pub(crate) fn is_neutral(engine: &VimEngine) -> bool {
    engine.mode == Mode::Normal && !engine.has_normal_pending()
}

/// Intercepted ahead of the engine's own per-key dispatch: `.` pressed
/// from a neutral state queues [`VimEngine::last_change`] for replay
/// instead of being dispatched as an ordinary Normal-mode key (there is no
/// Normal-mode binding for `.` itself), returning the (empty) effects of
/// the `.` key itself. Returns `None` for every other key, or for `.`
/// pressed while something is still pending (`d.` with `.` as an
/// unrecognized motion target, say), leaving the caller's own dispatch to
/// run as usual.
pub(crate) fn take_dot_trigger<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    key: &Key,
    mods: Modifiers,
) -> Option<Vec<Effect>> {
    if mods != Modifiers::default() || *key != Key::Char('.') || !is_neutral(engine) {
        return None;
    }
    let count_override = engine.pending_count.take();
    // A count typed just before `.` (`3.`) was folded into `pending_count`
    // above, but `record_keystroke` also buffered its digit key(s) into
    // `dot_scratch` to survive as a prefix for whatever command follows it
    // (the same path `2dd` relies on). `.` *is* that command, consuming the
    // count itself, so the buffered digits must not also replay as part of
    // it — otherwise `queue_replay`'s own keystrokes land on top of the
    // stale scratch and get recorded as a new `LastChange` with the digits
    // doubled (`3.` followed by another `.` would redo `33` of the command
    // instead of `3`).
    engine.dot_scratch.clear();
    engine.dot_scratch_any_change = false;
    engine.dot_visual.pending = None;
    Some(queue_replay(engine, buf, count_override))
}

/// Queues [`VimEngine::last_change`] (if any) for replay through
/// [`VimEngine::step_replay`] — `count_override.or(last.count)`'s decimal
/// digits followed by `last.keys`, at the front of [`VimEngine::replay`]
/// so a `.` inside a macro runs before the macro's own next key. Each
/// replayed key is dispatched exactly as if the host had typed it: a
/// leading count combines with an operator's own pending count
/// ([`operator::handle_operator_motion`]'s `combine_counts`) the same way
/// it would for a freshly-typed command, so overriding `d2fx`'s count with
/// `5.` finds the 5th `x` rather than running `d2fx` five times over.
///
/// A Visual change instead first selects its [`VisualExtent`] at the cursor
/// (entering Visual mode now, which the returned effects report) and
/// queues its keys without any count — `count_override` is ignored, as in
/// Vim.
fn queue_replay<B: TextBuffer + ?Sized>(
    engine: &mut VimEngine,
    buf: &B,
    count_override: Option<usize>,
) -> Vec<Effect> {
    let Some(last) = engine.last_change.clone() else {
        return Vec::new();
    };
    if let Some(extent) = last.visual {
        engine.dot_visual.replaying = Some(extent);
        engine.dot_visual.pending = None;
        macros::queue_keys(engine, last.keys.into_iter());
        return visual::select_extent(engine, buf, extent);
    }
    let digits = count_override
        .or(last.count)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let digit_keys = digits
        .chars()
        .map(|c| (Key::Char(c), Modifiers::default()))
        .collect::<Vec<_>>();
    macros::queue_keys(engine, digit_keys.into_iter().chain(last.keys));
    Vec::new()
}

/// Folds one dispatched keystroke (anything but the `.` trigger itself —
/// see [`take_dot_trigger`]) into the in-progress dot-repeat candidate,
/// called by [`VimEngine::handle_key_mod_with_registers`] after its own
/// dispatch has run. `was_neutral` is [`is_neutral`] from just before that
/// dispatch; `did_change` is whether it actually edited the buffer (its
/// batch of [`quadraui_text::Edit`]s was non-empty).
///
/// The candidate spans from the first keystroke that leaves neutral through
/// the next return to neutral. At that point it's finalized as the new
/// [`LastChange`] if any keystroke in the span changed the buffer, or
/// discarded if not (a bare motion, or an operator that got cancelled).
///
/// A neutral keystroke that neither starts a command nor changes anything
/// (a plain motion like `j`) is never buffered at all, *unless* it's a
/// count digit that was actually folded into [`VimEngine::pending_count`]
/// — a digit must be held so it can prefix whatever real command follows
/// (`2dd`), but a bare, un-accumulated `0` (which is itself the
/// "go to column 0" motion, not a count) is not.
pub(crate) fn record_keystroke(
    engine: &mut VimEngine,
    key: &Key,
    mods: Modifiers,
    was_neutral: bool,
    did_change: bool,
) {
    let now_neutral = is_neutral(engine);
    // A Visual exit noted for a candidate that has since been discarded
    // names an index into keys no longer buffered.
    if engine.dot_scratch.is_empty()
        && engine
            .dot_visual
            .pending
            .as_ref()
            .is_some_and(|p| p.command.index != 0)
    {
        engine.dot_visual.pending = None;
    }
    if was_neutral && engine.dot_scratch.is_empty() && !did_change && now_neutral {
        let is_count_digit = engine.pending_count.is_some();
        if !is_count_digit {
            return;
        }
    }
    engine.dot_scratch.push((key.clone(), mods));
    engine.dot_scratch_any_change |= did_change;
    if now_neutral {
        if engine.dot_scratch_any_change {
            finalize(engine);
        } else {
            let has_pending_prefix =
                engine.pending_count.is_some() || engine.pending_register.is_some();
            if !has_pending_prefix {
                engine.dot_scratch.clear();
                engine.dot_visual.pending = None;
            }
        }
    }
}

/// Finalizes [`VimEngine::dot_scratch`] as the new [`VimEngine::last_change`]:
/// splits a purely leading run of plain digit keys (if any) off into
/// [`LastChange::count`] so `.`'s own count can override it independently,
/// and stores the rest as [`LastChange::keys`].
///
/// A candidate whose change came from a Visual operator
/// ([`note_visual_exit`]) instead keeps that operator's [`VisualExtent`]
/// and only the keys from the operator onward, behind the register and
/// count it was given in Visual mode.
fn finalize(engine: &mut VimEngine) {
    let raw = std::mem::take(&mut engine.dot_scratch);
    engine.dot_scratch_any_change = false;
    if let Some(pending) = engine.dot_visual.pending.take() {
        let PendingVisual { extent, command } = pending;
        if command.index < raw.len() {
            let plain = |c: char| (Key::Char(c), Modifiers::default());
            let mut keys = Vec::new();
            if let Some(name) = command.register {
                keys.push(plain('"'));
                keys.push(plain(name));
            }
            if let Some(n) = command.count {
                keys.extend(n.to_string().chars().map(plain));
            }
            keys.extend_from_slice(&raw[command.index..]);
            engine.last_change = Some(LastChange {
                count: None,
                keys,
                visual: Some(extent),
            });
            return;
        }
    }
    let digit_prefix_len = raw
        .iter()
        .take_while(|(key, mods)| {
            *mods == Modifiers::default() && matches!(key, Key::Char(c) if c.is_ascii_digit())
        })
        .count();
    if digit_prefix_len > 0 && digit_prefix_len < raw.len() {
        let count_str: String = raw[..digit_prefix_len]
            .iter()
            .filter_map(|(key, _)| match key {
                Key::Char(c) => Some(*c),
                _ => None,
            })
            .collect();
        if let Ok(n) = count_str.parse::<usize>() {
            engine.last_change = Some(LastChange {
                count: Some(n),
                keys: raw[digit_prefix_len..].to_vec(),
                visual: None,
            });
            return;
        }
    }
    engine.last_change = Some(LastChange {
        count: None,
        keys: raw,
        visual: None,
    });
}

#[cfg(test)]
mod tests {
    use quadraui_text::{Edit, NamedKey, Pos, VecBuffer};

    use super::*;
    use crate::engine::HostContext;
    use crate::HostHooks;
    use quadraui_text::TextBuffer;

    fn ctx() -> HostContext {
        HostContext::default()
    }

    /// A stateful [`HostHooks`] autopairs impl, for proving a host edit
    /// made from [`HostHooks::before_insert_char`] folds into `.`'s own
    /// dot-repeat recording the same way a typed character does.
    #[derive(Debug, Default)]
    struct AutoPairs;

    impl HostHooks for AutoPairs {
        fn before_insert_char(&self, buf: &mut dyn TextBuffer, pos: Pos, c: char) -> Option<Pos> {
            if c != '(' {
                return None;
            }
            buf.apply(Edit::insert(pos, "()".to_string())).ok()?;
            Some(Pos::new(pos.line, pos.col + 1))
        }
    }

    #[test]
    fn dw_dot_repeats_the_delete_at_the_new_cursor() {
        let mut buf = VecBuffer::from_text("a b c d");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        engine.handle_key(&mut buf, &c, Key::Char('w'));
        assert_eq!(buf.text(), "b c d");
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "c d");
    }

    #[test]
    fn a_motion_between_two_changes_does_not_clobber_the_repeat_record() {
        let mut buf = VecBuffer::from_text("abcdef");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('x'));
        assert_eq!(buf.text(), "bcdef");
        engine.handle_key(&mut buf, &c, Key::Char('l'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        // `x` deleted 'a'; the intervening `l` motion (a no-op) must not
        // have overwritten the repeat record with itself, so `.` still
        // deletes one character (now 'c', after `l` moved onto it) rather
        // than replaying `l` or doing nothing.
        assert_eq!(buf.text(), "bdef");
    }

    #[test]
    fn three_dd_dot_repeats_the_same_count() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne\nf\ng");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('3'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        assert_eq!(buf.text(), "d\ne\nf\ng");
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "g");
    }

    #[test]
    fn a_count_before_dot_overrides_the_original_count() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne\nf");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('2'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        assert_eq!(buf.text(), "c\nd\ne\nf");
        engine.handle_key(&mut buf, &c, Key::Char('3'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "f");
    }

    #[test]
    fn a_count_before_dot_does_not_leak_into_the_next_dot() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('2'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        engine.handle_key(&mut buf, &c, Key::Char('d'));
        assert_eq!(buf.text(), "c\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm");
        engine.handle_key(&mut buf, &c, Key::Char('3'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "f\ng\nh\ni\nj\nk\nl\nm");
        // The `3.` above must not leave its digit buffered for the next
        // bare `.`: that one should still delete 3 lines (the overridden
        // count persists as the new `LastChange::count`), not 33.
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "i\nj\nk\nl\nm");
    }

    #[test]
    fn a_cw_insert_session_is_repeated_as_one_change() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('c'));
        engine.handle_key(&mut buf, &c, Key::Char('w'));
        for ch in "X".chars() {
            engine.handle_key(&mut buf, &c, Key::Char(ch));
        }
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "X bar baz");
        engine.handle_key(&mut buf, &c, Key::Char('w'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "X X baz");
    }

    #[test]
    fn dot_repeats_an_autopairs_hosts_edit_at_the_new_cursor() {
        // `i(<Esc>` with an autopairs `HostHooks` impl inserts "()" rather
        // than a bare "(" — `.` on another line must replay that same
        // host-made edit, live, at the new cursor, not just a literal "(".
        let mut buf = VecBuffer::from_text("a\nb");
        let c = HostContext {
            hooks: Some(std::rc::Rc::new(AutoPairs)),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('i'));
        engine.handle_key(&mut buf, &c, Key::Char('('));
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "()a\nb");
        engine.handle_key(&mut buf, &c, Key::Char('j'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "()a\n()b");
    }

    #[test]
    fn upper_a_semicolon_esc_dot_appends_on_the_next_line_too() {
        let mut buf = VecBuffer::from_text("a\nb");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('A'));
        engine.handle_key(&mut buf, &c, Key::Char(';'));
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "a;\nb");
        engine.handle_key(&mut buf, &c, Key::Char('j'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "a;\nb;");
    }

    #[test]
    fn star_cgn_dot_replays_cgn_at_the_next_match_like_neovim() {
        // `*cgnX<Esc>.` (`:h gn`'s own worked example): `*` sets the last
        // search pattern to the word under the cursor and jumps to its
        // next occurrence; `cgn` changes that match; `.` replays the exact
        // keystrokes (`c`, `g`, `n`, the typed text, `<Esc>`) rather than a
        // cached range, so it lands on the *next* remaining match instead
        // of repeating the first one in place.
        let mut buf = VecBuffer::from_text("foo bar foo baz foo");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('*'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 8));

        engine.handle_key(&mut buf, &c, Key::Char('c'));
        engine.handle_key(&mut buf, &c, Key::Char('g'));
        engine.handle_key(&mut buf, &c, Key::Char('n'));
        engine.handle_key(&mut buf, &c, Key::Char('X'));
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "foo bar X baz foo");

        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "foo bar X baz X");
    }

    #[test]
    fn a_shift_operator_is_repeated_by_dot() {
        let mut buf = VecBuffer::from_text("a\nb");
        let c = HostContext {
            shiftwidth: 4,
            expandtab: true,
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('>'));
        engine.handle_key(&mut buf, &c, Key::Char('>'));
        assert_eq!(buf.text(), "    a\nb");
        engine.handle_key(&mut buf, &c, Key::Char('j'));
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        assert_eq!(buf.text(), "    a\n    b");
    }

    #[test]
    fn yank_is_not_itself_dot_repeatable() {
        let mut buf = VecBuffer::from_text("ab cd");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &c, Key::Char('x'));
        engine.handle_key(&mut buf, &c, Key::Char('y'));
        engine.handle_key(&mut buf, &c, Key::Char('w'));
        assert_eq!(buf.text(), "b cd");
        engine.handle_key(&mut buf, &c, Key::Char('.'));
        // `.` must still repeat the `x`, not the intervening `yw` (which
        // changed nothing).
        assert_eq!(buf.text(), " cd");
    }

    fn keys(engine: &mut VimEngine, buf: &mut VecBuffer, c: &HostContext, s: &str) {
        for ch in s.chars() {
            engine.handle_key(buf, c, Key::Char(ch));
        }
    }

    #[test]
    fn visual_dot_repeats_the_selections_size_not_its_text_object() {
        let mut buf = VecBuffer::from_text("a bb ccc");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "viwd");
        assert_eq!(buf.text(), " bb ccc");
        keys(&mut engine, &mut buf, &c, "w.");
        // One character, the size `iw` selected on "a" — not `iw` re-run
        // on "bb".
        assert_eq!(buf.text(), " b ccc");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn viwdw_dot_matches_neovim_on_equal_length_words() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "viwdw.");
        assert_eq!(buf.text(), "  baz");
    }

    #[test]
    fn visual_dot_keeps_the_original_extent_across_repeats() {
        let mut buf = VecBuffer::from_text("abcdefghij");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "vlld");
        assert_eq!(buf.text(), "defghij");
        keys(&mut engine, &mut buf, &c, "..");
        assert_eq!(buf.text(), "j");
    }

    #[test]
    fn a_count_before_a_visual_dot_does_not_resize_it() {
        let mut buf = VecBuffer::from_text("abcdefghij");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "vld");
        keys(&mut engine, &mut buf, &c, "3.");
        assert_eq!(buf.text(), "efghij");
    }

    #[test]
    fn linewise_visual_dot_repeats_the_same_number_of_lines() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd\ne");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "Vjd");
        assert_eq!(buf.text(), "c\nd\ne");
        keys(&mut engine, &mut buf, &c, ".");
        assert_eq!(buf.text(), "e");
    }

    #[test]
    fn multiline_charwise_visual_dot_ends_at_the_same_column() {
        let mut buf = VecBuffer::from_text("abcd\nefgh\nijkl\nmnop");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "lvjd");
        assert_eq!(buf.text(), "agh\nijkl\nmnop");
        keys(&mut engine, &mut buf, &c, "j0.");
        // From column 0 of "ijkl" through column 1 of the next line.
        assert_eq!(buf.text(), "agh\nop");
    }

    #[test]
    fn blockwise_visual_dot_repeats_the_same_rows_and_width() {
        let mut buf = VecBuffer::from_text("abcd\nefgh\nijkl\nmnop");
        let c = ctx();
        let mut engine = VimEngine::new();
        engine.handle_key_mod(
            &mut buf,
            &c,
            Key::Char('v'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        );
        keys(&mut engine, &mut buf, &c, "jld");
        assert_eq!(buf.text(), "cd\ngh\nijkl\nmnop");
        keys(&mut engine, &mut buf, &c, "jj.");
        assert_eq!(buf.text(), "cd\ngh\nkl\nop");
    }

    #[test]
    fn a_visual_change_dot_replays_the_insert_over_the_same_extent() {
        let mut buf = VecBuffer::from_text("a bb ccc");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "viwcX");
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        assert_eq!(buf.text(), "X bb ccc");
        keys(&mut engine, &mut buf, &c, "w.");
        assert_eq!(buf.text(), "X Xb ccc");
    }

    #[test]
    fn a_visual_yank_does_not_replace_the_repeat_record() {
        let mut buf = VecBuffer::from_text("abcdef");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "vldvy.");
        assert_eq!(buf.text(), "ef");
    }

    #[test]
    fn a_normal_change_after_a_visual_one_repeats_literally() {
        let mut buf = VecBuffer::from_text("a bb ccc dd");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "viwddw");
        assert_eq!(buf.text(), "bb ccc dd");
        keys(&mut engine, &mut buf, &c, ".");
        assert_eq!(buf.text(), "ccc dd");
    }

    #[test]
    fn a_visual_replace_dot_replaces_the_same_extent() {
        let mut buf = VecBuffer::from_text("abcdef");
        let c = ctx();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "vlrx");
        assert_eq!(buf.text(), "xxcdef");
        keys(&mut engine, &mut buf, &c, "ll.");
        assert_eq!(buf.text(), "xxxxef");
    }

    #[test]
    fn a_visual_count_and_register_replay_with_the_operator() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let c = HostContext {
            shiftwidth: 2,
            expandtab: true,
            tabstop: 2,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &c, "V2>");
        assert_eq!(buf.text(), "    a\nb\nc");
        keys(&mut engine, &mut buf, &c, "j.");
        assert_eq!(buf.text(), "    a\n    b\nc");
    }
}
