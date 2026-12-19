//! Dot-repeat (`.`): records every keystroke between one "neutral" moment
//! (`:h .`) — Normal mode, nothing still waiting on a motion, text object,
//! find-char or register name — and the next, and replays it the same
//! way it ran the first time: literally, key by key, through
//! [`VimEngine::handle_key_mod_with_registers`] itself. Re-dispatching the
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
//! replays a command, it isn't one) and performs the replay.

use quadraui_text::{Effect, Key, Modifiers, RegisterStore, TextBuffer};

use crate::engine::{HostContext, Mode, VimEngine};

/// What `.` replays: the last completed command's keys, with any leading
/// count digits split out into `count` so a count typed directly before
/// `.` (`3.`) can override them independently, same as a count typed
/// before the original command would have combined with the rest of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct LastChange {
    count: Option<usize>,
    keys: Vec<(Key, Modifiers)>,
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

/// Intercepted ahead of [`VimEngine::handle_key_mod_with_registers`]'s own
/// dispatch: `.` pressed from a neutral state replays [`VimEngine::last_change`]
/// instead of being dispatched as an ordinary Normal-mode key (there is no
/// Normal-mode binding for `.` itself). Returns `None` for every other key,
/// or for `.` pressed while something is still pending (`d.` with `.` as an
/// unrecognized motion target, say), leaving the caller's own dispatch to
/// run as usual.
pub(crate) fn take_dot_trigger<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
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
    // it — otherwise `replay`'s own keystrokes land on top of the stale
    // scratch and get recorded as a new `LastChange` with the digits
    // doubled (`3.` followed by another `.` would redo `33` of the command
    // instead of `3`).
    engine.dot_scratch.clear();
    engine.dot_scratch_any_change = false;
    Some(replay(engine, buf, ctx, reg, count_override))
}

/// Replays [`VimEngine::last_change`] (if any), `count_override` times —
/// or [`LastChange::count`] times if `count_override` is `None` — by
/// feeding `count_override.or(last.count)`'s decimal digits followed by
/// `last.keys` back through [`VimEngine::handle_key_mod_with_registers`],
/// one keystroke at a time, exactly as if the host had typed them: a
/// leading count combines with an operator's own pending count
/// ([`operator::handle_operator_motion`]'s `combine_counts`) the same way
/// it would for a freshly-typed command, so overriding `d2fx`'s count with
/// `5.` finds the 5th `x` rather than running `d2fx` five times over.
fn replay<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    count_override: Option<usize>,
) -> Vec<Effect> {
    let Some(last) = engine.last_change.clone() else {
        return Vec::new();
    };
    let effective_count = count_override.or(last.count);
    let mut effects = Vec::new();
    if let Some(n) = effective_count {
        for c in n.to_string().chars() {
            effects.extend(engine.handle_key_mod_with_registers(
                buf,
                ctx,
                reg,
                Key::Char(c),
                Modifiers::default(),
            ));
        }
    }
    for (key, mods) in &last.keys {
        effects.extend(engine.handle_key_mod_with_registers(buf, ctx, reg, key.clone(), *mods));
    }
    effects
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
            }
        }
    }
}

/// Finalizes [`VimEngine::dot_scratch`] as the new [`VimEngine::last_change`]:
/// splits a purely leading run of plain digit keys (if any) off into
/// [`LastChange::count`] so `.`'s own count can override it independently,
/// and stores the rest as [`LastChange::keys`].
fn finalize(engine: &mut VimEngine) {
    let raw = std::mem::take(&mut engine.dot_scratch);
    engine.dot_scratch_any_change = false;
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
            });
            return;
        }
    }
    engine.last_change = Some(LastChange {
        count: None,
        keys: raw,
    });
}

#[cfg(test)]
mod tests {
    use quadraui_text::{NamedKey, VecBuffer};

    use super::*;
    use crate::engine::HostContext;

    fn ctx() -> HostContext {
        HostContext::default()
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
}
