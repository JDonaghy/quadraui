//! VS Code's default editor keybindings, on both platform tables, checked
//! against [`EditEngine`] through its public API only.
//!
//! [`WINDOWS_LINUX`] and [`MAC`] list every default key VS Code binds to an
//! editor command (`editorTextFocus`/`textInputFocus`), each either
//! [`Expect::Bound`] — the engine consumes it — or [`Expect::Host`] with
//! the reason it is the host's to run (a find widget, a language service,
//! the viewport, the workbench). A host-owned key must come back
//! [`KeyOutcome::Unhandled`], so the host's own binding runs. The
//! behaviour of the bound keys is checked by the tests below the tables
//! and by `tests/vscode_corpus.rs`.

use quadraui_edit::{EditEngine, HostContext, Platform};
use quadraui_text::{
    Effect, Key, KeyOutcome, Modifiers, NamedKey, Pos, Selection, Selections, TextBuffer, VecBuffer,
};

#[derive(Debug, Clone, Copy)]
enum Expect {
    Bound,
    Host(&'static str),
}

use Expect::{Bound, Host};

const FIND: &str = "find widget";
const LANGUAGE: &str = "language service";
const FOLDING: &str = "folding model";
const VIEWPORT: &str = "viewport scroll";
const WORKBENCH: &str = "workbench";

/// VS Code's Windows/Linux defaults. Chords are space-separated.
const WINDOWS_LINUX: &[(&str, Expect)] = &[
    ("Left", Bound),
    ("Right", Bound),
    ("Up", Bound),
    ("Down", Bound),
    ("Shift+Left", Bound),
    ("Shift+Right", Bound),
    ("Shift+Up", Bound),
    ("Shift+Down", Bound),
    ("Ctrl+Left", Bound),
    ("Ctrl+Right", Bound),
    ("Ctrl+Shift+Left", Bound),
    ("Ctrl+Shift+Right", Bound),
    ("Home", Bound),
    ("End", Bound),
    ("Shift+Home", Bound),
    ("Shift+End", Bound),
    ("Ctrl+Home", Bound),
    ("Ctrl+End", Bound),
    ("Ctrl+Shift+Home", Bound),
    ("Ctrl+Shift+End", Bound),
    ("PageUp", Bound),
    ("PageDown", Bound),
    ("Shift+PageUp", Bound),
    ("Shift+PageDown", Bound),
    ("Backspace", Bound),
    ("Shift+Backspace", Bound),
    ("Delete", Bound),
    ("Ctrl+Backspace", Bound),
    ("Ctrl+Delete", Bound),
    ("Enter", Bound),
    ("Ctrl+Enter", Bound),
    ("Ctrl+Shift+Enter", Bound),
    ("Tab", Bound),
    ("Shift+Tab", Bound),
    ("x", Bound),
    ("Ctrl+C", Bound),
    ("Ctrl+X", Bound),
    ("Ctrl+V", Bound),
    ("Ctrl+Insert", Bound),
    ("Shift+Insert", Bound),
    ("Shift+Delete", Bound),
    ("Ctrl+Z", Bound),
    ("Ctrl+Y", Bound),
    ("Ctrl+Shift+Z", Bound),
    ("Ctrl+A", Bound),
    ("Ctrl+L", Bound),
    ("Ctrl+D", Bound),
    ("Ctrl+Shift+L", Bound),
    ("Ctrl+F2", Bound),
    ("Ctrl+U", Bound),
    ("Ctrl+Alt+Up", Bound),
    ("Ctrl+Alt+Down", Bound),
    ("Alt+Up", Bound),
    ("Alt+Down", Bound),
    ("Shift+Alt+Up", Bound),
    ("Shift+Alt+Down", Bound),
    ("Ctrl+Shift+K", Bound),
    ("Ctrl+]", Bound),
    ("Ctrl+[", Bound),
    ("Ctrl+/", Bound),
    ("Shift+Alt+A", Bound),
    ("Ctrl+Shift+\\", Bound),
    ("Shift+Alt+Right", Bound),
    ("Shift+Alt+Left", Bound),
    ("Shift+Alt+I", Bound),
    ("Ctrl+G", Bound),
    ("Ctrl+Shift+Alt+Up", Bound),
    ("Ctrl+Shift+Alt+Down", Bound),
    ("Ctrl+Shift+Alt+Left", Bound),
    ("Ctrl+Shift+Alt+Right", Bound),
    ("Ctrl+Shift+Alt+PageUp", Bound),
    ("Ctrl+Shift+Alt+PageDown", Bound),
    ("Ctrl+K Ctrl+C", Bound),
    ("Ctrl+K Ctrl+U", Bound),
    ("Ctrl+K Ctrl+D", Bound),
    ("Ctrl+K Ctrl+X", Bound),
    ("Ctrl+F", Host(FIND)),
    ("Ctrl+H", Host(FIND)),
    ("F3", Host(FIND)),
    ("Shift+F3", Host(FIND)),
    ("Alt+Enter", Host(FIND)),
    ("Ctrl+Space", Host(LANGUAGE)),
    ("Ctrl+I", Host(LANGUAGE)),
    ("Ctrl+Shift+Space", Host(LANGUAGE)),
    ("Ctrl+.", Host(LANGUAGE)),
    ("F2", Host(LANGUAGE)),
    ("F12", Host(LANGUAGE)),
    ("Ctrl+F12", Host(LANGUAGE)),
    ("Alt+F12", Host(LANGUAGE)),
    ("Shift+F12", Host(LANGUAGE)),
    ("F8", Host(LANGUAGE)),
    ("Shift+F8", Host(LANGUAGE)),
    ("Shift+Alt+F", Host(LANGUAGE)),
    ("Ctrl+K Ctrl+F", Host(LANGUAGE)),
    ("Ctrl+K Ctrl+I", Host(LANGUAGE)),
    ("Ctrl+Shift+[", Host(FOLDING)),
    ("Ctrl+Shift+]", Host(FOLDING)),
    ("Ctrl+K Ctrl+0", Host(FOLDING)),
    ("Ctrl+K Ctrl+J", Host(FOLDING)),
    ("Ctrl+K Ctrl+L", Host(FOLDING)),
    ("Ctrl+Up", Host(VIEWPORT)),
    ("Ctrl+Down", Host(VIEWPORT)),
    ("Alt+PageUp", Host(VIEWPORT)),
    ("Alt+PageDown", Host(VIEWPORT)),
    ("Ctrl+PageUp", Host(WORKBENCH)),
    ("Ctrl+PageDown", Host(WORKBENCH)),
    ("Alt+Z", Host(WORKBENCH)),
    ("Ctrl+M", Host(WORKBENCH)),
    ("Ctrl+S", Host(WORKBENCH)),
    ("Ctrl+K M", Host(WORKBENCH)),
];

/// VS Code's macOS defaults, read through [`Platform::Mac`].
const MAC: &[(&str, Expect)] = &[
    ("Left", Bound),
    ("Right", Bound),
    ("Up", Bound),
    ("Down", Bound),
    ("Shift+Left", Bound),
    ("Shift+Right", Bound),
    ("Shift+Up", Bound),
    ("Shift+Down", Bound),
    ("Alt+Left", Bound),
    ("Alt+Right", Bound),
    ("Shift+Alt+Left", Bound),
    ("Shift+Alt+Right", Bound),
    ("Cmd+Left", Bound),
    ("Cmd+Right", Bound),
    ("Shift+Cmd+Left", Bound),
    ("Shift+Cmd+Right", Bound),
    ("Cmd+Up", Bound),
    ("Cmd+Down", Bound),
    ("Shift+Cmd+Up", Bound),
    ("Shift+Cmd+Down", Bound),
    ("Home", Bound),
    ("End", Bound),
    ("Shift+Home", Bound),
    ("Shift+End", Bound),
    ("PageUp", Bound),
    ("PageDown", Bound),
    ("Shift+PageUp", Bound),
    ("Shift+PageDown", Bound),
    ("Backspace", Bound),
    ("Shift+Backspace", Bound),
    ("Delete", Bound),
    ("Alt+Backspace", Bound),
    ("Alt+Delete", Bound),
    ("Cmd+Backspace", Bound),
    ("Cmd+Delete", Bound),
    ("Ctrl+A", Bound),
    ("Ctrl+E", Bound),
    ("Ctrl+F", Bound),
    ("Ctrl+B", Bound),
    ("Ctrl+N", Bound),
    ("Ctrl+P", Bound),
    ("Ctrl+D", Bound),
    ("Ctrl+H", Bound),
    ("Ctrl+K", Bound),
    ("Enter", Bound),
    ("Cmd+Enter", Bound),
    ("Cmd+Shift+Enter", Bound),
    ("Tab", Bound),
    ("Shift+Tab", Bound),
    ("x", Bound),
    ("Alt+@", Bound),
    ("Cmd+C", Bound),
    ("Cmd+X", Bound),
    ("Cmd+V", Bound),
    ("Cmd+Z", Bound),
    ("Cmd+Shift+Z", Bound),
    ("Cmd+A", Bound),
    ("Cmd+L", Bound),
    ("Cmd+D", Bound),
    ("Cmd+Shift+L", Bound),
    ("Cmd+F2", Bound),
    ("Cmd+U", Bound),
    ("Cmd+Alt+Up", Bound),
    ("Cmd+Alt+Down", Bound),
    ("Alt+Up", Bound),
    ("Alt+Down", Bound),
    ("Shift+Alt+Up", Bound),
    ("Shift+Alt+Down", Bound),
    ("Cmd+Shift+K", Bound),
    ("Cmd+]", Bound),
    ("Cmd+[", Bound),
    ("Cmd+/", Bound),
    ("Shift+Alt+A", Bound),
    ("Cmd+Shift+\\", Bound),
    ("Ctrl+Shift+Cmd+Right", Bound),
    ("Ctrl+Shift+Cmd+Left", Bound),
    ("Shift+Alt+I", Bound),
    ("Ctrl+G", Bound),
    ("Cmd+Shift+Alt+Up", Bound),
    ("Cmd+Shift+Alt+Down", Bound),
    ("Cmd+Shift+Alt+Left", Bound),
    ("Cmd+Shift+Alt+Right", Bound),
    ("Cmd+Shift+Alt+PageUp", Bound),
    ("Cmd+Shift+Alt+PageDown", Bound),
    ("Cmd+K Cmd+C", Bound),
    ("Cmd+K Cmd+U", Bound),
    ("Cmd+K Cmd+D", Bound),
    ("Cmd+K Cmd+X", Bound),
    ("Cmd+F", Host(FIND)),
    ("Cmd+Alt+F", Host(FIND)),
    ("Cmd+G", Host(FIND)),
    ("Cmd+Shift+G", Host(FIND)),
    ("Ctrl+Space", Host(LANGUAGE)),
    ("Cmd+I", Host(LANGUAGE)),
    ("Cmd+.", Host(LANGUAGE)),
    ("F2", Host(LANGUAGE)),
    ("F12", Host(LANGUAGE)),
    ("Shift+F12", Host(LANGUAGE)),
    ("F8", Host(LANGUAGE)),
    ("Shift+Alt+F", Host(LANGUAGE)),
    ("Cmd+K Cmd+F", Host(LANGUAGE)),
    ("Cmd+Alt+[", Host(FOLDING)),
    ("Cmd+Alt+]", Host(FOLDING)),
    ("Cmd+K Cmd+0", Host(FOLDING)),
    ("Ctrl+PageUp", Host(VIEWPORT)),
    ("Ctrl+PageDown", Host(VIEWPORT)),
    ("Cmd+PageUp", Host(VIEWPORT)),
    ("Cmd+PageDown", Host(VIEWPORT)),
    ("Ctrl+Left", Host(WORKBENCH)),
    ("Ctrl+Up", Host(WORKBENCH)),
    ("Ctrl+C", Host(WORKBENCH)),
    ("Cmd+S", Host(WORKBENCH)),
    ("Cmd+Alt+Left", Host(WORKBENCH)),
    ("Cmd+K M", Host(WORKBENCH)),
];

/// Parses one `Mod+Mod+Key` stroke (`Ctrl`, `Shift`, `Alt`, `Cmd`).
fn stroke(text: &str) -> (Key, Modifiers) {
    let mut mods = Modifiers::default();
    let mut parts: Vec<&str> = text.split('+').collect();
    // A literal `+` key would split into empty parts; this table has none.
    let name = parts.pop().expect("a key name");
    for part in parts {
        match part {
            "Ctrl" => mods.ctrl = true,
            "Shift" => mods.shift = true,
            "Alt" => mods.alt = true,
            "Cmd" => mods.cmd = true,
            other => panic!("unknown modifier {other:?} in {text:?}"),
        }
    }
    let named = match name {
        "Left" => Some(NamedKey::Left),
        "Right" => Some(NamedKey::Right),
        "Up" => Some(NamedKey::Up),
        "Down" => Some(NamedKey::Down),
        "Home" => Some(NamedKey::Home),
        "End" => Some(NamedKey::End),
        "PageUp" => Some(NamedKey::PageUp),
        "PageDown" => Some(NamedKey::PageDown),
        "Backspace" => Some(NamedKey::Backspace),
        "Delete" => Some(NamedKey::Delete),
        "Insert" => Some(NamedKey::Insert),
        "Enter" => Some(NamedKey::Enter),
        "Tab" => Some(NamedKey::Tab),
        "Escape" => Some(NamedKey::Escape),
        "Space" => None,
        f if f.len() > 1 && f.starts_with('F') => Some(NamedKey::F(f[1..].parse().unwrap())),
        _ => None,
    };
    let key = match (named, name) {
        (Some(named), _) => Key::Named(named),
        (None, "Space") => Key::Char(' '),
        (None, single) => {
            let mut chars = single.chars();
            let c = chars.next().expect("a key character");
            assert!(chars.next().is_none(), "unknown key {single:?} in {text:?}");
            Key::Char(c.to_ascii_lowercase())
        }
    };
    (key, mods)
}

fn ctx_for(platform: Platform) -> HostContext {
    let mut ctx = HostContext::default();
    ctx.platform = platform;
    ctx.language_id = "rust".to_string();
    ctx
}

/// Runs `keys` (space-separated strokes) on a fresh engine and returns the
/// outcome of the last one.
fn outcome(platform: Platform, keys: &str) -> KeyOutcome {
    let ctx = ctx_for(platform);
    let mut buf = VecBuffer::from_text("let x = f(a, b);\n    foo bar\nbaz");
    let mut sel = Selections::cursor(Pos::new(0, 10));
    let mut engine = EditEngine::new();
    for s in keys.split(' ') {
        let (key, mods) = stroke(s);
        engine.handle_key(key, mods, &mut buf, &mut sel, &ctx);
    }
    engine.last_key_outcome()
}

fn check_table(platform: Platform, table: &[(&str, Expect)]) {
    let mut problems = Vec::new();
    for &(keys, expect) in table {
        let got = outcome(platform, keys);
        match expect {
            Bound if got != KeyOutcome::Consumed => {
                problems.push(format!("{keys}: expected bound, got {got:?}"));
            }
            Host(reason) if !matches!(got, KeyOutcome::Unhandled(_)) => {
                problems.push(format!(
                    "{keys}: expected left to the host ({reason}), got {got:?}"
                ));
            }
            _ => {}
        }
    }
    assert!(
        problems.is_empty(),
        "{platform:?}:\n{}",
        problems.join("\n")
    );
}

#[test]
fn every_windows_linux_default_editor_key_is_bound_or_host_owned() {
    check_table(Platform::WindowsLinux, WINDOWS_LINUX);
}

#[test]
fn every_mac_default_editor_key_is_bound_or_host_owned() {
    check_table(Platform::Mac, MAC);
}

// ---------------------------------------------------------------------
// Behaviour of the keys this engine binds.
// ---------------------------------------------------------------------

struct Session {
    engine: EditEngine,
    buf: VecBuffer,
    sel: Selections,
    ctx: HostContext,
    effects: Vec<Effect>,
}

impl Session {
    fn new(platform: Platform, text: &str, sel: Selections) -> Self {
        Self {
            engine: EditEngine::new(),
            buf: VecBuffer::from_text(text),
            sel,
            ctx: ctx_for(platform),
            effects: Vec::new(),
        }
    }

