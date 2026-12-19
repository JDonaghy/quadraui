//! Splits one ex command line into its range (see [`super::range`]) and
//! command name, then dispatches to a built-in or surfaces it unexecuted.

use quadraui_text::{Effect, Pos};

use crate::document::Document;

use super::builtins;
use super::range::{self, LineRange};
use super::substitute;
use super::{BuiltinSet, ExState};

/// Parses and runs one ex command line (its leading `:`, if any, is
/// optional and stripped) against `doc`, mutating `state` with whatever
/// it needs to remember for the next call (the cursor line a bare range
/// jumped to, `:s`'s last pattern, …).
///
/// A built-in's own error (an out-of-range `:m` destination, an invalid
/// pattern, …) comes back as a single [`Effect::Message`] rather than
/// panicking or silently doing nothing.
///
/// Every edit this one call makes — `:s`'s per-line delete-then-insert,
/// `:g`'s whole run of sub-commands, `:m`'s delete-then-reinsert — commits
/// as a single undo step: vim's own `u` undoes one whole ex command, never
/// half of one. [`builtins::normal`] and `:g` each open their own nested
/// group too, which only extends this one rather than splitting it.
pub fn execute_line(line: &str, doc: &mut Document, state: &mut ExState) -> Vec<Effect> {
    let line = line.strip_prefix(':').unwrap_or(line);
    doc.begin_undo_group();
    let result = execute_inner(line, doc, state);
    doc.end_undo_group();
    match result {
        Ok(effects) => effects,
        Err(message) => vec![Effect::Message(message)],
    }
}

/// [`execute_line`]'s fallible core, also called by `:g`/`:v` to run
/// their sub-command against one matched line — reused rather than going
/// back through [`execute_line`] itself so a sub-command's own error
/// propagates as `Err` instead of being swallowed into a `Message` that
/// `:g`/`:v`'s own caller would never see.
pub(super) fn execute_inner(
    line: &str,
    doc: &mut Document,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    let (range, rest) = range::parse_range(line);
    if rest.is_empty() {
        return goto_range(&range, doc, state);
    }
    let (name, bang, args) = split_command(rest);
    dispatch(name, bang, args, &range, doc, state)
}

/// A bare range with no command (`:5`, `:.+3`, `:'<,'>`) moves the cursor
/// to its last line — [`Effect::Jump`] with `file: None`, the same shape
/// vim's own marks/jumplist addresses use for "stay in this document".
///
/// A no-op (not a host command — there's no command name left to hand
/// one) when [`BuiltinSet::GOTO_LINE`] is turned off in `state.builtins`.
fn goto_range(
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    if matches!(range, LineRange::Default) || !state.builtins.contains(BuiltinSet::GOTO_LINE) {
        return Ok(Vec::new());
    }
    let (_, end) =
        range::resolve_range(range, (state.current_line, state.current_line), state, doc)?;
    state.current_line = end;
    Ok(vec![Effect::Jump {
        file: None,
        pos: Pos::new(end, 0),
    }])
}

/// Splits `rest` (the command line with its range already consumed) into
/// the command's name (its leading ASCII letters), whether a `!` directly
/// follows, and everything after that — unparsed, since each built-in's
/// own argument grammar differs (`:s`'s delimiter, `:set`'s
/// space-separated tokens, `:norm`'s raw keys, …).
fn split_command(rest: &str) -> (&str, bool, &str) {
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let name = &rest[..end];
    let after = &rest[end..];
    match after.strip_prefix('!') {
        Some(args) => (name, true, args),
        None => (name, false, after),
    }
}

/// Does `name` name the same command as `full` under vim's own
/// shortest-unambiguous-abbreviation rule (`:h :command`), down to
/// `min_len` characters?
fn matches_abbrev(name: &str, full: &str, min_len: usize) -> bool {
    name.len() >= min_len && !name.is_empty() && full.starts_with(name)
}

/// Does `name` spell `:g[lobal]` or `:v[global]` under the same
/// abbreviation rule? Shared with [`is_known_builtin`] since `:g`/`:v`'s
/// own sub-command needs the same recursive classification `super::corpus`
/// gives the outer command. `cfg(test)`: `super::corpus` is this function's
/// only caller.
#[cfg(test)]
pub(super) fn is_global_name(name: &str) -> bool {
    matches_abbrev(name, "global", 1) || matches_abbrev(name, "vglobal", 1)
}

