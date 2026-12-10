//! Conformance runner over the hand-written, VS Code-behaviour corpus in
//! `tests/corpus/*.toml` — see `tests/corpus/README.md` for the fixture
//! shape and provenance.
//!
//! Every fixture's `expect` records VS Code's own behaviour, not the
//! current [`EditEngine`]'s. A fixture that fails because the engine
//! diverges is listed in [`KNOWN_DEVIATIONS`] with the reason. The gate is
//! bidirectional, same as `quadraui-vim`'s own corpus gate
//! (`quadraui-vim/tests/conformance.rs`): an entry that stops matching
//! reality (a case that now passes despite being listed, or a listed label
//! that no longer exists or was never run) fails the test, so the list can
//! only shrink honestly.

use std::fmt::Write as _;

use quadraui_edit::{EditEngine, HostContext};
use quadraui_text::{
    Effect, Key, Modifiers, NamedKey, Pos, Selection, Selections, TextBuffer, VecBuffer,
};
use serde::Deserialize;

// ---------------------------------------------------------------------
// Fixture shape (mirrors tests/corpus/README.md).
// ---------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CorpusFile {
    #[serde(default, rename = "case")]
    cases: Vec<Fixture>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    label: String,
    lines: Vec<String>,
    keys: String,
    #[serde(default)]
    setup: String,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
    #[serde(default)]
    paste: Option<PasteSpec>,
    expect: Expect,
}

#[derive(Debug, Deserialize)]
struct SelectionSpec {
    anchor: PosSpec,
    head: PosSpec,
}

#[derive(Debug, Deserialize, Clone, Copy)]
struct PosSpec {
    line: usize,
    col: usize,
}

impl From<PosSpec> for Pos {
    fn from(spec: PosSpec) -> Self {
        Pos::new(spec.line, spec.col)
    }
}

/// A host delivering clipboard contents back to [`EditEngine::paste`] after
/// every key in a fixture's `keys` has run — see `tests/corpus/README.md`'s
/// `paste` field.
#[derive(Debug, Deserialize)]
struct PasteSpec {
    text: String,
    linewise: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    lines: Vec<String>,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
    mode: String,
    /// This engine has no registers; a fixture that sets this can never
    /// run (see [`run_fixture`]).
    #[serde(default)]
    regs: Option<toml::Value>,
    /// `None` means "don't care" — most motion/selection fixtures return no
    /// effects at all, so only the fixtures that do return one or more set
    /// this.
    #[serde(default)]
    effects: Option<Vec<EffectSpec>>,
}