    fn at(platform: Platform, text: &str, line: usize, col: usize) -> Self {
        Self::new(platform, text, Selections::cursor(Pos::new(line, col)))
    }

    fn press(&mut self, keys: &str) -> &mut Self {
        for s in keys.split(' ') {
            let (key, mods) = stroke(s);
            self.effects =
                self.engine
                    .handle_key(key, mods, &mut self.buf, &mut self.sel, &self.ctx);
        }
        self
    }

    fn type_text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.effects = self.engine.handle_key(
                Key::Char(c),
                Modifiers::default(),
                &mut self.buf,
                &mut self.sel,
                &self.ctx,
            );
        }
        self
    }

    fn text(&self) -> String {
        self.buf.text()
    }

    fn head(&self) -> Pos {
        self.sel.primary().head
    }

    fn ranges(&self) -> Vec<(Pos, Pos)> {
        self.sel.iter().map(|s| (s.anchor, s.head)).collect()
    }
}

const WIN: Platform = Platform::WindowsLinux;
const MAC_P: Platform = Platform::Mac;

fn p(line: usize, col: usize) -> Pos {
    Pos::new(line, col)
}

#[test]
fn mac_cmd_and_option_arrows_move_by_line_edge_and_word() {
    let mut s = Session::at(MAC_P, "  foo bar\nbaz", 0, 5);
    s.press("Cmd+Left");
    assert_eq!(s.head(), p(0, 2), "Cmd+Left is smart Home");
    s.press("Cmd+Right");
    assert_eq!(s.head(), p(0, 9), "Cmd+Right is End");
    s.press("Alt+Left");
    assert_eq!(s.head(), p(0, 6), "Option+Left is word left");
    s.press("Cmd+Down");
    assert_eq!(s.head(), p(1, 3), "Cmd+Down is the document end");
    s.press("Shift+Cmd+Up");
    assert_eq!(s.ranges(), vec![(p(1, 3), p(0, 0))]);
}

