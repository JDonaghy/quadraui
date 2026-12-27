//! `q{reg}`/`q`/`@{reg}`/`@@` (`:h complex-repeat`): record the keys typed
//! between `q{reg}` and the next `q` into `{reg}` (uppercase appends,
//! same as `"A`), and replay a register's content as keys with `@{reg}`,
//! `@@` repeating whichever register `@` last played.
//!
//! A macro's register holds the *keys*, not a key-notation string: each
//! keystroke is folded into one `char` by [`encode_key`] the same way a
//! real terminal already represents it — a raw control byte for Escape/
//! Enter/Tab/Backspace/Delete (`0x1b`/`\r`/`\t`/`0x08`/`0x7f`, exactly the
//! bytes those keys send on the wire) and `0x01`-`0x1a` for `Ctrl-a`
//! through `Ctrl-z`, so a register holding ordinary typed text (`"ay` of
//! literal characters, or a `:let @a` from a host) is never mistaken for
//! key notation — only a genuine control byte decodes as a key, so the
//! literal 5-character text `<Esc>` the user actually typed stays 5
//! characters when played back with `@a`, rather than being reinterpreted
//! as an Escape keypress. Keys with no ASCII byte of their own (the
//! arrows, Home/End, Page Up/Down, Shift-Tab) use a private-use-area
//! sentinel instead, which can't collide with anything a keyboard layout
//! actually produces. [`decode`] is [`encode_key`]'s exact inverse, so a
//! macro recorded here and one set by a host through
//! [`quadraui_text::RegisterStore::set_register`] play back the same way.
//!
//! Recording/playback are plain register reads/writes through whichever
//! [`RegisterStore`] [`VimEngine::handle_key_mod_with_registers`] was
//! given — there is no separate macro storage, so `"ap` pastes a
//! recorded macro's literal keys and a host's own `:let @a = "..."`
//! round-trips through [`play`] the same way a real `q`-recorded one
//! does.
//!
//! # Replay is host-driven stepping
//!
//! `@{reg}` and `.` do not run their keys inside the call that typed
//! them. They push the keys onto [`VimEngine::replay`] — Vim's own
//! typeahead buffer — and the host drains it one key per
//! [`VimEngine::step_replay`] call, carrying out each key's effects
//! before asking for the next. That ordering is what Vim gives a macro:
//! an `u`, a `:s/a/b/<CR>`, an `=` or a `Ctrl-W` inside it has already
//! happened (undo restored the buffer, the ex command ran, the host
//! reindented) when the macro's next key runs. The engine can't carry
//! those effects out itself — undo history, the ex layer and window
//! commands are the host's — and handing the host a callback to run
//! mid-replay would need the host's whole editor state borrowed while
//! the engine still holds its buffer, so the engine yields instead,
//! like vimcode's own `advance_macro_playback`.
//! [`VimEngine::handle_key_mod_with_registers`] drains the queue itself
//! before returning, for a host with no effect of its own to interleave.
//!
//! A nested `@{reg}` reached during replay queues a [`ReplayItem::Register`]
//! at the front, expanded into the register's keys only when
//! [`next_replay_key`] reaches it, so each of `n@a`'s repeats re-reads the
//! register fresh (a self-modifying macro's later repeats see its own
//! earlier append), and a tail-recursive macro (`qqxw@qq@q`) never nests
//! any deeper than one queued item. Each replayed key runs through the
//! same per-key dispatch a typed key does, so a dot-repeat, an edit's
//! register bookkeeping and `.`'s own recording all behave as if the
//! host had typed it. [`VimEngine::command_failed`] is the abort signal:
//! a replayed key that fails (`crate::motion`'s `f`/`F`/`t`/`T` not
//! finding its target, `j`/`k` already at the buffer's last/first line)
//! sets it, and [`VimEngine::step_replay`] flushes the whole queue — the
//! rest of that macro, any remaining count, and any outer macro that
//! played it — the same way Vim's bell-on-failure flushes typeahead.
//! This is what makes a self-referential macro stop at the buffer's
//! edge; [`MAX_MACRO_EXPANSIONS`] is the backstop for one with no
//! failing key in it.

