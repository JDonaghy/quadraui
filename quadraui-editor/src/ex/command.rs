//! Splits one ex command line into its range (see [`super::range`]) and
//! command name, then dispatches to a built-in or surfaces it unexecuted.

use quadraui_text::{CommandId, Effect, Pos, RegisterStore};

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
///
/// `:y`, `:d`, `:pu` and `:norm` read and write [`ExState::registers`];
/// a host whose registers live elsewhere (shared with every view through
/// [`crate::Editor::registers_mut`], say) calls
/// [`execute_line_with_registers`] instead.
pub fn execute_line(line: &str, doc: &mut Document, state: &mut ExState) -> Vec<Effect> {
    let mut registers = std::mem::take(&mut state.registers);
    let effects = execute_line_with_registers(line, doc, state, &mut registers);
    state.registers = registers;
    effects
}

/// Like [`execute_line`], but `:y`, `:d`, `:pu` and `:norm` read and
/// write `registers` instead of [`ExState::registers`] — the same store a
/// host hands [`crate::Keymap::handle_key`], so a `:y a` is there for a
/// later `"ap` and a `"ayy` for a later `:pu a`.
pub fn execute_line_with_registers(
    line: &str,
    doc: &mut Document,
    state: &mut ExState,
    registers: &mut dyn RegisterStore,
) -> Vec<Effect> {
    let line = line.strip_prefix(':').unwrap_or(line);
    state.last_command_line = Some(line.to_string());
    doc.begin_undo_group();
    let mut effects = Vec::new();
    for segment in split_chained(line) {
        match execute_inner(&segment, doc, state, registers) {
            Ok(more) => effects.extend(more),
            Err(message) => {
                effects.push(Effect::Message(message));
                break;
            }
        }
    }
    doc.end_undo_group();
    effects
}

/// Splits one full command line (its leading `:` already stripped) into
/// the segments `|` separates (`:h :bar`), each run as its own
/// [`execute_inner`] call by [`execute_line_with_registers`]. `\|` stays
/// literal — the same backslash escape [`substitute::split_delimited`]
/// already respects — and a segment opening one of
/// [`consumes_rest_of_line`]'s commands swallows everything after it
/// unsplit, the same exception real vim makes for those. A line with no
/// top-level `|` at all comes back as the single, unchanged segment it
/// already was before this existed.
fn split_chained(line: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut rest = line.to_string();
    loop {
        let (_, after_range) = range::parse_range(&rest);
        if consumes_rest_of_line(after_range) {
            segments.push(rest);
            break;
        }
        let mut parts = substitute::split_delimited(&rest, '|', 2);
        if parts.len() < 2 {
            segments.push(parts.pop().unwrap_or_default());
            break;
        }
        let remaining = parts.pop().expect("checked len == 2");
        let first = parts.pop().expect("checked len == 2");
        segments.push(first);
        rest = remaining;
    }
    segments
}

/// Whether `rest` (one `|`-chain segment, its own leading range already
/// consumed) opens one of the handful of built-ins that read everything
/// after their own name as a single argument instead of stopping at a
/// `|` (`:h :bar`'s own exception list, narrowed to what this crate
/// implements): `:g`/`:v`, `:norm[al]`, `:sort`.
fn consumes_rest_of_line(rest: &str) -> bool {
    let (name, _, _) = split_command(rest);
    matches!(
        classify(name),
        Some(Verb::Global { .. }) | Some(Verb::Normal) | Some(Verb::Sort)
    )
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
    registers: &mut dyn RegisterStore,
) -> Result<Vec<Effect>, String> {
    let (range, rest) = range::parse_range(line);
    if rest.is_empty() {
        return goto_range(&range, doc, state);
    }
    if let Some(result) = try_shift(rest, &range, doc, state) {
        return result;
    }
    if let Some(result) = try_mark_k(rest, &range, doc, state) {
        return result;
    }
    if let Some(result) = try_ampersand(rest, &range, doc, state) {
        return result;
    }
    let (name, bang, args) = split_command(rest);
    dispatch(name, bang, args, &range, doc, state, registers)
}