#[test]
fn mac_line_deletes_and_emacs_keys() {
    let mut s = Session::at(MAC_P, "hello world", 0, 6);
    s.press("Cmd+Backspace");
    assert_eq!(s.text(), "world");
    s.press("Ctrl+E");
    assert_eq!(s.head(), p(0, 5));
    s.press("Ctrl+A");
    assert_eq!(s.head(), p(0, 0));
    s.press("Ctrl+F Ctrl+K");
    assert_eq!(s.text(), "w");
    s.press("Alt+Backspace");
    assert_eq!(s.text(), "");
}

#[test]
fn mac_cmd_c_copies_and_ctrl_c_is_left_to_the_host() {
    let mut s = Session::at(MAC_P, "abc", 0, 0);
    s.press("Cmd+C");
    assert_eq!(
        s.effects,
        vec![Effect::ClipboardSet {
            text: "abc\n".to_string(),
            linewise: true
        }]
    );
    s.press("Ctrl+C");
    assert!(matches!(
        s.engine.last_key_outcome(),
        KeyOutcome::Unhandled(_)
    ));
}

#[test]
fn mac_option_composed_character_types_itself() {
    let mut s = Session::at(MAC_P, "", 0, 0);
    s.press("Alt+@");
    assert_eq!(s.text(), "@");
}

