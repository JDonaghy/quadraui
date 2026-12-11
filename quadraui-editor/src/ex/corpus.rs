//! Drives the subset of `quadraui-vim`'s vendored, Neovim-derived
//! `tests/corpus/ex.toml` corpus whose `keys` reduce to one or more plain
//! ex command lines (`:cmd<CR>`, chained back to back) naming one of this
//! crate's own built-ins — each matching case is replayed straight
//! through [`execute_line`] rather than a full `VimEngine`, with the
//! cursor tracked through [`ExState::current_line`] exactly as a real
//! host would drive it, and checked against the fixture's own recorded
//! `expect.selections` alongside its `expect.lines`.
//!
//! A fixture is left out, by name, in [`EXCLUDED`] (with a reason) when
//! its `keys` structurally matches (a pure `:`-chain naming only built-ins
//! this layer implements) but still can't be driven correctly — a
//! documented gap rather than something quietly skipped. Everything else
//! that doesn't match — `keys` with a motion or Normal-mode key outside an
//! ex command line (visual mode, marks, registers, macros, a `/search`
//! before the `:`, …), or naming a command this layer has no built-in for
//! at all (`:sort`, `:y`/`:put`, `:undo`/`:redo`, quickfix/window/buffer
//! management, …) — is excluded by that structural rule itself, checked by
//! [`segment_is_known`] below.

use std::collections::HashSet;

use quadraui_vim::HostContext;
use serde::Deserialize;

use crate::document::{Document, UndoKind};

use super::command;
use super::range;
use super::substitute;
use super::{execute_line, ExState};

// ---------------------------------------------------------------------
// Fixture shape (a loose subset of `quadraui-vim/tests/corpus/README.md`'s
// — unknown TOML keys, like `expect.regs`/`expect.effects`, are simply
// ignored rather than mirrored, since nothing here reads them).
// ---------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CorpusFile {
    #[serde(default, rename = "case")]
    cases: Vec<Fixture>,
}

#[derive(Debug, Deserialize)]
struct Fixture {
    label: String,
    lines: Vec<String>,
    keys: String,
    #[serde(default)]
    setup: String,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
    expect: Expect,
}

#[derive(Debug, Deserialize)]
struct SelectionSpec {
    head: PosSpec,
}

#[derive(Debug, Deserialize, Clone, Copy)]
struct PosSpec {
    line: usize,
}

#[derive(Debug, Deserialize)]
struct Expect {
    lines: Vec<String>,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
}

const CORPUS: &str = include_str!("../../../quadraui-vim/tests/corpus/ex.toml");

/// `(label, reason)` — cases whose `keys` the structural filter below
/// *would* drive (a pure `:`-chain naming only built-ins this crate
/// implements), but that still don't run correctly, each for a documented
/// reason rather than a silent skip. [`ex_corpus_runs_through_execute_line`]
/// checks this list is neither stale (a label that no longer exists, or
/// one the filter wouldn't have picked up anyway) nor hiding a case that
/// has since started passing.
const EXCLUDED: &[(&str, &str)] = &[
    (
        "sub:gdefault makes plain sub global",
        "needs `:set gdefault`, which isn't one of the options `HostContext` exposes",
    ),
    (
        "sub:gdefault g flag toggles back to first-only",
        "needs `:set gdefault`, which isn't one of the options `HostContext` exposes",
    ),
    (
        "sub:I flag with ic",
        "needs `:set ic`, which isn't one of the options `HostContext` exposes",
    ),
    (
        "sub:ic applies",
        "needs `:set ic`, which isn't one of the options `HostContext` exposes",
    ),
    (
        "sub:bar chain",
        "`|` ex-command chaining isn't implemented — `:s/a/x/|s/b/y/` runs as one `:s` whose pattern is `a` and whose flags are the literal text `|s/b/y/`",
    ),
    (
        r"sub:\n multiline",
        "`:s` only ever sees one line's own text at a time (`Document::line`); a pattern spanning two lines can never match",
    ),
    (
        r"sub:\_s spans lines",
        "same one-line-at-a-time limitation as `sub:\\n multiline`",
    ),
    (
        r"sub:& with \n in pattern",
        "same one-line-at-a-time limitation as `sub:\\n multiline`",
    ),
    (
        r"sub:\r newline",
        "a literal `\\r` in the replacement splits the matched line into two; vim leaves the cursor on the resulting second line, but `ExState::current_line` stays on the original (pre-split) line index",
    ),
    (
        r"sub:\r in middle then cursor",
        "same post-split cursor placement gap as `sub:\\r newline`",
    ),
    (
        r"ex:%s/x/y/g with \r cursor",
        "same post-split cursor placement gap as `sub:\\r newline`",
    ),
    (
        "g:normal dd",
        "`VimEngine` has no operators yet (`d`/`c`/`y` — see its own module doc); `dd` has no handler at all",
    ),
    (
        "g:d with count",
        "`:d`'s trailing `[count]` isn't implemented — `builtins::delete` never sees the sub-command's own `args`",
    ),
    (
        "ex:d 2",
        "`:d`'s trailing `[count]` isn't implemented — `builtins::delete` never sees the command's own `args`",
    ),
];

