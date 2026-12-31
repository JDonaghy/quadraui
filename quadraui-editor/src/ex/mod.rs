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
//! Built-ins: `:s` (via `quadraui-vim`'s `vim_regex`), `:g`/`:v`, `:noh`,
//! `:set` (the options [`quadraui_vim::HostContext`] exposes, plus
//! `keymap`, which surfaces as a [`crate::keymap::KeymapCommand`] id in an
//! [`quadraui_text::Effect::HostCommand`] for the host to apply), a bare
//! `:<n>` (jump to line `n`), `:d`, `:m`, `:t`/`:co`, `:norm`,
//! `:earlier`/`:later` (step-count form only), `:map`/`:unmap`/
//! `:Keymaps` (see [`crate::keymap::mapping`] for the mapping table these
//! three read and write — [`ExState::mappings`]), `:j`/`:join` (replayed
//! through a throwaway [`quadraui_vim::VimEngine`]'s own `J`/`gJ`), `:>`/
//! `:<` (shift by `'shiftwidth'`, through
//! [`quadraui_vim::shift_lines_buffer`]), `:sort`, `:y`/`:pu`/`:d`'s
//! `{register}` argument (see [`ExState::registers`] and
//! [`execute_line_with_registers`]), and `:k{x}`/`:ma[rk] {x}` (a named
//! mark on the addressed line, stored as a zero-width
//! [`crate::document::MarkSet`] mark — see [`ExState::named_marks`] —
//! which a later `'x` address resolves back through [`range::LineRef::Mark`]),
//! `:u[ndo]`/`:red[o]` (a plain [`crate::document::Document::undo`]/
//! [`crate::document::Document::redo`] step), and `:&[&]` (repeats the
//! last `:s`, `&&` also keeping its flags — see
//! [`substitute::SubstitutePlan::repeat`]). An app
//! that wants fewer of them — a small SQL box accepting only `:w`/`:q`,
//! say — shrinks [`ExState::builtins`] down from its default
//! [`BuiltinSet::ALL`]; anything turned off falls through to
//! [`crate::EditorHost`] exactly as an unrecognised command would.
//!
//! [`execute_line_with_registers`] also splits one command line on every
//! top-level, unescaped `|` (vim's own `:h :bar`) before running each
//! piece as its own command — `:s/a/x/|s/b/y/` is two `:s` calls, not one
//! whose flags happen to be the literal text `|s/b/y/`. A handful of
//! built-ins (`:g`/`:v`, `:norm`, `:sort`) read everything after their own
//! name as a single argument instead, the same exception vim itself
//! makes, so a `|` inside one of those is never split. `\|` stays literal
//! anywhere (a pattern's own alternation, say), the same backslash escape
//! [`substitute::split_delimited`] already respects elsewhere. Every
//! segment's edits still land as one undo step, same as an unchained
//! line already did.
//!
//! [`ExState::last_command_line`] is the line [`execute_line_with_registers`]
//! most recently ran (before any `|`-splitting), for a host wiring up
//! vim's `@:` (replay the last ex command line) to read back — see
//! [`crate::keymap::Keymap::sync_last_ex_command`].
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

pub use command::{execute_line, execute_line_with_registers};
pub use domain::{
    execute_domain_line, AddressSpace, DomainAddress, DomainRange, DomainRef, ExDomain,
};
pub use range::{Address, LineRange, LineRef};
pub use search::{compile_search, find_match, line_matches, line_matches_compiled, CompiledSearch};

use std::collections::HashMap;

use quadraui_vim::HostContext;