#[test]
fn arrows_backspace_and_delete_step_by_grapheme_cluster() {
    // "e" + combining acute, then a woman-ZWJ-laptop emoji, then "z".
    let text = "e\u{301}\u{1F469}\u{200D}\u{1F4BB}z";
    let mut s = Session::at(WIN, text, 0, 0);
    s.press("Right");
    assert_eq!(s.head(), p(0, 2));
    s.press("Right");
    assert_eq!(s.head(), p(0, 5));
    s.press("Left");
    assert_eq!(s.head(), p(0, 2));
    s.press("Delete");
    assert_eq!(s.text(), "e\u{301}z");
    s.press("Backspace");
    assert_eq!(s.text(), "z");
    assert_eq!(s.head(), p(0, 0));
}

#[test]
fn ctrl_shift_backslash_jumps_between_matching_brackets() {
    let mut s = Session::at(WIN, "f(a, [b]) c", 0, 1);
    s.press("Ctrl+Shift+\\");
    assert_eq!(s.head(), p(0, 8), "from the opener to its closer");
    s.press("Ctrl+Shift+\\");
    assert_eq!(s.head(), p(0, 1), "and back");
    let mut s = Session::at(WIN, "f(a, [b]) c", 0, 3);
    s.press("Ctrl+Shift+\\");
    assert_eq!(s.head(), p(0, 8), "inside a pair, to its closer");
}