use quadraui_text::{Key, Modifiers, NamedKey, RegisterStore};

use crate::engine::VimEngine;

/// How many `@{reg}` expansions one typed key's replay may run before it
/// is treated as failed — the backstop for a self-referential macro with
/// no failing key to stop it (`:let @a = "@a"`), which Vim itself would
/// replay until interrupted.
const MAX_MACRO_EXPANSIONS: usize = 10_000;

/// One entry in [`VimEngine::replay`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ReplayItem {
    /// A key to dispatch as if typed.
    Key(Key, Modifiers),
    /// `count` more plays of `register`, read when this item is reached.
    Register { register: char, count: usize },
}

const ESCAPE: char = '\u{1b}';
const ENTER: char = '\r';
const TAB: char = '\t';
const BACKSPACE: char = '\u{8}';
const DELETE: char = '\u{7f}';
/// Private-use-area sentinels for the keys with no ASCII control byte of
/// their own — never produced by a keyboard layout's own character
/// resolution, so a `char` in this range can only mean "this key",
/// never literal typed text.
const LEFT: char = '\u{e000}';
const RIGHT: char = '\u{e001}';
const UP: char = '\u{e002}';
const DOWN: char = '\u{e003}';
const HOME: char = '\u{e004}';
const END: char = '\u{e005}';
const PAGE_UP: char = '\u{e006}';
const PAGE_DOWN: char = '\u{e007}';
const BACK_TAB: char = '\u{e008}';

/// An in-progress `q{reg}` recording: the lowercase target register, the
/// uppercase-append flag (`:h q` — `q{A-Z}` appends to `{a-z}` instead of
/// overwriting it), and the keys captured so far, already [`encode_key`]d.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Recording {
    register: char,
    append: bool,
    text: String,
}

impl Recording {
    /// The register name a host's own "recording @a"/"recording @A"
    /// indicator shows — uppercase when this recording is appending
    /// (`q{A-Z}`), lowercase (this struct's own [`Self::register`])
    /// otherwise, the same spelling the user typed after `q`.
    pub(crate) fn display_name(&self) -> char {
        if self.append {
            self.register.to_ascii_uppercase()
        } else {
            self.register
        }
    }
}

/// Starts recording into `name` (`:h q`'s `{0-9a-zA-Z}`) — called once
/// [`VimEngine::handle_normal_key`]'s `Pending::MacroRecord` arm has the
/// register-name key. Does nothing for a name outside that set.
pub(crate) fn start_recording(engine: &mut VimEngine, name: char) {
    if !name.is_ascii_alphanumeric() {
        return;
    }
    let (register, append) = if name.is_ascii_uppercase() {
        (name.to_ascii_lowercase(), true)
    } else {
        (name, false)
    };
    engine.recording = Some(Recording {
        register,
        append,
        text: String::new(),
    });
}

/// Stops the in-progress recording (if any), writing its captured keys
/// into its register — overwriting, or appending onto the existing
/// lowercase content for a `q{A-Z}` recording, the same plain
/// string-concatenation [`crate::register`]'s own uppercase-append does
/// for `"A`. Unlike a yank/delete, this never touches the unnamed
/// register: recording a macro isn't itself a yank/delete/change.
pub(crate) fn stop_recording(engine: &mut VimEngine, reg: &mut impl RegisterStore) {
    let Some(rec) = engine.recording.take() else {
        return;
    };
    let text = if rec.append {
        let mut existing = reg
            .get_register(rec.register)
            .map(|(text, _)| text)
            .unwrap_or_default();
        existing.push_str(&rec.text);
        existing
    } else {
        rec.text
    };
    reg.set_register(rec.register, text, false);
}