/// The subset of [`Effect`] this corpus's fixtures can assert, by `kind`.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EffectSpec {
    ClipboardGet,
    ClipboardSet {
        text: String,
        linewise: bool,
    },
    HostCommand {
        name: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

impl From<&EffectSpec> for Effect {
    fn from(spec: &EffectSpec) -> Self {
        match spec {
            EffectSpec::ClipboardGet => Effect::ClipboardGet,
            EffectSpec::ClipboardSet { text, linewise } => Effect::ClipboardSet {
                text: text.clone(),
                linewise: *linewise,
            },
            EffectSpec::HostCommand { name, args } => {
                Effect::HostCommand(name.clone(), args.clone())
            }
        }
    }
}

// ---------------------------------------------------------------------
// The corpus itself.
// ---------------------------------------------------------------------

/// One `(area, TOML)` pair per `tests/corpus/*.toml` file.
const AREAS: &[(&str, &str)] = &[
    ("motion", include_str!("corpus/motion.toml")),
    ("clipboard", include_str!("corpus/clipboard.toml")),
    ("lines", include_str!("corpus/lines.toml")),
    ("comment", include_str!("corpus/comment.toml")),
    ("multicursor", include_str!("corpus/multicursor.toml")),
];

/// Cases whose `expect` records VS Code's real behaviour (per
/// `tests/corpus/README.md`'s Provenance section) but that currently fail
/// against [`EditEngine`] — recording a real mismatch rather than silently
/// skipping it. Bidirectional with [`classify`] (mirroring
/// `quadraui-vim/tests/conformance.rs`'s own `KNOWN_DEVIATIONS`): a listed
/// label that starts passing, or that was never run at all, fails the
/// suite too, so this list can only shrink honestly as the underlying
/// `EditEngine` bug gets fixed.
const KNOWN_DEVIATIONS: &[(&str, &str)] = &[
    // `Ctrl+Delete`/`Ctrl+Backspace` reuse `Ctrl+Right`/`Ctrl+Left`'s full
    // `word_forward`/`word_backward` (which also skips the separator run,
    // or an entire blank line, after/before the word) instead of stopping
    // at the current run's own end the way VS Code's
    // `deleteWordRight`/`deleteWordLeft` do.
    (
        "clipboard",
        "clipboard:ctrl+delete stops at the current word's own end",
    ),
    (
        "clipboard",
        "clipboard:ctrl+delete from mid-line does not cross into a following blank line",
    ),
    (
        "clipboard",
        "clipboard:ctrl+delete at end of line only joins with the next line",
    ),
    // VS Code's `getPlainTextToCopy` drops an empty range once at least
    // one other range is non-empty, rather than falling back to that
    // empty range's whole-line copy; `EditEngine` currently merges a
    // cursor into any selection sharing its line into one whole-line cut.
    (
        "clipboard",
        "clipboard:ctrl+x with a cursor beside a selection on its line only cuts the selection",
    ),
    // VS Code's `Ctrl+Right` (`cursorWordEndRight`) and its
    // `Ctrl+Shift+Right` select variant both use `WordNavigationType::WordEnd`,
    // landing on the current/next word's end and skipping a lone separator
    // followed by a word; `EditEngine`'s `word_forward` lands on the start
    // of the next word or separator run instead (and skips a whole blank
    // line in one press).
    (
        "motion",
        "motion:ctrl+right twice from a word's start lands on the second word's end",
    ),
    (
        "motion",
        "motion:ctrl+right from a word's start lands on that word's end",
    ),
    (
        "motion",
        "motion:ctrl+right skips a lone separator followed by a word",
    ),
    (
        "motion",
        "motion:ctrl+right stops at the end of the current line before a blank line",
    ),
    (
        "motion",
        "motion:shift+ctrl+right extends to the current word's own end",
    ),
    // VS Code's `Ctrl+Left` (`cursorWordLeft`, `WordStartFast`) skips a
    // lone separator directly before a word and, from column 0, stops on a
    // blank line above; `EditEngine`'s `word_backward` stops on the lone
    // separator and skips the whole blank line.
    (
        "motion",
        "motion:ctrl+left skips a lone separator before a word",
    ),
    (
        "motion",
        "motion:ctrl+left from a line's start stops on a blank line above it",
    ),
    // VS Code's `ShiftCommand` keeps a selection's start column unchanged
    // when it begins at or before the line's first non-blank column,
    // rather than shifting it right with the newly inserted indent;
    // `EditEngine`'s `Ctrl+]` shifts every selection endpoint uniformly.
    (
        "lines",
        "lines:ctrl+] indents every touched line with spaces by default",
    ),
];

// ---------------------------------------------------------------------
// Key notation: `<...>` tokens — a named key, or a single character,
// optionally prefixed `<M-...>` where `M` is any combination of `C`
// (Ctrl), `S` (Shift) and `A` (Alt) — plus bare characters outside `<...>`.
// See tests/corpus/README.md's "Key notation" section.
// ---------------------------------------------------------------------

/// Parses a fixture's `keys` string into a sequence of
/// `quadraui_text::Key`s paired with the `Modifiers` held alongside each
/// one, or `None` if it names something this runner can't spell (no
/// fixture in this corpus does, but a future one could add a key this
/// parser doesn't know).
///
/// Every `<...>` token not matching `<[CSA]+-...>` is still parsed as its
/// own token (e.g. `<Right>`, `<Enter>`) — this corpus never needs a
/// literal `<` character, so unlike `quadraui-vim`'s own `parse_keys` this
/// one makes no attempt to disambiguate one from an unclosed tag.
fn parse_keys(keys: &str) -> Option<Vec<(Key, Modifiers)>> {
    let mut out = Vec::new();
    let mut chars = keys.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            out.push((Key::Char(c), Modifiers::default()));
            continue;
        }
        let token: String = chars.by_ref().take_while(|&c2| c2 != '>').collect();
        out.push(parse_token(&token)?);
    }
    Some(out)
}