#[test]
fn shift_alt_right_expands_and_shift_alt_left_shrinks() {
    let mut s = Session::at(WIN, "call(foo bar)", 0, 6);
    s.press("Shift+Alt+Right");
    assert_eq!(s.ranges(), vec![(p(0, 5), p(0, 8))], "the word");
    s.press("Shift+Alt+Right");
    assert_eq!(
        s.ranges(),
        vec![(p(0, 5), p(0, 12))],
        "the bracket contents"
    );
    s.press("Shift+Alt+Right");
    assert_eq!(s.ranges(), vec![(p(0, 4), p(0, 13))], "with the brackets");
    s.press("Shift+Alt+Right");
    assert_eq!(s.ranges(), vec![(p(0, 0), p(0, 13))], "the line");
    s.press("Shift+Alt+Left Shift+Alt+Left");
    assert_eq!(s.ranges(), vec![(p(0, 5), p(0, 12))]);
    s.press("Shift+Alt+Left Shift+Alt+Left");
    assert_eq!(s.ranges(), vec![(p(0, 6), p(0, 6))], "back to the cursor");
}

#[test]
fn shift_alt_a_wraps_and_unwraps_a_block_comment() {
    let sel = Selections::single(Selection::new(p(0, 4), p(0, 7)));
    let mut s = Session::new(WIN, "let foo = 1;", sel);
    s.press("Shift+Alt+A");
    assert_eq!(s.text(), "let /* foo */ = 1;");
    assert_eq!(s.ranges(), vec![(p(0, 7), p(0, 10))]);
    s.press("Shift+Alt+A");
    assert_eq!(s.text(), "let foo = 1;");
    assert_eq!(s.ranges(), vec![(p(0, 4), p(0, 7))]);

    let mut s = Session::at(WIN, "x", 0, 1);
    s.press("Shift+Alt+A");
    assert_eq!(s.text(), "x/*  */");
    assert_eq!(s.head(), p(0, 4));
}