/// Folds one already-dispatched keystroke into the in-progress recording
/// (if any) — called by [`VimEngine::handle_key_mod_with_registers`] once
/// per key, gated on recording having already been active *before* that
/// key ran (so neither the `q`/register-name pair that starts a
/// recording, nor the `q` that stops it, ends up inside the recorded
/// text itself).
pub(crate) fn record_keystroke(engine: &mut VimEngine, key: &Key, mods: Modifiers) {
    if let Some(rec) = engine.recording.as_mut() {
        rec.text.push_str(&encode_key(key, mods));
    }
}

/// The key after a bare `@` in Normal mode: `@@` repeats whichever
/// register [`VimEngine::last_macro_register`] names, a letter/digit
/// plays that register (case-insensitively, same as `"Q`/`"q` naming the
/// same register — only *writing* distinguishes them), and anything else
/// is not part of this grammar.
pub(crate) fn handle_play_key(engine: &mut VimEngine, name: char, count: usize) {
    match name {
        '@' => {
            if let Some(register) = engine.last_macro_register {
                play(engine, register, count);
            }
        }
        c if c.is_ascii_alphanumeric() => play(engine, c.to_ascii_lowercase(), count),
        _ => {}
    }
}

/// Queues `count` plays of `register` (`:h @`) at the front of
/// [`VimEngine::replay`], ahead of whatever an outer macro still has to
/// replay — the keys a `@a` inside a macro plays run in its place, before
/// the outer macro's own next key.
pub(crate) fn play(engine: &mut VimEngine, register: char, count: usize) {
    if count > 0 {
        engine
            .replay
            .push_front(ReplayItem::Register { register, count });
    }
}

/// Queues `keys` at the front of [`VimEngine::replay`], in order — `.`'s
/// own replay ([`crate::repeat`]).
pub(crate) fn queue_keys(
    engine: &mut VimEngine,
    keys: impl DoubleEndedIterator<Item = (Key, Modifiers)>,
) {
    for (key, mods) in keys.rev() {
        engine.replay.push_front(ReplayItem::Key(key, mods));
    }
}

/// Pops the next key to replay off [`VimEngine::replay`], first expanding
/// any [`ReplayItem::Register`] at the front into that register's decoded
/// keys (followed by the item itself again, one count lower, when more
/// plays remain). An empty or unset register plays nothing (its remaining
/// count included); passing [`MAX_MACRO_EXPANSIONS`] flushes the whole
/// replay and sets [`VimEngine::command_failed`]. `None` once nothing is left to replay.
pub(crate) fn next_replay_key(
    engine: &mut VimEngine,
    reg: &impl RegisterStore,
) -> Option<(Key, Modifiers)> {
    loop {
        match engine.replay.pop_front()? {
            ReplayItem::Key(key, mods) => return Some((key, mods)),
            ReplayItem::Register { register, count } => {
                if engine.replay_expansions >= MAX_MACRO_EXPANSIONS {
                    engine.command_failed = true;
                    engine.replay.clear();
                    return None;
                }
                let text = reg
                    .get_register(register)
                    .map(|(text, _)| text)
                    .unwrap_or_default();
                if text.is_empty() {
                    continue;
                }
                engine.replay_expansions += 1;
                engine.last_macro_register = Some(register);
                if count > 1 {
                    engine.replay.push_front(ReplayItem::Register {
                        register,
                        count: count - 1,
                    });
                }
                queue_keys(engine, decode(&text).into_iter());
            }
        }
    }
}

