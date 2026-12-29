//! A minimal ex (`:`) command layer: range parsing plus a small built-in
//! verb set, so an app embedding this crate gets a usable `:` command line
//! without writing an ex interpreter of its own.
//!
//! [`execute_line`] is the entry point: hand it one command line (with or
//! without its leading `:`) and the [`crate::Document`] it targets, and it
//! parses the line's range (`%`, `.`, `$`, `'<,'>`, `/pat/`, `n,m`, `+`/`-`
//! offsets — see [`range`]), dispatches to a built-in if the command name
//! matches one, and otherwise surfaces it unexecuted as
//! [`quadraui_text::Effect::HostCommand`] for the embedding app's own
//! [`crate::EditorHost`] to interpret (`:w`, `:wq`, `:e foo`, any plugin
//! command).
//!
//! Built-ins: `:s` (via `quadraui-vim`'s `vim_regex`, including a
//! `|`-chained follow-up command — `:s/a/x/|s/b/y/`), `:g`/`:v`, `:noh`,
//! `:set` (the options [`quadraui_vim::HostContext`] exposes, plus
//! `keymap`, which surfaces as a [`crate::keymap::KeymapCommand`] id in an
//! [`quadraui_text::Effect::HostCommand`] for the host to apply), a bare
//! `:<n>` (jump to line `n`), `:d`, `:y`, `:pu[t]`, `:m`, `:t`/`:co`,
//! `:j[oin]`, `:>`/`:<` (and their doubled/tripled forms), `:sor[t]`,
//! `:norm`, `:earlier`/`:later` (step-count form only), `:undo`/`:redo`,
//! `:k{x}`/`:ma[rk]`, `:&`/`:&&`, and `:map`/`:unmap`/`:Keymaps` (see
//! [`crate::keymap::mapping`] for the mapping table these three read and
//! write — [`ExState::mappings`]). An app that wants fewer of them — a
//! small SQL box accepting only `:w`/`:q`, say — shrinks
//! [`ExState::builtins`] down from its default [`BuiltinSet::ALL`];
//! anything turned off falls through to [`crate::EditorHost`] exactly as
//! an unrecognised command would.
//!
//! This module has no opinion on *how* a host collects a command line from
//! the user (a dedicated command-line widget, a `:`-triggered mode in its
//! own keymap, …) or on wiring the result back into a [`crate::View`]'s
//! selections — [`ExState::current_line`] and [`ExState::visual_range`]
//! are the host's own job to set from whatever cursor/selection it's
//! driving before calling [`execute_line`].
//!
//! [`domain`] runs the same range grammar and dispatcher over a
//! host-defined address domain instead of a document's lines — a grid's
//! cells (`:A1:C10s/a/b/`, `:2,5d`, `:'<,'>sort`) — via
//! [`execute_domain_line`]; the host supplies the address type and how
//! `.`/`$`/`'<`/`'>` resolve.
//!
//! [`search`] is the companion piece for a `/`/`?`-style host prompt
//! rather than a `:` command line: column-level (not just line-level,
//! unlike [`range::LineRef::SearchForward`]) matching and wrapping
//! next-match search, so a host doesn't need its own dependency on
//! `quadraui-vim`'s pattern translator just to drive one.

mod builtins;
mod command;
#[cfg(test)]
mod corpus;
pub mod domain;
mod range;
pub mod search;
mod substitute;

pub use command::execute_line;
pub use domain::{
    execute_domain_line, AddressSpace, DomainAddress, DomainRange, DomainRef, ExDomain,
};
pub use range::{Address, LineRange, LineRef};
pub use search::{compile_search, find_match, line_matches, line_matches_compiled, CompiledSearch};

use quadraui_vim::HostContext;

use crate::keymap::mapping::MappingTable;

/// Which of this crate's ex built-ins [`ExState`] will dispatch to.
/// Anything not in the set falls through to [`crate::EditorHost`] exactly
/// as an unrecognised command would — so an app embedding a narrow
/// command line (a SQL box accepting only `:w`/`:q`, say) can shrink the
/// set down from [`Self::ALL`] rather than forking the dispatcher.
///
/// A bitset over a handful of flags rather than a `bitflags`-crate type:
/// this is the only place in the crate that needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinSet(u32);