#[test]
fn ctrl_u_undoes_cursor_moves_until_an_edit() {
    let mut s = Session::at(WIN, "abc def", 0, 0);
    s.press("End Ctrl+Left");
    assert_eq!(s.head(), p(0, 4));
    s.press("Ctrl+U");
    assert_eq!(s.head(), p(0, 7));
    s.press("Ctrl+U");
    assert_eq!(s.head(), p(0, 0));
    s.press("Ctrl+U");
    assert_eq!(s.head(), p(0, 0), "nothing left to undo");

    s.press("End").type_text("!").press("Ctrl+U");
    assert_eq!(s.head(), p(0, 8), "an edit clears the cursor history");
}

#[test]
fn shift_delete_cuts_and_shift_insert_pastes_and_ctrl_insert_copies() {
    let mut s = Session::at(WIN, "one\ntwo", 0, 1);
    s.press("Ctrl+Insert");
    assert_eq!(
        s.effects,
        vec![Effect::ClipboardSet {
            text: "one\n".to_string(),
            linewise: true
        }]
    );
    s.press("Shift+Delete");
    assert_eq!(s.text(), "two");
    s.press("Shift+Insert");
    assert_eq!(s.effects, vec![Effect::ClipboardGet]);
}

#[test]
fn ctrl_shift_alt_down_selects_a_column() {
    let mut s = Session::at(WIN, "abcd\nefgh\nij", 0, 1);
    s.press("Ctrl+Shift+Alt+Right Ctrl+Shift+Alt+Down Ctrl+Shift+Alt+Down");
    assert_eq!(
        s.ranges(),
        vec![(p(0, 1), p(0, 2)), (p(1, 1), p(1, 2)), (p(2, 1), p(2, 2))]
    );
    assert_eq!(s.sel.primary_index(), 2);
}