use crate::document::MarkId;
use crate::keymap::mapping::MappingTable;
use crate::registers::Registers;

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
    /// `:j`/`:join`.
    pub const JOIN: BuiltinSet = BuiltinSet(1 << 11);
    /// `:>`/`:<` (shift), including their doubled `>>`/`<<` forms.
    pub const SHIFT: BuiltinSet = BuiltinSet(1 << 12);
    /// `:sort`.
    pub const SORT: BuiltinSet = BuiltinSet(1 << 13);
    /// `:y`/`:yank`.
    pub const YANK: BuiltinSet = BuiltinSet(1 << 14);
    /// `:pu`/`:put`.
    pub const PUT: BuiltinSet = BuiltinSet(1 << 15);
    /// `:k`/`:ma[rk]`.
    pub const MARK: BuiltinSet = BuiltinSet(1 << 16);
    /// `:u[ndo]`/`:red[o]` — a plain, one-step
    /// [`crate::document::Document::undo`]/
    /// [`crate::document::Document::redo`], distinct from
    /// [`Self::UNDO_NAV`]'s own `:earlier`/`:later`.
    pub const UNDO_REDO: BuiltinSet = BuiltinSet(1 << 17);
    /// `:&[&]` — repeats the last `:s`.
    pub const REPEAT_SUBSTITUTE: BuiltinSet = BuiltinSet(1 << 18);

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
            | Self::JOIN.0
            | Self::SHIFT.0
            | Self::SORT.0
            | Self::YANK.0
            | Self::PUT.0
            | Self::MARK.0
            | Self::UNDO_REDO.0
            | Self::REPEAT_SUBSTITUTE.0,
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
///
/// `#[non_exhaustive]`: new persistent state (another vim register or
/// "last" slot) is a new field here, not a breaking change, so a consumer
/// outside this crate starts from [`ExState::new`] (or `Default`) and sets
/// what it needs through the `with_*` builders or by assigning the `pub`
/// fields, rather than writing a struct literal.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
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
    /// The register store `:y`, `:d`, `:pu` and `:norm` read and write
    /// when run through [`execute_line`]. A host that already owns one
    /// shared across views ([`crate::Editor::registers_mut`]) passes that
    /// to [`execute_line_with_registers`] instead, which leaves this one
    /// untouched.
    pub registers: Registers,
    /// `:k{x}`/`:ma[rk] {x}`'s own marks, by name — each a zero-width
    /// [`crate::document::MarkSet`] mark on the [`crate::Document`] the
    /// call that set it targeted, so it shifts with every edit the same
    /// way any other mark does. An undo/redo that jumps past the point the
    /// mark was set can still drop it (the restored snapshot simply never
    /// had it), in which case the name resolves to `E20` rather than
    /// reviving a stale line — [`crate::document::MarkSet`]'s own id space
    /// stays retired either way, so a name whose mark undo dropped never
    /// comes back aliased to an unrelated mark. Only a document the host
    /// keeps paired with this `ExState` (one [`crate::View`], typically)
    /// ever sees a name resolve: swapping in a different document leaves a
    /// stale id here, which simply fails to resolve rather than naming the
    /// wrong document's line — the same one-document-at-a-time limitation
    /// [`Self::visual_range`] already has. A host wiring Normal mode's own
    /// `m`/`` ` ``/`'` through `quadraui-vim`'s `VimEngine` keeps that
    /// engine's marks separately; the two are not the same store.
    pub named_marks: HashMap<char, MarkId>,
    /// The last `:` command line [`execute_line`]/[`execute_line_with_registers`]
    /// ran, its leading `:` already stripped and any `|`-chaining still
    /// intact — vim's own `:` register (`:h quote_:`), what a later `@:`
    /// replays. Set unconditionally at the top of every call, even one
    /// that errors or surfaces as an [`quadraui_text::Effect::HostCommand`]
    /// the host can't run: real vim's own `:` register remembers the line
    /// as typed, not just a successful one.
    pub last_command_line: Option<String>,
}

impl ExState {
    /// A fresh session: line 0, no Visual range, no last pattern or
    /// substitution, Neovim's default options, every built-in enabled,
    /// and empty mapping/register/mark tables.
    pub fn new() -> Self {
        Self::default()
    }

    /// `self` with [`Self::current_line`] set to `line`.
    pub fn with_current_line(mut self, line: usize) -> Self {
        self.current_line = line;
        self
    }

    /// `self` with [`Self::visual_range`] set to `range`.
    pub fn with_visual_range(mut self, range: Option<(usize, usize)>) -> Self {
        self.visual_range = range;
        self
    }

    /// `self` with [`Self::ctx`] set to `ctx`.
    pub fn with_ctx(mut self, ctx: HostContext) -> Self {
        self.ctx = ctx;
        self
    }

    /// `self` with [`Self::builtins`] set to `builtins`.
    pub fn with_builtins(mut self, builtins: BuiltinSet) -> Self {
        self.builtins = builtins;
        self
    }

    /// `self` with [`Self::mappings`] set to `mappings`.
    pub fn with_mappings(mut self, mappings: MappingTable) -> Self {
        self.mappings = mappings;
        self
    }

    /// `self` with [`Self::registers`] set to `registers`.
    pub fn with_registers(mut self, registers: Registers) -> Self {
        self.registers = registers;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, UndoKind};
    use quadraui_text::Effect;