/// Parses one `<...>` token's inner text: `<name>` or `<Mods-name>` where
/// `Mods` is a non-empty run of `C`/`S`/`A` characters. `name` is either a
/// named key (`Right`, `Enter`, `BS`, ...) or exactly one character, held
/// with whichever of `Modifiers::{ctrl,shift,alt}` `Mods` named.
fn parse_token(token: &str) -> Option<(Key, Modifiers)> {
    let (mods_str, name) = match token.find('-') {
        Some(idx) if idx > 0 && token[..idx].chars().all(|c| matches!(c, 'C' | 'S' | 'A')) => {
            (&token[..idx], &token[idx + 1..])
        }
        _ => ("", token),
    };
    if name.is_empty() {
        return None;
    }
    let mods = Modifiers {
        ctrl: mods_str.contains('C'),
        shift: mods_str.contains('S'),
        alt: mods_str.contains('A'),
        cmd: false,
    };
    let named = match name {
        "Right" => Some(NamedKey::Right),
        "Left" => Some(NamedKey::Left),
        "Up" => Some(NamedKey::Up),
        "Down" => Some(NamedKey::Down),
        "Home" => Some(NamedKey::Home),
        "End" => Some(NamedKey::End),
        "PageUp" => Some(NamedKey::PageUp),
        "PageDown" => Some(NamedKey::PageDown),
        "Enter" => Some(NamedKey::Enter),
        "Backspace" | "BS" => Some(NamedKey::Backspace),
        "Delete" | "Del" => Some(NamedKey::Delete),
        "Tab" => Some(NamedKey::Tab),
        "Escape" | "Esc" => Some(NamedKey::Escape),
        _ => None,
    };
    let key = match named {
        Some(named) => Key::Named(named),
        None => {
            let mut cs = name.chars();
            let c = cs.next()?;
            cs.next().is_none().then_some(())?;
            Key::Char(c)
        }
    };
    Some((key, mods))
}

#[cfg(test)]
mod key_notation_tests {
    use super::*;

    fn plain(k: Key) -> (Key, Modifiers) {
        (k, Modifiers::default())
    }

    fn with_mods(k: Key, mods: Modifiers) -> (Key, Modifiers) {
        (k, mods)
    }

    #[test]
    fn a_named_key_with_no_modifier_prefix() {
        assert_eq!(
            parse_keys("<Right>"),
            Some(vec![plain(Key::Named(NamedKey::Right))])
        );
    }

    #[test]
    fn a_single_modifier_letter_holds_that_modifier() {
        assert_eq!(
            parse_keys("<C-Right>"),
            Some(vec![with_mods(
                Key::Named(NamedKey::Right),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                }
            )])
        );
    }

    #[test]
    fn combined_modifier_letters_hold_every_one_named() {
        assert_eq!(
            parse_keys("<CS-Right>"),
            Some(vec![with_mods(
                Key::Named(NamedKey::Right),
                Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Modifiers::default()
                }
            )])
        );
    }

    #[test]
    fn a_modified_single_character_is_a_char_key_not_a_named_one() {
        assert_eq!(
            parse_keys("<C-c>"),
            Some(vec![with_mods(
                Key::Char('c'),
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                }
            )])
        );
    }

    #[test]
    fn a_chord_is_two_consecutive_tokens() {
        let ctrl = || Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert_eq!(
            parse_keys("<C-k><C-c>"),
            Some(vec![
                with_mods(Key::Char('k'), ctrl()),
                with_mods(Key::Char('c'), ctrl()),
            ])
        );
    }

    #[test]
    fn a_bare_character_outside_brackets_carries_no_modifiers() {
        assert_eq!(parse_keys("x"), Some(vec![plain(Key::Char('x'))]));
    }

    #[test]
    fn an_empty_keys_string_is_zero_keystrokes() {
        assert_eq!(parse_keys(""), Some(vec![]));
    }

    #[test]
    fn a_name_this_parser_does_not_know_is_unsupported() {
        assert_eq!(parse_keys("<Foo>"), None);
    }
}

