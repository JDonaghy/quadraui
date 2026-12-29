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
    // `:k{x}` glues its mark name directly onto `k` with no separator at
    // all, even when `x` is itself a letter (`:ka` sets mark `a`) — the
    // one builtin whose name a generic "leading ASCII letters" scan in
    // `split_command` could never isolate correctly, so it's parsed here
    // instead, before that scan ever runs.
    if state.builtins.contains(BuiltinSet::UNDO_MARK) {
        if let Some((mark, after)) = rest.strip_prefix('k').and_then(|r| {
            let mut chars = r.chars();
            let mark = chars.next()?;
            Some((mark, chars.as_str()))
        }) {
            let _ = after; // `:k{x}` takes no further arguments.
            return builtins::set_mark(mark, &range, state, doc);
        }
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
/// the command's name, whether a `!` directly follows, and everything
/// after that — unparsed, since each built-in's own argument grammar
/// differs (`:s`'s delimiter, `:set`'s space-separated tokens, `:norm`'s
/// raw keys, …).
///
/// A name is either a leading run of ASCII letters (every ordinary
/// command), or — since none of those ever start with one of these
/// symbols — a leading run of just `>` (`:>`, doubled `:>>` for two
/// shift levels, `:2>` for a count), just `<` (`:<`/`:<<`), or just `&`
/// (`:&`, doubled `:&&` to also keep the previous `:s`'s flags).
pub(super) fn split_command(rest: &str) -> (&str, bool, &str) {
    let end = match rest.chars().next() {
        Some(c @ ('>' | '<' | '&')) => rest.find(|x: char| x != c).unwrap_or(rest.len()),
        _ => rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len()),
    };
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
    matches!(classify(name), Some(Verb::Global { .. }))
}

/// Does `name` name one of this crate's ex built-ins at all — regardless
/// of whether [`ExState::builtins`] currently has it turned on? Used by
/// `super::corpus`'s fixture filter to decide whether a corpus case's
/// command is one this layer can ever execute. `cfg(test)`: `super::corpus`
/// is this function's only caller.
#[cfg(test)]
pub(super) fn is_known_builtin(name: &str) -> bool {
    classify(name).is_some()
}

/// One built-in verb, as named on a command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verb {
    Substitute,
    /// `:g` (`vglobal: false`) or `:v` (`vglobal: true`).
    Global {
        vglobal: bool,
    },
    NoHlSearch,
    Set,
    Delete,
    Move,
    Copy,
    Normal,
    Earlier,
    Later,
    /// `:map`.
    Map,
    /// `:unmap`.
    Unmap,
    /// `:Keymaps`.
    Keymaps,
    /// `:y`/`:yank`.
    Yank,
    /// `:pu`/`:put`.
    Put,
    /// `:j`/`:join`.
    Join,
    /// `:>`/`:>>`/… (`levels` is how many `>`s) or `:<`/`:<<`/….
    Shift {
        right: bool,
        levels: usize,
    },
    /// `:&` (`keep_flags: false`) or `:&&` (`keep_flags: true`).
    RepeatSubstitute {
        keep_flags: bool,
    },
    /// `:sort`.
    Sort,
    /// `:undo`.
    Undo,
    /// `:redo`.
    Redo,
    /// `:ma[rk]` (`:k{x}` is parsed before `classify` ever runs — see
    /// [`execute_inner`] — so it never reaches here).
    Mark,
}

impl Verb {
    /// The [`BuiltinSet`] flag that turns this verb on.
    pub(super) fn flag(self) -> BuiltinSet {
        match self {
            Verb::Substitute => BuiltinSet::SUBSTITUTE,
            Verb::Global { .. } => BuiltinSet::GLOBAL,
            Verb::NoHlSearch => BuiltinSet::NOHLSEARCH,
            Verb::Set => BuiltinSet::SET,
            Verb::Delete => BuiltinSet::DELETE,
            Verb::Move => BuiltinSet::MOVE,
            Verb::Copy => BuiltinSet::COPY,
            Verb::Normal => BuiltinSet::NORMAL,
            Verb::Earlier | Verb::Later => BuiltinSet::UNDO_NAV,
            Verb::Map | Verb::Unmap | Verb::Keymaps => BuiltinSet::MAP,
            Verb::Yank => BuiltinSet::YANK,
            Verb::Put => BuiltinSet::PUT,
            Verb::Join => BuiltinSet::JOIN,
            Verb::Shift { .. } | Verb::RepeatSubstitute { .. } => BuiltinSet::SHIFT,
            Verb::Sort => BuiltinSet::SORT,
            Verb::Undo | Verb::Redo | Verb::Mark => BuiltinSet::UNDO_MARK,
        }
    }
}