    #[test]
    fn builders_set_the_fields_they_name() {
        let mut ctx = HostContext::default();
        ctx.shiftwidth = 2;
        let state = ExState::new()
            .with_current_line(4)
            .with_visual_range(Some((1, 3)))
            .with_ctx(ctx)
            .with_builtins(BuiltinSet::NONE);
        assert_eq!(state.current_line, 4);
        assert_eq!(state.visual_range, Some((1, 3)));
        assert_eq!(state.ctx.shiftwidth, 2);
        assert!(!state.builtins.contains(BuiltinSet::SUBSTITUTE));
        assert!(state.last_pattern.is_none());
    }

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

    fn reg(state: &ExState, name: char) -> Option<(String, bool)> {
        use quadraui_text::RegisterStore;
        state.registers.get_register(name)
    }

    #[test]
    fn delete_into_a_named_register_then_put_it_back() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("2d a", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nc");
        assert_eq!(state.current_line, 1);
        assert_eq!(reg(&state, 'a'), Some(("b\n".to_string(), true)));

        execute_line("pu a", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nc\nb");
        assert_eq!(state.current_line, 2);
    }

    #[test]
    fn yank_fills_the_unnamed_and_yank_registers_and_leaves_the_cursor() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("2,3y", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb\nc");
        assert_eq!(state.current_line, 0);
        assert_eq!(reg(&state, '"'), Some(("b\nc\n".to_string(), true)));
        assert_eq!(reg(&state, '0'), Some(("b\nc\n".to_string(), true)));

        execute_line("$pu", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb\nc\nb\nc");
        assert_eq!(state.current_line, 4);
    }

    #[test]
    fn yank_with_a_register_and_a_count_and_an_uppercase_append() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("yank a 2", &mut doc, &mut state);
        assert_eq!(reg(&state, 'a'), Some(("a\nb\n".to_string(), true)));
        execute_line("4y A", &mut doc, &mut state);
        assert_eq!(reg(&state, 'a'), Some(("a\nb\nd\n".to_string(), true)));
        assert_eq!(reg(&state, '0'), None, "a named yank never touches \"0");
    }

    #[test]
    fn put_bang_and_zero_put_insert_above() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            current_line: 1,
            ..ExState::new()
        };
        execute_line("y", &mut doc, &mut state);
        execute_line("pu!", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb\nb");
        assert_eq!(state.current_line, 1);

        execute_line("0put", &mut doc, &mut state);
        assert_eq!(doc.text(), "b\na\nb\nb");
        assert_eq!(state.current_line, 0);
    }

    #[test]
    fn put_inserts_a_charwise_register_as_its_own_line() {
        use quadraui_text::RegisterStore;
        let mut doc = Document::from_text("ab\nc", UndoKind::Linear);
        let mut state = ExState::new();
        state.registers.set_register('x', "z".to_string(), false);
        execute_line("put x", &mut doc, &mut state);
        assert_eq!(doc.text(), "ab\nz\nc");
        assert_eq!(state.current_line, 1);
    }

    #[test]
    fn put_of_the_blackhole_register_inserts_an_empty_line() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("put _", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\n\nb");
        assert_eq!(state.current_line, 1);
    }

