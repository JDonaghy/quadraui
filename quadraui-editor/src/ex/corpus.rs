//! A representative, hand-translated subset of vimcode's `tests/corpus/
//! ex.toml` corpus (`sub:*`, `g:*`, `ex:*` labels) — rows mined from
//! Neovim's own test suite and checked against it, covering exactly the
//! `:s`, `:g`/`:v`, `:m`, `:t`/`:co`, `:d` and `:norm` built-ins this
//! module implements.
//!
//! Each corpus case also pins a resulting cursor position; this crate's
//! `Document` has no selections of its own (that's `crate::View`'s job,
//! one layer up, which this module doesn't touch), so these translations
//! check the resulting text only — the part a bare [`Document`] can
//! verify.

use crate::document::{Document, UndoKind};

use super::{execute_line, ExState};

/// Runs each of `commands` in turn (already stripped of ex syntax's
/// leading `:` and trailing `<CR>`) against a document seeded with
/// `lines`, starting with the cursor at `cursor_line`, returning the
/// resulting text.
fn run(lines: &[&str], cursor_line: usize, commands: &[&str]) -> String {
    let mut doc = Document::from_text(&lines.join("\n"), UndoKind::Linear);
    let mut state = ExState {
        current_line: cursor_line,
        ..ExState::new()
    };
    for command in commands {
        execute_line(command, &mut doc, &mut state);
    }
    doc.text()
}

/// `sub:basic`
#[test]
fn sub_basic() {
    assert_eq!(run(&["a a"], 0, &["s/a/b/"]), "b a");
}

/// `sub:g`
#[test]
fn sub_g() {
    assert_eq!(run(&["a a"], 0, &["s/a/b/g"]), "b b");
}

/// `sub:%`
#[test]
fn sub_percent() {
    assert_eq!(run(&["a", "a", "a"], 0, &["%s/a/b/"]), "b\nb\nb");
}

/// `sub:2,3`
#[test]
fn sub_range() {
    assert_eq!(run(&["a", "a", "a", "a"], 0, &["2,3s/a/b/"]), "a\nb\nb\na");
}

/// `sub:.,+1`
#[test]
fn sub_dot_plus_offset() {
    assert_eq!(run(&["a", "a", "a", "a"], 1, &[".,+1s/a/b/"]), "a\nb\nb\na");
}

/// `sub:backrefs`
#[test]
fn sub_backrefs() {
    assert_eq!(run(&["ab"], 0, &[r"s/\(a\)\(b\)/\2\1/"]), "ba");
}

/// `sub:i flag`
#[test]
fn sub_i_flag() {
    assert_eq!(run(&["A a"], 0, &["s/a/b/gi"]), "b b");
}

/// `g:d`
#[test]
fn global_delete() {
    assert_eq!(run(&["a", "b", "a", "c"], 0, &["g/a/d"]), "b\nc");
}

/// `g:s`
#[test]
fn global_substitute() {
    assert_eq!(
        run(&["a x", "b x", "a x"], 0, &["g/a/s/x/y/"]),
        "a y\nb x\na y"
    );
}

/// `g:!` — `:g!` is `:v`'s own spelling of the same inversion.
#[test]
fn global_bang_inverts() {
    assert_eq!(run(&["a", "b", "a", "c"], 0, &["g!/a/d"]), "a\na");
}

/// `g:v`
#[test]
fn vglobal_deletes_non_matching_lines() {
    assert_eq!(run(&["a", "b", "a", "c"], 0, &["v/a/d"]), "a\na");
}

/// `g:normal`
#[test]
fn global_normal() {
    assert_eq!(run(&["a", "b", "a"], 0, &["g/a/normal Ax"]), "ax\nb\nax");
}

/// `g:m0 reverse` — every line matches `^`, and each is in turn moved to
/// the very top, reversing the file.
#[test]
fn global_move_to_top_reverses_the_file() {
    assert_eq!(run(&["1", "2", "3"], 0, &["g/^/m0"]), "3\n2\n1");
}

/// `ex:t.`
#[test]
fn copy_dot() {
    assert_eq!(run(&["a", "b"], 0, &["t."]), "a\na\nb");
}

/// `ex:t0`
#[test]
fn copy_to_top() {
    assert_eq!(run(&["a", "b"], 1, &["t0"]), "b\na\nb");
}

/// `ex:t$`
#[test]
fn copy_to_end() {
    assert_eq!(run(&["a", "b"], 0, &["t$"]), "a\nb\na");
}

/// `ex:2t0`
#[test]
fn copy_numbered_line_to_top() {
    assert_eq!(run(&["a", "b", "c"], 0, &["2t0"]), "b\na\nb\nc");
}

/// `ex:1co$` — `:co` is `:t`'s own full spelling.
#[test]
fn copy_abbreviation() {
    assert_eq!(run(&["a", "b"], 0, &["1co$"]), "a\nb\na");
}

/// `ex:m0`
#[test]
fn move_to_top() {
    assert_eq!(run(&["a", "b", "c"], 2, &["m0"]), "c\na\nb");
}

/// `ex:m$`
#[test]
fn move_to_end() {
    assert_eq!(run(&["a", "b", "c"], 0, &["m$"]), "b\nc\na");
}

/// `ex:m+1`
#[test]
fn move_by_relative_offset_forward() {
    assert_eq!(run(&["a", "b", "c"], 0, &["m+1"]), "b\na\nc");
}

/// `ex:m-2`
#[test]
fn move_by_relative_offset_backward() {
    assert_eq!(run(&["a", "b", "c"], 2, &["m-2"]), "a\nc\nb");
}

/// `ex:2,3m0`
#[test]
fn move_range_to_top() {
    assert_eq!(run(&["a", "b", "c", "d"], 0, &["2,3m0"]), "b\nc\na\nd");
}

/// `ex:2,3m$`
#[test]
fn move_range_to_end() {
    assert_eq!(run(&["a", "b", "c", "d"], 0, &["2,3m$"]), "a\nd\nb\nc");
}

/// `ex:1,2t$`
#[test]
fn copy_range_to_end() {
    assert_eq!(run(&["a", "b", "c"], 0, &["1,2t$"]), "a\nb\nc\na\nb");
}

/// `ex:d`
#[test]
fn delete_current_line() {
    assert_eq!(run(&["a", "b", "c"], 1, &["d"]), "a\nc");
}

/// `ex:2d`
#[test]
fn delete_numbered_line() {
    assert_eq!(run(&["a", "b", "c"], 0, &["2d"]), "a\nc");
}

/// `ex:2,3d`
#[test]
fn delete_range() {
    assert_eq!(run(&["a", "b", "c"], 0, &["2,3d"]), "a");
}