// ---------------------------------------------------------------------
// `setup` -> `HostContext` (tests/corpus/README.md's `editor.<name>=<value>`
// lines).
// ---------------------------------------------------------------------

/// Parses `setup` into a [`HostContext`]. An unrecognised `editor.<name>`
/// is ignored rather than rejected, so a future corpus addition can use a
/// new setting without this parser rejecting the whole fixture file on
/// sight — but a *recognised* name with a value this parser can't make
/// sense of (an unparseable `viewportRows`, an `insertSpaces` that's
/// neither `true` nor `false`, an unknown `commentOverrides` field) is an
/// `Err` rather than silently falling back to that field's default, so a
/// typo in a fixture's `setup` fails loudly instead of quietly running
/// under defaults and passing for the wrong reason.
fn host_context_from_setup(setup: &str) -> Result<HostContext, String> {
    let mut ctx = HostContext::default();
    for line in setup.lines() {
        let Some(rest) = line.trim().strip_prefix("editor.") else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        match name {
            "wordSeparators" => ctx.word_separators = value.to_string(),
            "viewportRows" => ctx.viewport_rows = parse_usize(name, value)?,
            "indentSize" => ctx.indent_size = parse_usize(name, value)?,
            "insertSpaces" => ctx.insert_spaces = parse_bool(name, value)?,
            "languageId" => ctx.language_id = value.to_string(),
            // `editor.commentOverrides.<lang>.<field>=<value>`, `field` one
            // of `line`/`blockOpen`/`blockClose` — `HostContext`'s own
            // per-language override table, keyed by `lang`.
            _ if name.starts_with("commentOverrides.") => {
                set_comment_override(&mut ctx, name, value)?;
            }
            _ => {}
        }
    }
    Ok(ctx)
}

/// Applies one `commentOverrides.<lang>.<field>=<value>` `setup` line to
/// `ctx.comment_overrides`, creating `lang`'s entry on first use. `Err` on
/// a `field` that isn't `line`/`blockOpen`/`blockClose`, or a line missing
/// the `<lang>.<field>` shape entirely.
fn set_comment_override(ctx: &mut HostContext, name: &str, value: &str) -> Result<(), String> {
    let rest = name
        .strip_prefix("commentOverrides.")
        .ok_or_else(|| format!("setup: malformed commentOverrides line {name:?}"))?;
    let (lang, field) = rest
        .split_once('.')
        .ok_or_else(|| format!("setup: commentOverrides.{rest} is missing its <field>"))?;
    let entry = ctx.comment_overrides.entry(lang.to_string()).or_default();
    match field {
        "line" => entry.line = value.to_string(),
        "blockOpen" => entry.block_open = value.to_string(),
        "blockClose" => entry.block_close = value.to_string(),
        _ => return Err(format!("setup: unknown commentOverrides field {field:?}")),
    }
    Ok(())
}

fn parse_usize(name: &str, value: &str) -> Result<usize, String> {
    value
        .parse()
        .map_err(|_| format!("setup: editor.{name}={value:?} isn't a non-negative integer"))
}

fn parse_bool(name: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!(
            "setup: editor.{name}={value:?} isn't \"true\" or \"false\""
        )),
    }
}

// ---------------------------------------------------------------------
// Running one fixture.
// ---------------------------------------------------------------------

fn build_selections(specs: &[SelectionSpec]) -> Selections {
    let mut specs = specs.iter();
    let first = specs.next().map_or_else(
        || Selection::cursor(Pos::default()),
        |s| Selection::new(s.anchor.into(), s.head.into()),
    );
    let mut sels = Selections::single(first);
    for spec in specs {
        sels.push(Selection::new(spec.anchor.into(), spec.head.into()));
    }
    sels
}