/// Does `name` name one of this crate's ex built-ins at all — regardless
/// of whether [`ExState::builtins`] currently has it turned on? Used by
/// `super::corpus`'s fixture filter to decide whether a corpus case's
/// command is one this layer can ever execute. `cfg(test)`: `super::corpus`
/// is this function's only caller.
#[cfg(test)]
pub(super) fn is_known_builtin(name: &str) -> bool {
    matches_abbrev(name, "substitute", 1)
        || is_global_name(name)
        || matches_abbrev(name, "nohlsearch", 3)
        || matches_abbrev(name, "set", 2)
        || matches_abbrev(name, "delete", 1)
        || matches_abbrev(name, "move", 1)
        || matches_abbrev(name, "copy", 2)
        || name == "t"
        || matches_abbrev(name, "normal", 4)
        || name == "earlier"
        || name == "later"
}

pub(super) fn dispatch(
    name: &str,
    bang: bool,
    args: &str,
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    if matches_abbrev(name, "substitute", 1) && state.builtins.contains(BuiltinSet::SUBSTITUTE) {
        substitute::substitute(range, args, bang, state, doc)
    } else if matches_abbrev(name, "global", 1) && state.builtins.contains(BuiltinSet::GLOBAL) {
        builtins::global(range, args, bang, state, doc)
    } else if matches_abbrev(name, "vglobal", 1) && state.builtins.contains(BuiltinSet::GLOBAL) {
        builtins::global(range, args, true, state, doc)
    } else if matches_abbrev(name, "nohlsearch", 3)
        && state.builtins.contains(BuiltinSet::NOHLSEARCH)
    {
        Ok(builtins::noh())
    } else if matches_abbrev(name, "set", 2) && state.builtins.contains(BuiltinSet::SET) {
        Ok(builtins::set_option(&mut state.ctx, args))
    } else if matches_abbrev(name, "delete", 1) && state.builtins.contains(BuiltinSet::DELETE) {
        builtins::delete(range, state, doc)
    } else if matches_abbrev(name, "move", 1) && state.builtins.contains(BuiltinSet::MOVE) {
        builtins::move_lines(range, args, state, doc)
    } else if (matches_abbrev(name, "copy", 2) || name == "t")
        && state.builtins.contains(BuiltinSet::COPY)
    {
        builtins::copy(range, args, state, doc)
    } else if matches_abbrev(name, "normal", 4) && state.builtins.contains(BuiltinSet::NORMAL) {
        builtins::normal(range, args, bang, state, doc)
    } else if name == "earlier" && state.builtins.contains(BuiltinSet::UNDO_NAV) {
        builtins::earlier_later(doc, args, true)
    } else if name == "later" && state.builtins.contains(BuiltinSet::UNDO_NAV) {
        builtins::earlier_later(doc, args, false)
    } else {
        Ok(passthrough(name, bang, args))
    }
}

/// A command this layer has no built-in meaning for — `:w`, `:wq`, `:e
/// foo`, a plugin command — surfaced verbatim as
/// [`Effect::HostCommand`] for [`crate::EditorHost::unknown_command`].
/// `args` is split on whitespace into positional arguments; a built-in
/// with its own argument grammar (`:s`'s delimiter syntax, say) is
/// matched before this fallback ever sees it.
fn passthrough(name: &str, bang: bool, args: &str) -> Vec<Effect> {
    let name = if bang {
        format!("{name}!")
    } else {
        name.to_string()
    };
    let args = args.split_whitespace().map(str::to_string).collect();
    vec![Effect::HostCommand(name, args)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;

    #[test]
    fn write_quit_and_edit_pass_through_as_host_commands() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut state = ExState::new();

        assert_eq!(
            execute_line("w", &mut doc, &mut state),
            vec![Effect::HostCommand("w".to_string(), Vec::new())]
        );
        assert_eq!(
            execute_line("wq", &mut doc, &mut state),
            vec![Effect::HostCommand("wq".to_string(), Vec::new())]
        );
        assert_eq!(
            execute_line("e foo.txt", &mut doc, &mut state),
            vec![Effect::HostCommand(
                "e".to_string(),
                vec!["foo.txt".to_string()]
            )]
        );
    }

    #[test]
    fn a_bang_is_appended_to_a_passed_through_command_name() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut state = ExState::new();
        assert_eq!(
            execute_line("q!", &mut doc, &mut state),
            vec![Effect::HostCommand("q!".to_string(), Vec::new())]
        );
    }

    #[test]
    fn abbreviations_resolve_to_the_same_built_in() {
        let mut doc = Document::from_text("foo", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("su/foo/bar/", &mut doc, &mut state);
        assert_eq!(doc.text(), "bar");
    }

    #[test]
    fn an_empty_line_is_a_no_op() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut state = ExState::new();
        assert_eq!(execute_line("", &mut doc, &mut state), Vec::new());
        assert_eq!(doc.text(), "hi");
    }

    #[test]
    fn a_builtins_error_becomes_a_message_effect() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("1,2m1", &mut doc, &mut state);
        assert!(matches!(effects.as_slice(), [Effect::Message(m)] if m.contains("E134")));
    }
}