/// Encodes one keystroke the way a macro register stores it — see this
/// module's own doc comment for why a raw control byte/PUA sentinel
/// rather than bracketed key notation. A key with no editing effect in
/// this crate's grammar (`Insert`, a function key, …) encodes as empty,
/// same as it isn't recorded at all.
fn encode_key(key: &Key, mods: Modifiers) -> String {
    if mods.ctrl {
        if let Key::Char(c) = key {
            if c.is_ascii_alphabetic() {
                return (((*c as u8) & 0x1f) as char).to_string();
            }
        }
    }
    match key {
        Key::Named(NamedKey::Escape) => ESCAPE.to_string(),
        Key::Named(NamedKey::Enter) => ENTER.to_string(),
        Key::Named(NamedKey::Tab) => TAB.to_string(),
        Key::Named(NamedKey::BackTab) => BACK_TAB.to_string(),
        Key::Named(NamedKey::Backspace) => BACKSPACE.to_string(),
        Key::Named(NamedKey::Delete) => DELETE.to_string(),
        Key::Named(NamedKey::Left) => LEFT.to_string(),
        Key::Named(NamedKey::Right) => RIGHT.to_string(),
        Key::Named(NamedKey::Up) => UP.to_string(),
        Key::Named(NamedKey::Down) => DOWN.to_string(),
        Key::Named(NamedKey::Home) => HOME.to_string(),
        Key::Named(NamedKey::End) => END.to_string(),
        Key::Named(NamedKey::PageUp) => PAGE_UP.to_string(),
        Key::Named(NamedKey::PageDown) => PAGE_DOWN.to_string(),
        Key::Char(c) => c.to_string(),
        // `Insert`, function keys, lock/menu keys, and any future named
        // key: no meaning in this crate's grammar, so nothing for a
        // replay to reproduce.
        _ => String::new(),
    }
}

/// [`encode_key`]'s exact inverse: turns a register's stored text back
/// into the keystrokes that produced it (or that a host wrote directly).
/// Every byte maps to exactly one keystroke — no multi-character lookahead
/// — so a literal character a keyboard could never type is the only thing
/// ever decoded as a non-`Char` key.
fn decode(text: &str) -> Vec<(Key, Modifiers)> {
    text.chars().map(decode_one).collect()
}