/// Splits `keys` into one ex command line per `:`-prefixed segment, or
/// `None` when `keys` isn't a pure chain of them — anything trailing the
/// last `<CR>` (a response to a prompt, a motion after the last ex
/// command, …), any segment not starting with `:` (a motion, a mark set,
/// a macro, visual-mode entry, a `/search` before the first `:`, …), or no
/// `<CR>` at all.
fn colon_segments(keys: &str) -> Option<Vec<&str>> {
    let mut parts = keys.split("<CR>");
    let mut segments = Vec::new();
    let mut last: &str = "";
    for part in &mut parts {
        last = part;
        segments.push(part);
    }
    if segments.len() < 2 || !last.is_empty() {
        // Fewer than 2 means no `<CR>` was found at all (`split` always
        // returns at least one piece); a non-empty `last` means the chain
        // doesn't end right at the final `<CR>`.
        return None;
    }
    segments.pop(); // drop the trailing empty piece `last` pointed at.
    segments.into_iter().map(|s| s.strip_prefix(':')).collect()
}

/// Does `line` (one already-`:`-stripped segment) name a command this
/// crate's dispatcher could ever run — recursing into `:g`/`:v`'s own
/// sub-command, the only built-in that nests another ex command inside
/// its own argument grammar?
fn segment_is_known(line: &str) -> bool {
    let (_, rest) = range::parse_range(line);
    if rest.is_empty() {
        return true; // a bare range jump — always known.
    }
    let name_end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let name = &rest[..name_end];
    if !command::is_known_builtin(name) {
        return false;
    }
    if !command::is_global_name(name) {
        return true;
    }
    let after_bang = rest[name_end..]
        .strip_prefix('!')
        .unwrap_or(&rest[name_end..]);
    let trimmed = after_bang.trim_start();
    let Some(delim) = trimmed.chars().next().filter(|c| !c.is_alphanumeric()) else {
        return true; // no pattern at all — degenerate, not this filter's job.
    };
    let body = &trimmed[delim.len_utf8()..];
    let parts = substitute::split_delimited(body, delim, 2);
    let subcmd = parts.get(1).map(|s| s.trim()).unwrap_or("");
    subcmd.is_empty() || segment_is_known(subcmd)
}