/// `"select"` if the resulting primary selection is non-empty, `"insert"`
/// otherwise. `EditEngine` has no modal state of its own (unlike
/// `quadraui-vim`'s `VimEngine`); this is derived from the primary
/// selection's own shape purely for shape parity with that crate's
/// corpus — see tests/corpus/README.md's `expect.mode`.
fn mode_name(sel: &Selections) -> &'static str {
    if sel.primary().is_cursor() {
        "insert"
    } else {
        "select"
    }
}

/// Runs `fixture` against a fresh `EditEngine` + `VecBuffer`, returning
/// `Ok(())` on an exact match of `expect` or `Err(reason)` describing the
/// first mismatch. `Err` also covers "can't even be attempted" (an
/// unsupported key, a `setup` line `host_context_from_setup` rejects, or
/// an `expect.regs` assertion — this engine has no registers).
fn run_fixture(fixture: &Fixture) -> Result<(), String> {
    if fixture.expect.regs.is_some() {
        return Err("expect.regs: registers aren't implemented".to_string());
    }
    let keys = parse_keys(&fixture.keys).ok_or("unsupported key notation in `keys`")?;
    let ctx = host_context_from_setup(&fixture.setup)?;
    let mut buf = VecBuffer::from_text(&fixture.lines.join("\n"));
    let mut sel = build_selections(&fixture.selections);
    let mut engine = EditEngine::new();

    let mut got_effects = Vec::new();
    for (key, mods) in keys {
        got_effects.extend(engine.handle_key(key, mods, &mut buf, &mut sel, &ctx));
    }
    if let Some(paste) = &fixture.paste {
        got_effects.extend(engine.paste(&paste.text, paste.linewise, &mut buf, &mut sel));
    }

    let got_lines: Vec<String> = buf.text().split('\n').map(str::to_string).collect();
    if got_lines != fixture.expect.lines {
        return Err(format!(
            "lines: got {got_lines:?}, want {:?}",
            fixture.expect.lines
        ));
    }

    let got_mode = mode_name(&sel);
    if got_mode != fixture.expect.mode {
        return Err(format!(
            "mode: got {got_mode:?}, want {:?}",
            fixture.expect.mode
        ));
    }

    let got_sels: Vec<(Pos, Pos)> = sel.iter().map(|s| (s.anchor, s.head)).collect();
    let want_sels: Vec<(Pos, Pos)> = fixture
        .expect
        .selections
        .iter()
        .map(|s| (s.anchor.into(), s.head.into()))
        .collect();
    if got_sels != want_sels {
        return Err(format!("selections: got {got_sels:?}, want {want_sels:?}"));
    }

    if let Some(want_effects) = &fixture.expect.effects {
        let want: Vec<Effect> = want_effects.iter().map(Effect::from).collect();
        if got_effects != want {
            return Err(format!("effects: got {got_effects:?}, want {want:?}"));
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------
// The bidirectional gate, factored out so it has its own unit tests
// independent of any real corpus case — mirrors
// `quadraui-vim/tests/conformance.rs`'s `classify`/`Outcome`.
// ---------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    ExpectedDeviation,
    StaleDeviation,
    Regression(String),
}

fn classify(result: Result<(), String>, is_known_deviation: bool) -> Outcome {
    match (result, is_known_deviation) {
        (Ok(()), false) => Outcome::Pass,
        (Ok(()), true) => Outcome::StaleDeviation,
        (Err(_), true) => Outcome::ExpectedDeviation,
        (Err(reason), false) => Outcome::Regression(reason),
    }
}

// ---------------------------------------------------------------------
// The test.
// ---------------------------------------------------------------------

#[test]
fn vscode_corpus_conformance() {
    let mut problems = Vec::new();
    let mut seen_deviations: std::collections::HashSet<(&str, String)> =
        std::collections::HashSet::new();
    let mut summary = String::new();

    for &(area, toml_src) in AREAS {
        let cases: Vec<Fixture> = match toml::from_str::<CorpusFile>(toml_src) {
            Ok(file) => file.cases,
            Err(e) => {
                problems.push(format!("{area}: failed to parse corpus TOML: {e}"));
                continue;
            }
        };
        let total = cases.len();
        let mut passed = 0usize;
        let mut deviations_here = 0usize;

        for fixture in &cases {
            let label = fixture.label.as_str();
            let result = run_fixture(fixture);
            let is_known_deviation = KNOWN_DEVIATIONS.contains(&(area, label));
            if is_known_deviation {
                seen_deviations.insert((area, label.to_string()));
            }

            match classify(result, is_known_deviation) {
                Outcome::Pass => passed += 1,
                Outcome::StaleDeviation => {
                    problems.push(format!(
                        "{area}: '{label}' is listed in KNOWN_DEVIATIONS but now passes — remove it"
                    ));
                }
                Outcome::ExpectedDeviation => {
                    deviations_here += 1;
                }
                Outcome::Regression(reason) => {
                    problems.push(format!(
                        "{area}: '{label}' failed and is not a known deviation: {reason}"
                    ));
                }
            }
        }

        let _ = writeln!(
            summary,
            "{} {passed}/{total}{}",
            area.to_uppercase(),
            if deviations_here > 0 {
                format!(" ({deviations_here} known deviation(s))")
            } else {
                String::new()
            }
        );
    }
    print!("{summary}");

    for &(area, label) in KNOWN_DEVIATIONS {
        if !seen_deviations.contains(&(area, label.to_string())) {
            problems.push(format!(
                "KNOWN_DEVIATIONS names '{label}' in area '{area}', but it was never run (not found in the corpus)"
            ));
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------
// Unit tests for the bidirectional gate itself, over small synthetic
// fixtures rather than the real corpus.
// ---------------------------------------------------------------------

#[cfg(test)]
mod gate_tests {
    use super::*;

    fn passing_fixture() -> Fixture {
        // `Right` on "ab" from (0,0) lands at (0,1).
        Fixture {
            label: "gate:right moves one char".to_string(),
            lines: vec!["ab".to_string()],
            keys: "<Right>".to_string(),
            setup: String::new(),
            selections: vec![SelectionSpec {
                anchor: PosSpec { line: 0, col: 0 },
                head: PosSpec { line: 0, col: 0 },
            }],
            paste: None,
            expect: Expect {
                lines: vec!["ab".to_string()],
                selections: vec![SelectionSpec {
                    anchor: PosSpec { line: 0, col: 1 },
                    head: PosSpec { line: 0, col: 1 },
                }],
                mode: "insert".to_string(),
                regs: None,
                effects: None,
            },
        }
    }

    fn failing_fixture() -> Fixture {
        // Same as `passing_fixture` but `expect.lines` names a result
        // `Right` never produces, so `run_fixture` always returns `Err`.
        let mut fixture = passing_fixture();
        fixture.label = "gate:deliberately wrong expectation".to_string();
        fixture.expect.lines = vec!["not what Right produces".to_string()];
        fixture
    }

    #[test]
    fn a_correct_fixture_runs_clean() {
        assert_eq!(run_fixture(&passing_fixture()), Ok(()));
    }

    #[test]
    fn a_wrong_expectation_fails() {
        assert!(run_fixture(&failing_fixture()).is_err());
    }

    #[test]
    fn a_fixture_not_listed_as_a_deviation_that_passes_is_a_plain_pass() {
        let result = run_fixture(&passing_fixture());
        assert_eq!(classify(result, false), Outcome::Pass);
    }

    #[test]
    fn a_passing_fixture_listed_as_a_deviation_turns_the_suite_red() {
        let result = run_fixture(&passing_fixture());
        assert_eq!(classify(result, true), Outcome::StaleDeviation);
    }

    #[test]
    fn a_listed_deviation_that_still_fails_does_not_fail_the_suite() {
        let result = run_fixture(&failing_fixture());
        assert_eq!(classify(result, true), Outcome::ExpectedDeviation);
    }

    #[test]
    fn an_unlisted_failure_is_a_regression() {
        let result = run_fixture(&failing_fixture());
        assert!(matches!(classify(result, false), Outcome::Regression(_)));
    }

    #[test]
    fn a_fixture_naming_regs_can_never_run() {
        let mut fixture = passing_fixture();
        fixture.expect.regs = Some(toml::Value::Boolean(true));
        assert!(run_fixture(&fixture).is_err());
    }
}