fn decode_one(c: char) -> (Key, Modifiers) {
    let named = match c {
        ESCAPE => NamedKey::Escape,
        ENTER => NamedKey::Enter,
        TAB => NamedKey::Tab,
        BACKSPACE => NamedKey::Backspace,
        DELETE => NamedKey::Delete,
        LEFT => NamedKey::Left,
        RIGHT => NamedKey::Right,
        UP => NamedKey::Up,
        DOWN => NamedKey::Down,
        HOME => NamedKey::Home,
        END => NamedKey::End,
        PAGE_UP => NamedKey::PageUp,
        PAGE_DOWN => NamedKey::PageDown,
        BACK_TAB => NamedKey::BackTab,
        _ => {
            if ('\u{1}'..='\u{1a}').contains(&c) {
                // Ctrl-a..Ctrl-z, minus Tab/Enter/Backspace above (already
                // matched as their own named key before this falls
                // through) — reverse of `encode_key`'s `& 0x1f`.
                return (
                    Key::Char(((c as u8) | 0x60) as char),
                    Modifiers {
                        ctrl: true,
                        ..Modifiers::default()
                    },
                );
            }
            return (Key::Char(c), Modifiers::default());
        }
    };
    (Key::Named(named), Modifiers::default())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use quadraui_text::{Effect, NamedKey, TextBuffer, VecBuffer};

    use super::*;
    use crate::engine::HostContext;

    fn ctx() -> HostContext {
        HostContext::default()
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn feed<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, c: &HostContext, keys: &str) {
        for ch in keys.chars() {
            engine.handle_key(buf, c, Key::Char(ch));
        }
    }

    /// A bare `HashMap`-backed [`RegisterStore`], so a test can read back
    /// what a recording actually wrote rather than only observing its
    /// replay's effect on the buffer.
    #[derive(Default)]
    struct MapStore(HashMap<char, (String, bool)>);

    impl RegisterStore for MapStore {
        fn get_register(&self, name: char) -> Option<(String, bool)> {
            self.0.get(&name).cloned()
        }

        fn set_register(&mut self, name: char, text: String, linewise: bool) {
            self.0.insert(name, (text, linewise));
        }
    }

    fn feed_with_registers<B: TextBuffer>(
        engine: &mut VimEngine,
        buf: &mut B,
        c: &HostContext,
        reg: &mut MapStore,
        keys: &str,
    ) {
        for ch in keys.chars() {
            engine.handle_key_mod_with_registers(buf, c, reg, Key::Char(ch), Modifiers::default());
        }
    }

    #[test]
    fn encode_decode_round_trips_special_keys() {
        let cases = [
            (Key::Named(NamedKey::Escape), Modifiers::default()),
            (Key::Named(NamedKey::Enter), Modifiers::default()),
            (Key::Named(NamedKey::Tab), Modifiers::default()),
            (Key::Named(NamedKey::Left), Modifiers::default()),
            (Key::Named(NamedKey::Right), Modifiers::default()),
            (Key::Char('w'), ctrl()),
            (Key::Char('a'), Modifiers::default()),
        ];
        for (key, mods) in cases {
            let encoded = encode_key(&key, mods);
            assert_eq!(decode(&encoded), vec![(key, mods)]);
        }
    }

    #[test]
    fn literal_angle_bracket_text_is_never_reinterpreted_as_a_key() {
        // `<Esc>` typed as five ordinary characters (not a real Escape
        // press) must decode back to those same five characters.
        let decoded = decode("ix<Esc>");
        assert_eq!(
            decoded,
            vec![
                (Key::Char('i'), Modifiers::default()),
                (Key::Char('x'), Modifiers::default()),
                (Key::Char('<'), Modifiers::default()),
                (Key::Char('E'), Modifiers::default()),
                (Key::Char('s'), Modifiers::default()),
                (Key::Char('c'), Modifiers::default()),
                (Key::Char('>'), Modifiers::default()),
            ]
        );
    }

    #[test]
    fn record_q_then_play_at_a_appends_twice() {
        let mut buf = VecBuffer::from_text("ab\ncd\nef");
        let c = ctx();
        let mut engine = VimEngine::new();
        feed(&mut engine, &mut buf, &c, "qaxjq");
        assert_eq!(buf.text(), "b\ncd\nef");
        feed(&mut engine, &mut buf, &c, "2@a");
        assert_eq!(buf.text(), "b\nd\nf");
    }

    #[test]
    fn at_at_repeats_the_last_played_register() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let c = ctx();
        let mut engine = VimEngine::new();
        feed(&mut engine, &mut buf, &c, "qaA!");
        engine.handle_key(&mut buf, &c, Key::Named(NamedKey::Escape));
        feed(&mut engine, &mut buf, &c, "jq@a@@");
        assert_eq!(buf.text(), "a!\nb!\nc!\nd");
    }

    #[test]
    fn uppercase_register_appends_to_the_recording() {
        let mut buf = VecBuffer::from_text("ab\ncd\nef");
        let c = ctx();
        let mut engine = VimEngine::new();
        feed(&mut engine, &mut buf, &c, "qaxq");
        feed(&mut engine, &mut buf, &c, "qAjq");
        feed(&mut engine, &mut buf, &c, "@a");
        assert_eq!(buf.text(), "b\nd\nef");
    }

    #[test]
    fn playing_a_macro_while_recording_another_records_only_the_play_keys() {
        // `a = "x"`; recording `b` plays `@a` (appending `j`) — the
        // recorded text for `b` must be exactly the `@aj` keystrokes
        // typed, not `@a`'s own expansion (`x`) folded in too.
        let mut buf = VecBuffer::from_text("ab\ncd\nef");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "qaxq");
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "qb@ajq");
        assert_eq!(
            reg.get_register('b').map(|(text, _)| text).as_deref(),
            Some("@aj")
        );
    }

    #[test]
    fn a_failed_find_char_aborts_the_rest_of_the_macro_and_its_count() {
        let mut buf = VecBuffer::from_text("a,b\nc,d\ne f\ng,h");
        let c = ctx();
        let mut engine = VimEngine::new();
        feed(&mut engine, &mut buf, &c, "qa0f,xjq");
        feed(&mut engine, &mut buf, &c, "10@a");
        assert_eq!(buf.text(), "ab\ncd\ne f\ng,h");
    }

    fn step_all<B: TextBuffer>(
        engine: &mut VimEngine,
        buf: &mut B,
        c: &HostContext,
        reg: &mut MapStore,
    ) -> Vec<Vec<Effect>> {
        let mut steps = Vec::new();
        while engine.has_pending_replay() {
            steps.push(engine.step_replay(buf, c, reg));
        }
        steps
    }

    #[test]
    fn stepped_play_runs_one_replayed_key_per_step() {
        let mut buf = VecBuffer::from_text("abcdef");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "qqxuq");
        let mods = Modifiers::default();
        engine.handle_key_stepped(&mut buf, &c, &mut reg, Key::Char('@'), mods);
        let effects = engine.handle_key_stepped(&mut buf, &c, &mut reg, Key::Char('q'), mods);
        assert!(effects.is_empty());
        assert!(engine.has_pending_replay());
        let before = buf.text();
        let first = engine.step_replay(&mut buf, &c, &mut reg);
        assert!(!first.contains(&Effect::Undo { count: 1 }));
        assert_ne!(buf.text(), before, "the first step ran the macro's `x`");
        // The `u` arrives on a step of its own, after the `x` and with
        // nothing still queued behind it, so a host carries it out at the
        // point in the macro where it was typed.
        let rest = step_all(&mut engine, &mut buf, &c, &mut reg);
        assert_eq!(rest, vec![vec![Effect::Undo { count: 1 }]]);
    }

    #[test]
    fn a_nested_play_runs_before_the_outer_macros_next_key() {
        let mut buf = VecBuffer::from_text("abc");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        reg.set_register('a', "x".to_string(), false);
        reg.set_register('b', "@aA!\u{1b}".to_string(), false);
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "@b");
        assert_eq!(buf.text(), "bc!");
    }

    #[test]
    fn a_self_referential_macro_with_no_failing_key_is_capped() {
        let mut buf = VecBuffer::from_text("abc");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        reg.set_register('a', "@a".to_string(), false);
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "@a");
        assert!(!engine.has_pending_replay());
        assert_eq!(buf.text(), "abc");
    }

    #[test]
    fn stepped_dot_replays_its_keys_one_per_step() {
        let mut buf = VecBuffer::from_text("a b c");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "dw");
        assert_eq!(buf.text(), "b c");
        engine.handle_key_stepped(&mut buf, &c, &mut reg, Key::Char('.'), Modifiers::default());
        assert_eq!(buf.text(), "b c", "nothing runs until the host steps");
        let steps = step_all(&mut engine, &mut buf, &c, &mut reg);
        assert_eq!(steps.len(), 2, "`d` and `w`");
        assert_eq!(buf.text(), "c");
    }

    #[test]
    fn record_keys_appends_host_consumed_keys_to_the_recording() {
        let mut buf = VecBuffer::from_text("ab");
        let c = ctx();
        let mut engine = VimEngine::new();
        let mut reg = MapStore::default();
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "qa");
        engine.record_keys(&[
            (Key::Char(':'), Modifiers::default()),
            (Key::Char('w'), Modifiers::default()),
            (Key::Named(NamedKey::Enter), Modifiers::default()),
        ]);
        feed_with_registers(&mut engine, &mut buf, &c, &mut reg, "q");
        assert_eq!(
            reg.get_register('a').map(|(text, _)| text).as_deref(),
            Some(":w\r")
        );
        // Outside a recording it is a no-op.
        engine.record_keys(&[(Key::Char('x'), Modifiers::default())]);
        assert_eq!(
            reg.get_register('a').map(|(text, _)| text).as_deref(),
            Some(":w\r")
        );
    }
}