/// Which built-in `name` spells under vim's abbreviation rules, if any —
/// regardless of whether it is enabled.
pub(super) fn classify(name: &str) -> Option<Verb> {
    if matches_abbrev(name, "substitute", 1) {
        Some(Verb::Substitute)
    } else if matches_abbrev(name, "global", 1) {
        Some(Verb::Global { vglobal: false })
    } else if matches_abbrev(name, "vglobal", 1) {
        Some(Verb::Global { vglobal: true })
    } else if matches_abbrev(name, "nohlsearch", 3) {
        Some(Verb::NoHlSearch)
    } else if matches_abbrev(name, "set", 2) {
        Some(Verb::Set)
    } else if matches_abbrev(name, "delete", 1) {
        Some(Verb::Delete)
    } else if matches_abbrev(name, "move", 1) {
        Some(Verb::Move)
    } else if matches_abbrev(name, "copy", 2) || name == "t" {
        Some(Verb::Copy)
    } else if matches_abbrev(name, "normal", 4) {
        Some(Verb::Normal)
    } else if name == "earlier" {
        Some(Verb::Earlier)
    } else if name == "later" {
        Some(Verb::Later)
    } else if name == "map" {
        Some(Verb::Map)
    } else if name == "unmap" {
        Some(Verb::Unmap)
    } else if name == "Keymaps" {
        Some(Verb::Keymaps)
    } else if matches_abbrev(name, "yank", 1) {
        Some(Verb::Yank)
    } else if matches_abbrev(name, "put", 2) {
        Some(Verb::Put)
    } else if matches_abbrev(name, "join", 1) {
        Some(Verb::Join)
    } else if !name.is_empty() && name.chars().all(|c| c == '>') {
        Some(Verb::Shift {
            right: true,
            levels: name.len(),
        })
    } else if !name.is_empty() && name.chars().all(|c| c == '<') {
        Some(Verb::Shift {
            right: false,
            levels: name.len(),
        })
    } else if name == "&" {
        Some(Verb::RepeatSubstitute { keep_flags: false })
    } else if !name.is_empty() && name.chars().all(|c| c == '&') {
        Some(Verb::RepeatSubstitute { keep_flags: true })
    } else if matches_abbrev(name, "sort", 3) {
        Some(Verb::Sort)
    } else if name == "undo" {
        Some(Verb::Undo)
    } else if name == "redo" {
        Some(Verb::Redo)
    } else if matches_abbrev(name, "mark", 2) {
        Some(Verb::Mark)
    } else {
        None
    }
}

/// [`classify`], narrowed to the verbs `builtins` has turned on — a
/// disabled verb is `None`, so it falls through to the host like any
/// unrecognised command.
pub(super) fn enabled_verb(name: &str, builtins: BuiltinSet) -> Option<Verb> {
    classify(name).filter(|verb| builtins.contains(verb.flag()))
}

pub(super) fn dispatch(
    name: &str,
    bang: bool,
    args: &str,
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Result<Vec<Effect>, String> {
    match enabled_verb(name, state.builtins) {
        Some(Verb::Substitute) => substitute::substitute(range, args, bang, state, doc),
        Some(Verb::Global { vglobal }) => {
            builtins::global(range, args, bang || vglobal, state, doc)
        }
        Some(Verb::NoHlSearch) => Ok(builtins::noh()),
        Some(Verb::Set) => Ok(builtins::set_option(&mut state.ctx, args)),
        Some(Verb::Delete) => builtins::delete(range, args, state, doc),
        Some(Verb::Move) => builtins::move_lines(range, args, state, doc),
        Some(Verb::Copy) => builtins::copy(range, args, state, doc),
        Some(Verb::Normal) => builtins::normal(range, args, bang, state, doc),
        Some(Verb::Earlier) => builtins::earlier_later(doc, args, true),
        Some(Verb::Later) => builtins::earlier_later(doc, args, false),
        Some(Verb::Map) => state.mappings.map_command(args),
        Some(Verb::Unmap) => state.mappings.unmap_command(args),
        Some(Verb::Keymaps) => Ok(vec![Effect::HostCommand(
            crate::keymap::mapping::KEYMAPS_EDIT_COMMAND.to_string(),
            Vec::new(),
        )]),
        Some(Verb::Yank) => builtins::yank(range, args, state, doc),
        Some(Verb::Put) => builtins::put(range, args, bang, state, doc),
        Some(Verb::Join) => builtins::join(range, args, bang, state, doc),
        Some(Verb::Shift { right, levels }) => {
            builtins::shift(range, args, right, levels, state, doc)
        }
        Some(Verb::RepeatSubstitute { keep_flags }) => {
            let args = if keep_flags {
                format!("&{args}")
            } else {
                args.to_string()
            };
            substitute::substitute(range, &args, bang, state, doc)
        }
        Some(Verb::Sort) => builtins::sort(range, args, bang, state, doc),
        Some(Verb::Undo) => builtins::undo_redo(doc, state, true),
        Some(Verb::Redo) => builtins::undo_redo(doc, state, false),
        Some(Verb::Mark) => builtins::set_mark_command(range, args, state, doc),
        None => Ok(passthrough(name, bang, args)),
    }
}

/// A command this layer has no built-in meaning for — `:w`, `:wq`, `:e
/// foo`, a plugin command — surfaced verbatim as
/// [`Effect::HostCommand`] for [`crate::EditorHost::unknown_command`].
/// `args` is split on whitespace into positional arguments; a built-in
/// with its own argument grammar (`:s`'s delimiter syntax, say) is
/// matched before this fallback ever sees it.
pub(super) fn passthrough(name: &str, bang: bool, args: &str) -> Vec<Effect> {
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