impl BuiltinSet {
    /// `:s`/`:substitute`.
    pub const SUBSTITUTE: BuiltinSet = BuiltinSet(1 << 0);
    /// `:g`/`:global` and `:v`/`:vglobal`.
    pub const GLOBAL: BuiltinSet = BuiltinSet(1 << 1);
    /// `:noh`/`:nohlsearch`.
    pub const NOHLSEARCH: BuiltinSet = BuiltinSet(1 << 2);
    /// `:se`/`:set`.
    pub const SET: BuiltinSet = BuiltinSet(1 << 3);
    /// A bare range with no command (`:5`, `:.+3`, `:'<,'>`) — jumps to
    /// its last line.
    pub const GOTO_LINE: BuiltinSet = BuiltinSet(1 << 4);
    /// `:d`/`:delete`.
    pub const DELETE: BuiltinSet = BuiltinSet(1 << 5);
    /// `:m`/`:move`.
    pub const MOVE: BuiltinSet = BuiltinSet(1 << 6);
    /// `:t`/`:co`/`:copy`.
    pub const COPY: BuiltinSet = BuiltinSet(1 << 7);
    /// `:norm`/`:normal`.
    pub const NORMAL: BuiltinSet = BuiltinSet(1 << 8);
    /// `:earlier`/`:later` (step-count form only — this crate's own undo
    /// module doc explains why the `[smhd]` wall-clock suffix and
    /// undofile persistence are out of scope).
    pub const UNDO_NAV: BuiltinSet = BuiltinSet(1 << 9);
    /// `:map`/`:unmap`/`:Keymaps` — see [`crate::keymap::mapping`].
    pub const MAP: BuiltinSet = BuiltinSet(1 << 10);
    /// `:y`/`:yank`.
    pub const YANK: BuiltinSet = BuiltinSet(1 << 11);
    /// `:pu`/`:put`.
    pub const PUT: BuiltinSet = BuiltinSet(1 << 12);
    /// `:j`/`:join`.
    pub const JOIN: BuiltinSet = BuiltinSet(1 << 13);
    /// `:>`/`:<` (shift, including their doubled/tripled forms) and
    /// `:&`/`:&&` (repeat the last `:s`).
    pub const SHIFT: BuiltinSet = BuiltinSet(1 << 14);
    /// `:sort`.
    pub const SORT: BuiltinSet = BuiltinSet(1 << 15);
    /// `:undo`/`:redo` and `:k{x}`/`:ma[rk] {x}`.
    pub const UNDO_MARK: BuiltinSet = BuiltinSet(1 << 16);

    /// Every built-in this crate implements — [`ExState`]'s default.
    pub const ALL: BuiltinSet = BuiltinSet(
        Self::SUBSTITUTE.0
            | Self::GLOBAL.0
            | Self::NOHLSEARCH.0
            | Self::SET.0
            | Self::GOTO_LINE.0
            | Self::DELETE.0
            | Self::MOVE.0
            | Self::COPY.0
            | Self::NORMAL.0
            | Self::UNDO_NAV.0
            | Self::MAP.0
            | Self::YANK.0
            | Self::PUT.0
            | Self::JOIN.0
            | Self::SHIFT.0
            | Self::SORT.0
            | Self::UNDO_MARK.0,
    );
    /// No built-ins at all — every ex command line surfaces to the host
    /// unexecuted (a bare range still just jumps nowhere and reports
    /// nothing, since there's no command name left to hand the host).
    pub const NONE: BuiltinSet = BuiltinSet(0);

    /// Does this set include every flag in `other`?
    pub const fn contains(self, other: BuiltinSet) -> bool {
        self.0 & other.0 == other.0
    }

    /// `self` with every flag in `other` also set.
    pub const fn with(self, other: BuiltinSet) -> BuiltinSet {
        BuiltinSet(self.0 | other.0)
    }

    /// `self` with every flag in `other` cleared.
    pub const fn without(self, other: BuiltinSet) -> BuiltinSet {
        BuiltinSet(self.0 & !other.0)
    }
}

impl Default for BuiltinSet {
    fn default() -> Self {
        Self::ALL
    }
}