/// `:&[&]` (`:h :&`) — not a named command at all (`&` isn't an ASCII
/// letter, so [`split_command`]'s leading-alphabetic name extraction
/// would see an empty name and never reach [`classify`]), checked here
/// the same way [`try_shift`]/[`try_mark_k`] are, before that extraction
/// runs. `None` when `rest` doesn't start with `&` at all, so the caller
/// falls through to the ordinary name-based dispatch.
fn try_ampersand(
    rest: &str,
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Option<Result<Vec<Effect>, String>> {
    let after_first = rest.strip_prefix('&')?;
    let (keep_flags, args) = match after_first.strip_prefix('&') {
        Some(args) => (true, args),
        None => (false, after_first),
    };
    if !state.builtins.contains(BuiltinSet::REPEAT_SUBSTITUTE) {
        let name = if keep_flags { "&&" } else { "&" };
        return Some(Ok(passthrough(name, false, args)));
    }
    Some(substitute::repeat_last(range, args, keep_flags, state, doc))
}

/// `:u[ndo]`/`:red[o]` (`:h :undo`, `:h :redo`) — a plain, one-step
/// [`Document::undo`]/[`Document::redo`], the current branch's own
/// history, the same as a bare `u`/`Ctrl-R` keypress; never
/// [`builtins::earlier_later`]'s own chronological step across a
/// [`crate::document::UndoKind::Tree`] branch.
///
/// [`execute_line_with_registers`] wraps every dispatch in its own undo
/// group — harmless for a command that edits nothing of its own, as
/// [`builtins::earlier_later`]'s own doc comment explains, but
/// [`Document::undo`]/[`Document::redo`] themselves refuse to run while
/// any group is still open. Closing it before navigating and reopening
/// it right after (with no edit landing in between to spuriously commit)
/// keeps that one call balanced against the matching `end_undo_group`.
fn undo_redo(doc: &mut Document, earlier: bool) -> Vec<Effect> {
    doc.end_undo_group();
    let moved = if earlier { doc.undo() } else { doc.redo() };
    doc.begin_undo_group();
    if moved {
        Vec::new()
    } else {
        let message = if earlier {
            "Already at oldest change"
        } else {
            "Already at newest change"
        };
        vec![Effect::Message(message.to_string())]
    }
}

/// `:>`/`:<` — not a named command at all (`:h :>`'s own syntax is the
/// shift character itself, optionally repeated for extra `'shiftwidth'`s:
/// `:>>>` is three), so it can't go through [`split_command`]'s
/// leading-ASCII-letters name extraction the way every other built-in
/// does. Checked here, before that extraction runs; `None` when `rest`
/// doesn't start with `>`/`<` at all, so the caller falls through to the
/// ordinary name-based dispatch.
fn try_shift(
    rest: &str,
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Option<Result<Vec<Effect>, String>> {
    let c = rest.chars().next()?;
    if c != '>' && c != '<' {
        return None;
    }
    let levels = rest.chars().take_while(|&ch| ch == c).count();
    let args = &rest[levels..];
    if !state.builtins.contains(BuiltinSet::SHIFT) {
        let name = c.to_string().repeat(levels);
        return Some(Ok(passthrough(&name, false, args)));
    }
    Some(builtins::shift(range, args, c == '>', levels, state, doc))
}

/// Does `rest` (a command line with its range already consumed) start with
/// [`try_shift`]'s own `>`/`<` run — regardless of whether
/// [`BuiltinSet::SHIFT`] is enabled? `cfg(test)`: `super::corpus`'s
/// fixture filter is this function's only caller.
#[cfg(test)]
pub(super) fn is_shift_prefix(rest: &str) -> bool {
    matches!(rest.chars().next(), Some('>') | Some('<'))
}

/// `:k {a-zA-Z}`/`:k{a-zA-Z}`'s mark name — `:mark`'s other spelling
/// (`:h :k`). Vim accepts the mark name either packed directly against the
/// command letter or separated from it by whitespace, so this can't go
/// through [`split_command`]'s leading-ASCII-letters name extraction the
/// way every other built-in does — that would swallow the mark name into
/// the command name itself (`"kx"` is a two-letter run, not `"k"` plus an
/// argument). `None` when `rest` doesn't start with `k`, optional
/// whitespace, then exactly one more ASCII letter and nothing but
/// whitespace after it. Shared by [`try_mark_k`] (the line instance) and
/// `super::domain::execute_inner` (a host domain, where `:k`/`:mark` are
/// always [`Effect::HostCommand`]), so both spellings reach the host as
/// the same `HostCommand("k", [name])` shape.
pub(super) fn split_k_mark(rest: &str) -> Option<char> {
    let mut chars = rest.chars();
    if chars.next()? != 'k' {
        return None;
    }
    let after_k = chars.as_str().trim_start();
    let mut name_chars = after_k.chars();
    let name = name_chars.next().filter(|c| c.is_ascii_alphabetic())?;
    if !name_chars.as_str().trim().is_empty() {
        return None;
    }
    Some(name)
}

/// Checked before [`split_command`]'s own name extraction runs; `None`
/// when [`split_k_mark`] doesn't recognise `rest`, so the caller falls
/// through to the ordinary name-based dispatch (a bare `:k`, `:keepalt`,
/// …).
fn try_mark_k(
    rest: &str,
    range: &LineRange,
    doc: &mut Document,
    state: &mut ExState,
) -> Option<Result<Vec<Effect>, String>> {
    let name = split_k_mark(rest)?;
    if !state.builtins.contains(BuiltinSet::MARK) {
        return Some(Ok(passthrough("k", false, &name.to_string())));
    }
    Some(builtins::set_mark(range, name, state, doc))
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
pub(super) fn split_command(rest: &str) -> (&str, bool, &str) {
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
    /// `:j`/`:join`.
    Join,
    /// `:sort`.
    Sort,
    /// `:y`/`:yank`.
    Yank,
    /// `:pu`/`:put`.
    Put,
    /// `:ma[rk]` (`:k{x}` is a separate [`try_mark_k`] dispatch, since its
    /// mark name packs directly against the command letter).
    Mark,
    /// `:u[ndo]`.
    Undo,
    /// `:red[o]`.
    Redo,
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
            Verb::Join => BuiltinSet::JOIN,
            Verb::Sort => BuiltinSet::SORT,
            Verb::Yank => BuiltinSet::YANK,
            Verb::Put => BuiltinSet::PUT,
            Verb::Mark => BuiltinSet::MARK,
            Verb::Undo | Verb::Redo => BuiltinSet::UNDO_REDO,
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
    } else if matches_abbrev(name, "join", 1) {
        Some(Verb::Join)
    } else if matches_abbrev(name, "sort", 3) {
        Some(Verb::Sort)
    } else if matches_abbrev(name, "yank", 1) {
        Some(Verb::Yank)
    } else if matches_abbrev(name, "put", 2) {
        Some(Verb::Put)
    } else if matches_abbrev(name, "mark", 2) {
        Some(Verb::Mark)
    } else if matches_abbrev(name, "undo", 1) {
        Some(Verb::Undo)
    } else if matches_abbrev(name, "redo", 3) {
        Some(Verb::Redo)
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
    registers: &mut dyn RegisterStore,
) -> Result<Vec<Effect>, String> {
    match enabled_verb(name, state.builtins) {
        Some(Verb::Substitute) => substitute::substitute(range, args, bang, state, doc),
        Some(Verb::Global { vglobal }) => {
            builtins::global(range, args, bang || vglobal, state, doc, registers)
        }
        Some(Verb::NoHlSearch) => Ok(builtins::noh()),
        Some(Verb::Set) => Ok(builtins::set_option(&mut state.ctx, args)),
        Some(Verb::Delete) => builtins::delete(range, args, state, doc, registers),
        Some(Verb::Move) => builtins::move_lines(range, args, state, doc),
        Some(Verb::Copy) => builtins::copy(range, args, state, doc),
        Some(Verb::Normal) => builtins::normal(range, args, bang, state, doc, registers),
        Some(Verb::Earlier) => builtins::earlier_later(doc, args, true),
        Some(Verb::Later) => builtins::earlier_later(doc, args, false),
        Some(Verb::Map) => state.mappings.map_command(args),
        Some(Verb::Unmap) => state.mappings.unmap_command(args),
        Some(Verb::Keymaps) => Ok(vec![Effect::host_command(
            CommandId::from_static(crate::keymap::mapping::KEYMAPS_EDIT_COMMAND),
            Vec::new(),
        )]),
        Some(Verb::Join) => builtins::join(range, args, bang, state, doc),
        Some(Verb::Sort) => builtins::sort(range, args, bang, state, doc),
        Some(Verb::Yank) => builtins::yank(range, args, state, doc, registers),
        Some(Verb::Put) => builtins::put(range, args, bang, state, doc, registers),
        Some(Verb::Mark) => builtins::mark(range, args, state, doc),
        Some(Verb::Undo) => Ok(undo_redo(doc, true)),
        Some(Verb::Redo) => Ok(undo_redo(doc, false)),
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
    vec![Effect::host_command(name, args)]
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

    #[test]
    fn a_leading_shift_character_is_not_an_alphabetic_command_name() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line(">>", &mut doc, &mut state);
        assert_eq!(doc.text(), "\t\ta"); // two levels at the default shiftwidth (8, noexpandtab).
    }

    #[test]
    fn disabling_shift_falls_through_to_the_host_with_the_repeated_character_as_the_name() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::SHIFT),
            ..ExState::new()
        };
        let effects = execute_line(">>", &mut doc, &mut state);
        assert_eq!(doc.text(), "a", ">> should not have run");
        assert_eq!(
            effects,
            vec![Effect::HostCommand(">>".to_string(), Vec::new())]
        );
    }

    #[test]
    fn disabling_join_falls_through_to_the_host() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::JOIN),
            ..ExState::new()
        };
        let effects = execute_line("join", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb", "join should not have run");
        assert_eq!(
            effects,
            vec![Effect::HostCommand("join".to_string(), Vec::new())]
        );
    }

    #[test]
    fn disabling_sort_falls_through_to_the_host() {
        let mut doc = Document::from_text("b\na", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::SORT),
            ..ExState::new()
        };
        let effects = execute_line("sort", &mut doc, &mut state);
        assert_eq!(doc.text(), "b\na", "sort should not have run");
        assert_eq!(
            effects,
            vec![Effect::HostCommand("sort".to_string(), Vec::new())]
        );
    }

    #[test]
    fn piped_commands_run_as_separate_ex_commands() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/a/x/|s/b/y/", &mut doc, &mut state);
        assert_eq!(doc.text(), "x y");
    }

    #[test]
    fn an_escaped_bar_inside_a_pattern_is_not_a_chain_separator() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line(r"s/a\|b/x/g", &mut doc, &mut state);
        assert_eq!(doc.text(), "x x");
    }

    #[test]
    fn a_command_that_reads_the_rest_of_the_line_is_never_split_on_bar() {
        // If this were split at the `|`, `:normal! dw` would run on its
        // own and the trailing `x` would surface as an unknown `x` ex
        // command instead of replaying as part of the same keystroke run.
        let mut doc = Document::from_text("foo bar", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("normal! dw|x", &mut doc, &mut state);
        assert_eq!(doc.text(), "ar");
    }

    #[test]
    fn a_chained_line_still_commits_as_one_undo_step() {
        let mut doc = Document::from_text("a b", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/a/x/|s/b/y/", &mut doc, &mut state);
        assert_eq!(doc.text(), "x y");
        assert!(doc.undo());
        assert_eq!(doc.text(), "a b");
        assert!(!doc.undo(), "there should be nothing left to undo");
    }

    #[test]
    fn a_failing_chained_command_stops_the_rest_of_the_line() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        // `1,2m1` errors (E134, an invalid move destination); the `d`
        // after it must never run.
        let effects = execute_line("1,2m1|d", &mut doc, &mut state);
        assert!(matches!(effects.as_slice(), [Effect::Message(m)] if m.contains("E134")));
        assert_eq!(doc.text(), "a\nb\nc");
    }

    #[test]
    fn every_command_line_is_remembered_for_a_later_at_colon_replay() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("d", &mut doc, &mut state);
        assert_eq!(state.last_command_line.as_deref(), Some("d"));
        // Recorded even when the leading `:` was there to strip, and even
        // for a line that errors or merely surfaces as a host command.
        execute_line(":wq", &mut doc, &mut state);
        assert_eq!(state.last_command_line.as_deref(), Some("wq"));
    }

    #[test]
    fn undo_and_redo_wire_onto_the_documents_own_history() {
        let mut doc = Document::from_text("ab", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/ab/cd/", &mut doc, &mut state);
        assert_eq!(doc.text(), "cd");
        execute_line("undo", &mut doc, &mut state);
        assert_eq!(doc.text(), "ab");
        execute_line("redo", &mut doc, &mut state);
        assert_eq!(doc.text(), "cd");
    }

    #[test]
    fn undo_past_the_oldest_change_reports_a_message_and_stops() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("undo", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Message("Already at oldest change".to_string())]
        );
    }

    #[test]
    fn disabling_undo_redo_falls_through_to_the_host() {
        let mut doc = Document::from_text("ab", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::UNDO_REDO),
            ..ExState::new()
        };
        execute_line("s/ab/cd/", &mut doc, &mut state);
        let effects = execute_line("undo", &mut doc, &mut state);
        assert_eq!(doc.text(), "cd", "undo should not have run");
        assert_eq!(
            effects,
            vec![Effect::HostCommand("undo".to_string(), Vec::new())]
        );
    }

    #[test]
    fn ampersand_repeats_the_last_substitute() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/a/b/g", &mut doc, &mut state);
        assert_eq!(doc.text(), "b b\na a");
        state.current_line = 1;
        // `&` drops the previous call's own `g` flag, so only the first
        // `a` on the current line changes.
        execute_line("&", &mut doc, &mut state);
        assert_eq!(doc.text(), "b b\nb a");
    }

    #[test]
    fn double_ampersand_keeps_the_last_substitutes_own_flags() {
        let mut doc = Document::from_text("a a\na a", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/a/b/g", &mut doc, &mut state);
        state.current_line = 1;
        execute_line("&&", &mut doc, &mut state);
        assert_eq!(doc.text(), "b b\nb b");
    }

    #[test]
    fn disabling_repeat_substitute_falls_through_to_the_host_for_both_spellings() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::REPEAT_SUBSTITUTE),
            ..ExState::new()
        };
        execute_line("s/a/b/", &mut doc, &mut state);
        assert_eq!(
            execute_line("&", &mut doc, &mut state),
            vec![Effect::HostCommand("&".to_string(), Vec::new())]
        );
        assert_eq!(
            execute_line("&&", &mut doc, &mut state),
            vec![Effect::HostCommand("&&".to_string(), Vec::new())]
        );
        assert_eq!(doc.text(), "b", "& / && should not have run");
    }
}