#[test]
fn shift_alt_i_puts_a_cursor_at_the_end_of_every_selected_line() {
    let sel = Selections::single(Selection::new(p(0, 1), p(2, 1)));
    let mut s = Session::new(WIN, "ab\ncde\nfg", sel);
    s.press("Shift+Alt+I");
    let heads: Vec<Pos> = s.sel.iter().map(|x| x.head).collect();
    assert_eq!(heads, vec![p(0, 2), p(1, 3), p(2, 1)]);
}

#[test]
fn ctrl_k_ctrl_x_trims_trailing_whitespace() {
    let mut s = Session::at(WIN, "a  \nb\t\nc", 1, 1);
    s.press("Ctrl+K Ctrl+X");
    assert_eq!(s.text(), "a\nb\nc");
    assert_eq!(s.head(), p(1, 1));
}

#[test]
fn ctrl_k_ctrl_d_moves_the_selection_to_the_next_match() {
    let sel = Selections::single(Selection::new(p(0, 0), p(0, 3)));
    let mut s = Session::new(WIN, "foo bar foo", sel);
    s.press("Ctrl+K Ctrl+D");
    assert_eq!(s.ranges(), vec![(p(0, 8), p(0, 11))]);
}

#[test]
fn escape_collapses_a_selection_to_its_head() {
    let sel = Selections::single(Selection::new(p(0, 0), p(0, 2)));
    let mut s = Session::new(WIN, "abc", sel);
    s.press("Escape");
    assert_eq!(s.ranges(), vec![(p(0, 2), p(0, 2))]);
    s.press("Escape");
    assert!(matches!(
        s.engine.last_key_outcome(),
        KeyOutcome::Unhandled(_)
    ));
}

#[test]
fn ctrl_up_leaves_the_cursor_for_the_host_to_scroll() {
    let mut s = Session::at(WIN, "a\nb", 1, 0);
    s.press("Ctrl+Up");
    assert_eq!(s.head(), p(1, 0));
}

#[test]
fn typing_auto_closes_steps_over_and_deletes_pairs() {
    let mut s = Session::at(WIN, "", 0, 0);
    s.type_text("f(");
    assert_eq!(s.text(), "f()");
    assert_eq!(s.head(), p(0, 2));
    s.type_text("a)");
    assert_eq!(s.text(), "f(a)", "the closer is typed over");
    s.type_text("[");
    s.press("Backspace");
    assert_eq!(s.text(), "f(a)", "Backspace deletes both halves");
}

#[test]
fn typing_a_quote_over_a_selection_surrounds_it() {
    let sel = Selections::single(Selection::new(p(0, 0), p(0, 3)));
    let mut s = Session::new(WIN, "abc", sel);
    s.type_text("'");
    assert_eq!(s.text(), "'abc'");
    assert_eq!(s.ranges(), vec![(p(0, 1), p(0, 4))]);
}

#[test]
fn pairs_follow_their_host_context_switches() {
    let mut s = Session::at(WIN, "", 0, 0);
    s.ctx.auto_closing_brackets = false;
    s.type_text("(");
    assert_eq!(s.text(), "(");
}

#[test]
fn moving_the_cursor_forgets_the_auto_inserted_closer() {
    let mut s = Session::at(WIN, "", 0, 0);
    s.type_text("(");
    s.press("Right Left");
    s.type_text(")");
    assert_eq!(
        s.text(),
        "())",
        "a closer is only typed over while typing continues"
    );
}