    #[test]
    fn put_of_an_empty_register_is_an_error_message() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("pu q", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Message("E353: Nothing in register q".to_string())]
        );
        assert_eq!(doc.text(), "a");
    }

    #[test]
    fn unnamed_deletes_shift_the_numbered_registers() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("1d", &mut doc, &mut state);
        execute_line("1d", &mut doc, &mut state);
        assert_eq!(doc.text(), "c");
        assert_eq!(reg(&state, '1'), Some(("b\n".to_string(), true)));
        assert_eq!(reg(&state, '2'), Some(("a\n".to_string(), true)));
        assert_eq!(reg(&state, '"'), Some(("b\n".to_string(), true)));
    }

    #[test]
    fn delete_into_the_blackhole_register_leaves_the_unnamed_register_alone() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("y", &mut doc, &mut state);
        execute_line("d _", &mut doc, &mut state);
        assert_eq!(doc.text(), "b");
        assert_eq!(reg(&state, '"'), Some(("a\n".to_string(), true)));
    }

    #[test]
    fn delete_with_a_trailing_count_starts_at_the_range_end() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("2d x 2", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nd");
        assert_eq!(reg(&state, 'x'), Some(("b\nc\n".to_string(), true)));
        assert_eq!(state.current_line, 1);
    }

    #[test]
    fn a_register_delete_is_a_single_undo_step() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("d a", &mut doc, &mut state);
        assert_eq!(doc.text(), "b");
        assert!(doc.undo());
        assert_eq!(doc.text(), "a\nb");
        assert!(!doc.undo(), "there should be nothing left to undo");
    }

    #[test]
    fn ex_registers_are_shared_with_a_vim_engine_through_the_hosts_store() {
        use crate::registers::Registers;
        use quadraui_text::{Key, Modifiers, Pos, Selections};
        use quadraui_vim::VimEngine;

        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        let mut shared = Registers::new();

        // `:y a` on line 1, then Normal-mode `j"ap` in an engine reading
        // the same store.
        execute_line_with_registers("y a", &mut doc, &mut state, &mut shared);
        let mut engine = VimEngine::new();
        engine.set_selections(Selections::cursor(Pos::new(0, 0)));
        for c in ['j', '"', 'a', 'p'] {
            engine.handle_key_mod_with_registers(
                &mut doc,
                &state.ctx,
                &mut shared,
                Key::Char(c),
                Modifiers::default(),
            );
        }
        assert_eq!(doc.text(), "a\nb\na");

        // And back: Normal-mode `"byy` on line 1, then `:pu b`.
        engine.set_selections(Selections::cursor(Pos::new(1, 0)));
        for c in ['"', 'b', 'y', 'y'] {
            engine.handle_key_mod_with_registers(
                &mut doc,
                &state.ctx,
                &mut shared,
                Key::Char(c),
                Modifiers::default(),
            );
        }
        state.current_line = 0;
        execute_line_with_registers("pu b", &mut doc, &mut state, &mut shared);
        assert_eq!(doc.text(), "a\nb\nb\na");

        assert!(
            {
                use quadraui_text::RegisterStore;
                state.registers.get_register('a').is_none()
            },
            "a host-supplied store leaves ExState::registers untouched"
        );
    }

    #[test]
    fn global_delete_into_an_uppercase_register_collects_every_match() {
        let mut doc = Document::from_text("x1\nkeep\nx2", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("g/x/d A", &mut doc, &mut state);
        assert_eq!(doc.text(), "keep");
        assert_eq!(reg(&state, 'a'), Some(("x1\nx2\n".to_string(), true)));
    }

    #[test]
    fn normal_reads_and_writes_the_same_registers() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("1y q", &mut doc, &mut state);
        execute_line("2norm \"qp", &mut doc, &mut state);
        assert_eq!(doc.text(), "a\nb\na");
    }

    #[test]
    fn mark_sets_a_named_mark_a_later_range_address_reads_back() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("2mark x", &mut doc, &mut state);
        let effects = execute_line("'x", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(1, 0)
            }]
        );
        assert_eq!(state.current_line, 1);
    }

    #[test]
    fn k_sets_the_same_mark_as_mark_without_a_separating_space() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("3kx", &mut doc, &mut state);
        let effects = execute_line("'x", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(2, 0)
            }]
        );
    }

    #[test]
    fn k_sets_the_same_mark_as_mark_with_a_separating_space_too() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("3k x", &mut doc, &mut state);
        let effects = execute_line("'x", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(2, 0)
            }]
        );
    }

    #[test]
    fn re_setting_a_mark_replaces_it_rather_than_leaving_a_stale_entry() {
        let mut doc = Document::from_text("a\nb\nc\nd", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("1mark x", &mut doc, &mut state);
        execute_line("3mark x", &mut doc, &mut state);
        assert_eq!(state.named_marks.len(), 1);
        let effects = execute_line("'x", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(2, 0)
            }]
        );
    }

    #[test]
    fn a_mark_shifts_with_an_edit_above_it() {
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("3mark x", &mut doc, &mut state);
        execute_line("0put _", &mut doc, &mut state);
        let effects = execute_line("'x", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(3, 0)
            }]
        );
    }

    #[test]
    fn an_unset_mark_is_an_error_message() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("'q", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Message("E20: Mark not set: 'q".to_string())]
        );
    }

    #[test]
    fn mark_with_no_name_is_an_error_message() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        let effects = execute_line("mark", &mut doc, &mut state);
        assert_eq!(
            effects,
            vec![Effect::Message("E471: Argument required".to_string())]
        );
    }

    #[test]
    fn undoing_past_a_mark_then_setting_another_name_never_aliases_the_first() {
        // Regression for the id-reuse bug: undoing past the point a named
        // mark was set used to roll `MarkSet`'s own id counter back too,
        // so the very next mark set anywhere (even under a different
        // name) could be handed the same id and then have `set_mark`'s
        // replace-on-reset path delete it out from under the first name.
        let mut doc = Document::from_text("a\nb\nc", UndoKind::Linear);
        let mut state = ExState::new();
        execute_line("1d", &mut doc, &mut state);
        execute_line("2mark x", &mut doc, &mut state);
        doc.undo();
        execute_line("1mark y", &mut doc, &mut state);
        execute_line("2mark z", &mut doc, &mut state);

        // `x`'s mark was dropped by the undo it predates restoring past;
        // it must report missing rather than resolve to `y` or `z`'s line.
        assert_eq!(
            execute_line("'x", &mut doc, &mut state),
            vec![Effect::Message("E20: Mark not set: 'x".to_string())]
        );
        // `z`'s own `set_mark` must not have deleted `y`'s mark by reusing
        // its id.
        assert_eq!(
            execute_line("'y", &mut doc, &mut state),
            vec![Effect::Jump {
                file: None,
                pos: quadraui_text::Pos::new(0, 0)
            }]
        );
    }

    #[test]
    fn disabling_mark_falls_through_to_the_host_for_both_spellings() {
        let mut doc = Document::from_text("a\nb", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL.without(BuiltinSet::MARK),
            ..ExState::new()
        };
        assert_eq!(
            execute_line("mark x", &mut doc, &mut state),
            vec![Effect::HostCommand(
                "mark".to_string(),
                vec!["x".to_string()]
            )]
        );
        assert_eq!(
            execute_line("kx", &mut doc, &mut state),
            vec![Effect::HostCommand("k".to_string(), vec!["x".to_string()])]
        );
        assert!(state.named_marks.is_empty());
    }

    #[test]
    fn disabled_yank_and_put_fall_through_to_the_host() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState {
            builtins: BuiltinSet::ALL
                .without(BuiltinSet::YANK)
                .without(BuiltinSet::PUT),
            ..ExState::new()
        };
        assert_eq!(
            execute_line("y a", &mut doc, &mut state),
            vec![Effect::HostCommand("y".to_string(), vec!["a".to_string()])]
        );
        assert_eq!(
            execute_line("put", &mut doc, &mut state),
            vec![Effect::HostCommand("put".to_string(), Vec::new())]
        );
        assert_eq!(reg(&state, '"'), None);
    }

    #[test]
    fn host_commands_carry_typed_ids() {
        use crate::keymap::{KeymapCommand, KEYMAP_SET_COMMAND, KEYMAP_TOGGLE_COMMAND};
        use quadraui_text::CommandId;

        let mut doc = Document::from_text("a", UndoKind::Linear);
        let mut state = ExState::new();
        let typed = |effects: Vec<Effect>| -> Vec<(CommandId, Vec<String>)> {
            effects
                .iter()
                .map(|e| {
                    let id = e.command_id().expect("a HostCommand");
                    (id, e.command_args().unwrap().to_vec())
                })
                .collect()
        };

        assert_eq!(
            typed(execute_line("w", &mut doc, &mut state)),
            vec![(CommandId::WRITE, vec![])]
        );
        assert_eq!(
            typed(execute_line("wq! foo.txt", &mut doc, &mut state)),
            vec![(CommandId::new("wq!"), vec!["foo.txt".to_string()])]
        );
        assert_eq!(
            typed(execute_line("Keymaps", &mut doc, &mut state)),
            vec![(
                CommandId::from_static(crate::keymap::mapping::KEYMAPS_EDIT_COMMAND),
                vec![]
            )]
        );
        assert_eq!(
            typed(execute_line(
                "set keymap! keymap=vscode keymap?",
                &mut doc,
                &mut state
            )),
            vec![
                (CommandId::from_static(KEYMAP_TOGGLE_COMMAND), vec![]),
                (
                    CommandId::from_static(KEYMAP_SET_COMMAND),
                    vec!["vscode".to_string()]
                ),
                (CommandId::from_static(KEYMAP_SET_COMMAND), vec![]),
            ]
        );
        assert_eq!(
            KeymapCommand::Set("vscode".into()).to_effect(),
            Effect::HostCommand(KEYMAP_SET_COMMAND.to_string(), vec!["vscode".to_string()])
        );
        assert_eq!(
            KeymapCommand::Toggle.command_id(),
            CommandId::from_static(KEYMAP_TOGGLE_COMMAND)
        );
    }
}