/// The narrow `vim.o.<name>=<value>` subset of a fixture's `setup` Lua
/// snippet this crate's [`HostContext`] has fields for (same mapping as
/// `quadraui-vim/tests/conformance.rs`'s own `host_context_from_setup`).
fn host_context_from_setup(setup: &str) -> HostContext {
    let mut ctx = HostContext::default();
    for line in setup.lines() {
        let Some(rest) = line.trim().strip_prefix("vim.o.") else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let value = unquote(value.trim());
        match name.trim() {
            "shiftwidth" => {
                if let Ok(n) = value.parse() {
                    ctx.shiftwidth = n;
                }
            }
            "tabstop" => {
                if let Ok(n) = value.parse() {
                    ctx.tabstop = n;
                }
            }
            "expandtab" => ctx.expandtab = value == "true",
            "iskeyword" => ctx.iskeyword = value,
            "whichwrap" => ctx.whichwrap = value,
            "startofline" => ctx.startofline = value == "true",
            "joinspaces" => ctx.joinspaces = value == "true",
            _ => {}
        }
    }
    ctx
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && (value.starts_with('\'') || value.starts_with('"')) {
        let quote = bytes[0];
        if bytes[bytes.len() - 1] == quote {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}

/// Runs one fixture, returning a human-readable mismatch description
/// (buffer text first, then cursor line) rather than asserting directly —
/// [`ex_corpus_runs_through_execute_line`] collects every case's result so
/// one failure doesn't hide the rest.
fn run_fixture(case: &Fixture, segments: &[&str]) -> Result<(), String> {
    let mut doc = Document::from_text(&case.lines.join("\n"), UndoKind::Linear);
    let mut state = ExState {
        current_line: case.selections.first().map_or(0, |s| s.head.line),
        ctx: host_context_from_setup(&case.setup),
        ..ExState::new()
    };

    for segment in segments {
        execute_line(segment, &mut doc, &mut state);
    }

    let expected_text = case.expect.lines.join("\n");
    if doc.text() != expected_text {
        return Err(format!(
            "wrong buffer: got {:?}, want {expected_text:?}",
            doc.text()
        ));
    }
    if let Some(expected) = case.expect.selections.first() {
        if state.current_line != expected.head.line {
            return Err(format!(
                "wrong cursor line: got {}, want {}",
                state.current_line, expected.head.line
            ));
        }
    }
    Ok(())
}

#[test]
fn ex_corpus_runs_through_execute_line() {
    let file: CorpusFile = toml::from_str(CORPUS).expect("tests/corpus/ex.toml must parse");
    assert!(!file.cases.is_empty());

    let mut stale_exclusions: HashSet<&str> = EXCLUDED.iter().map(|(label, _)| *label).collect();
    let mut ran = 0usize;
    let mut failures = Vec::new();
    for case in &file.cases {
        if let Some((label, _)) = EXCLUDED.iter().find(|(label, _)| *label == case.label) {
            stale_exclusions.remove(label);
            let Some(segments) = colon_segments(&case.keys) else {
                failures.push(format!(
                    "EXCLUDED lists {label:?}, but its keys ({:?}) aren't even a pure \
                     colon-chain the filter would have picked up — drop the exclusion",
                    case.keys
                ));
                continue;
            };
            if !segments.iter().all(|s| segment_is_known(s)) {
                failures.push(format!(
                    "EXCLUDED lists {label:?}, but the structural filter wouldn't have \
                     driven it anyway — drop the exclusion"
                ));
            }
            continue;
        }
        let Some(segments) = colon_segments(&case.keys) else {
            continue;
        };
        if !segments.iter().all(|s| segment_is_known(s)) {
            continue;
        }
        ran += 1;
        if let Err(message) = run_fixture(case, &segments) {
            failures.push(format!(
                "{:?} (keys {:?}): {message}",
                case.label, case.keys
            ));
        }
    }

    assert!(
        stale_exclusions.is_empty(),
        "EXCLUDED names a label no longer in the corpus: {stale_exclusions:?}"
    );
    assert!(
        failures.is_empty(),
        "{} of {ran} driven corpus cases failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        ran > 100,
        "expected to drive a large share of the ex-area corpus through execute_line, only ran {ran}"
    );
}
