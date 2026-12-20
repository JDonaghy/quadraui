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
//! [`play`]'s own replayed keystrokes are dispatched through
//! [`VimEngine::handle_key_mod_with_registers`] exactly like a live
//! keystroke, so a nested `@a` (a recursive or self-modifying macro), a
//! dot-repeat, and an edit's own register bookkeeping all fall out for
//! free from that one dispatch path rather than needing a second replay
//! mechanism here. [`VimEngine::command_failed`] is this module's own
//! abort signal: a replayed motion that fails to move (`crate::motion`'s
//! `f`/`F`/`t`/`T` not finding its target, `j`/`k` already at the
//! buffer's last/first line) sets it, and [`play`] stops the rest of that
//! macro invocation — and any outstanding repeat count — right there,
//! the same way Vim's own bell-on-failure does; this is also what makes a
//! self-referential macro terminate at the buffer's edge instead of
//! recursing forever.

use quadraui_text::{Effect, Key, Modifiers, NamedKey, RegisterStore, TextBuffer};

use crate::engine::{HostContext, VimEngine};

/// Recursion/repeat-nesting guard for `@{reg}` (a self-referential or
/// mutually-recursive macro) — matches vimcode's own
/// `MAX_MACRO_RECURSION`, comfortably above any legitimate nesting depth
/// this crate's grammar produces.
const MAX_MACRO_RECURSION: usize = 100;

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
pub(crate) fn handle_play_key<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    name: char,
    count: usize,
) -> Vec<Effect> {
    match name {
        '@' => match engine.last_macro_register {
            Some(register) => play(engine, buf, ctx, reg, register, count),
            None => Vec::new(),
        },
        c if c.is_ascii_alphanumeric() => {
            play(engine, buf, ctx, reg, c.to_ascii_lowercase(), count)
        }
        _ => Vec::new(),
    }
}

/// Plays `register`'s content `count` times (`:h @`), each time re-reading
/// the register fresh (a self-modifying macro's later repeats see its own
/// earlier append) and replaying its decoded keys one at a time through
/// [`VimEngine::handle_key_mod_with_registers`] — the same dispatch a live
/// keystroke uses, so a nested `@a`, a `.` inside the macro, and the
/// macro's own register/mark bookkeeping all run exactly as if the host
/// had typed them. Stops early — the rest of the current invocation *and*
/// any remaining count — the moment a replayed key sets
/// [`VimEngine::command_failed`], the same way Vim's own bell-on-failure
/// aborts a macro (`:h recording`): this is what makes a self-referential
/// macro's recursion terminate at a buffer edge instead of looping
/// forever, and [`MAX_MACRO_RECURSION`] is the backstop for one that
/// doesn't hit a failing motion first.
pub(crate) fn play<B: TextBuffer, R: RegisterStore>(
    engine: &mut VimEngine,
    buf: &mut B,
    ctx: &HostContext,
    reg: &mut R,
    register: char,
    count: usize,
) -> Vec<Effect> {
    let mut effects = Vec::new();
    for _ in 0..count {
        if engine.macro_depth >= MAX_MACRO_RECURSION {
            engine.command_failed = true;
            break;
        }
        let Some((text, _linewise)) = reg.get_register(register) else {
            break;
        };
        if text.is_empty() {
            break;
        }
        engine.last_macro_register = Some(register);
        engine.macro_depth += 1;
        for (key, mods) in decode(&text) {
            effects.extend(engine.handle_key_mod_with_registers(buf, ctx, reg, key, mods));
            if engine.command_failed {
                break;
            }
        }
        engine.macro_depth -= 1;
        if engine.command_failed {
            break;
        }
    }
    effects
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

    use quadraui_text::{NamedKey, VecBuffer};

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
}