/// Everything one [`execute_line`] call needs beyond the
/// [`crate::Document`] itself, and the state that persists from one call
/// to the next (vim's "last search pattern", "last substitution", …).
///
/// A host owns one `ExState` per command-line session (typically one per
/// [`crate::View`]) and updates [`Self::current_line`] /
/// [`Self::visual_range`] from that view's selections before each call.
#[derive(Debug, Clone, Default)]
pub struct ExState {
    /// `.` — the cursor's current line, 0-based. The host sets this from
    /// its own selection before calling [`execute_line`].
    pub current_line: usize,
    /// `'<`/`'>` — the last Visual selection's 0-based, inclusive line
    /// bounds, if any. `None` makes `'<`/`'>` resolve to "mark not set".
    pub visual_range: Option<(usize, usize)>,
    /// The last pattern used by `:s`, `:g`/`:v`, or a `/pat/`/`?pat?`
    /// range address — what an empty pattern in any of those reuses.
    pub last_pattern: Option<String>,
    /// The last `:s` call's `(pattern, replacement, flags)`, reused by a
    /// bare `:s` (no args at all, or just new flags) and by the `&` flag
    /// (which merges the previous call's flags into this one's).
    pub last_substitution: Option<(String, String, String)>,
    /// The options `:set` reads and writes — the same struct a
    /// [`crate::keymap::VimKeymap`] drives its engine with. This crate
    /// never reads these back into a live `VimKeymap` itself; a host
    /// wiring `:set` into a vim session copies the fields it cares about
    /// back out after each [`execute_line`] call.
    pub ctx: HostContext,
    /// Which built-ins [`execute_line`] will run — see [`BuiltinSet`].
    /// Defaults to [`BuiltinSet::ALL`].
    pub builtins: BuiltinSet,
    /// The `:map`/`:unmap`/`:Keymaps`-maintained table of user key
    /// mappings — see [`crate::keymap::mapping`]. Resolving a pressed key
    /// against it (and, for a [`crate::keymap::mapping::Rhs::Keys`]
    /// mapping, replaying its keys through the active keymap) is a
    /// host's own job: this crate stores and edits the table, it doesn't
    /// intercept input itself.
    pub mappings: MappingTable,
    /// `:d`/`:y`'s target register and `:pu`/`:put`'s source — the same
    /// [`quadraui_text::RegisterStore`] shape
    /// [`crate::keymap::VimKeymap`]'s own grammar reads and writes, so a
    /// host whose keymap and `:`-line share one register store (most
    /// will: `crate::Editor` does) only has to copy entries across
    /// rather than keep two independent register tables in sync entry by
    /// entry — [`crate::Editor::run_command_line`] does exactly that
    /// around every [`execute_line`] call, the same pattern [`Self::ctx`]
    /// already documents for `:set`.
    pub registers: crate::registers::Registers,
    /// `:k{x}`/`:ma[rk] {x}` — a named mark's 0-based line, read back by
    /// [`range::LineRef::Mark`] for any letter other than `<`/`>`. Local
    /// to this `ExState`, the same scope as [`Self::visual_range`]'s own
    /// `'<`/`'>` — a host whose keymap sets marks of its own (vim's
    /// `m{x}`) copies them in here the same way it copies registers.
    pub marks: std::collections::HashMap<char, usize>,
}

impl ExState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, UndoKind};
    use quadraui_text::Effect;

    #[test]
    fn a_bare_range_jumps_to_its_last_line() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("3", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(2, 0)
            }]
        );
        assert_eq!(state.current_line, 2);
    }

    #[test]
    fn an_unrecognised_command_surfaces_as_a_host_command() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("wq foo.txt", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "wq".to_string(),
                vec!["foo.txt".to_string()]
            )]
        );
    }

    #[test]
    fn a_leading_colon_is_optional() {
        let mut doc = Document::from_text("hi there", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line(":w", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::HostCommand("w".to_string(), Vec::new())]
        );
    }

    #[test]
    fn a_substitution_is_a_single_undo_step() {
        let mut doc = Document::from_text("foo", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/foo/bar/", &mut doc, &mut state);
        assert_eq!(doc.text(), "bar");
        assert!(doc.undo());
        assert_eq!(doc.text(), "foo");
        assert!(!doc.undo(), "there should be nothing left to undo");
    }

    #[test]
    fn a_multiline_substitution_is_a_single_undo_step() {
        let mut doc = Document::from_text("a\na\na", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("%s/a/b/", &mut doc, &mut state);
        assert_eq!(doc.text(), "b\nb\nb");
        assert!(doc.undo());
        assert_eq!(doc.text(), "a\na\na");
        assert!(!doc.undo(), "there should be nothing left to undo");
    }

    #[test]
    fn a_global_delete_is_a_single_undo_step() {
        let mut doc = Document::from_text("keep\ndrop\nkeep\ndrop", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("g/drop/d", &mut doc, &mut state);
        assert_eq!(doc.text(), "keep\nkeep");
        assert!(doc.undo());
        assert_eq!(doc.text(), "keep\ndrop\nkeep\ndrop");
        assert!(!doc.undo(), "there should be nothing left to undo");
    }

    #[test]
    fn disabled_builtins_fall_through_to_the_host() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::DELETE),
            ..ExState::new()
        };
        let effects = execute_line("d", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb", "d should not have run");
        assert_eq!(
            effects,
            vec![Effect::HostCommand("d".to_string(), Vec::new())]
        );

        // Substitute is still enabled, and unaffected by disabling delete.
        execute_line("s/a/x/", &mut doc, &mut state);
        assert_eq!(doc.text(), "x\nb");
    }

    #[test]
    fn map_falls_through_to_the_host_when_its_builtin_is_disabled() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::MAP),
            ..ExState::new()
        };
        let effects = execute_line("map n K :d", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "map".to_string(),
                vec!["n".to_string(), "K".to_string(), ":d".to_string()]
            )]
        );
        assert!(
            state
                .mappings
                .get(crate::keymap::mapping::MapMode::Normal, "K")
                .is_none(),
            "disabled, :map should never reach the table"
        );
    }

    #[test]
    fn an_empty_builtin_set_passes_every_command_through() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::NONE,
            ..ExState::new()
        };
        let effects = execute_line("s/a/x/", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb");
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "s".to_string(),
                vec!["/a/x/".to_string()]
            )]
        );
    }

    #[test]
    fn earlier_crosses_into_a_branch_a_new_edit_abandoned_under_tree_undo() {
        use quadraui_text::{Edit, Pos};

        let mut doc = Document::from_text("", UndoKind::Tree);
        let mut state = ExState::new();
        doc.apply(Edit::insert(Pos::new(0, 0), "a")).unwrap();
        assert_eq!(doc.text(), "a");

        // Back to the shared root, then a fresh edit from there abandons
        // the "a" branch the same way a plain `u` + new edit would.
        execute_line("earlier 1", &mut doc, &mut state);
        assert_eq!(doc.text(), "");
        doc.apply(Edit::insert(Pos::new(0, 0), "b")).unwrap();
        assert_eq!(doc.text(), "b");

        // `:earlier` from "b" steps to the chronologically previous
        // commit -- "a" -- not to "b"'s own tree parent (the root): this
        // is exactly the branch crossing a plain `u` from "b" cannot do.
        execute_line("earlier 1", &mut doc, &mut state);
        assert_eq!(doc.text(), "a");

        // `:later` steps forward again, landing back on "b".
        execute_line("later 1", &mut doc, &mut state);
        assert_eq!(doc.text(), "b");
    }

    #[test]
    fn earlier_and_later_fall_back_to_plain_undo_redo_under_linear() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("s/a/b/", &mut doc, &mut state);
        assert_eq!(doc.text(), "b");
        execute_line("earlier 1", &mut doc, &mut state);
        assert_eq!(doc.text(), "a");
        execute_line("later 1", &mut doc, &mut state);
        assert_eq!(doc.text(), "b");
    }

    #[test]
    fn earlier_past_the_oldest_change_reports_a_message_and_stops() {
        let mut doc = Document::from_text("a", UndoKind::Tree);
        let mut state = ExState::new();
        let effects = execute_line("earlier 5", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Message("Already at oldest change".to_string())]
        );
    }

    #[test]
    fn earlier_with_a_non_numeric_count_is_an_error_message() {
        let mut doc = Document::from_text("a", UndoKind::Tree);
        let mut state = ExState::new();
        let effects = execute_line("earlier x", &mut doc, &mut state);
        assert!(matches!(effects.as_slice(), [Effect::Message(m)] if m.contains("E475")));
    }

    #[test]
    fn disabling_undo_nav_falls_through_to_the_host() {
        let mut doc = Document::from_text("a", UndoKind::Tree);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::UNDO_NAV),
            ..ExState::new()
        };
        let effects = execute_line("earlier 1", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "earlier".to_string(),
                vec!["1".to_string()]
            )]
        );
    }
}
