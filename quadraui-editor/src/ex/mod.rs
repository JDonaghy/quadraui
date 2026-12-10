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
//! `:set` (the options [`quadraui_vim::HostContext`] exposes), a bare
//! `:<n>` (jump to line `n`), `:d`, `:m`, `:t`/`:co`, and `:norm`.
//!
//! This module has no opinion on *how* a host collects a command line from
//! the user (a dedicated command-line widget, a `:`-triggered mode in its
//! own keymap, …) or on wiring the result back into a [`crate::View`]'s
//! selections — [`ExState::current_line`] and [`ExState::visual_range`]
//! are the host's own job to set from whatever cursor/selection it's
//! driving before calling [`execute_line`].

mod builtins;
mod command;
#[cfg(test)]
mod corpus;
mod range;
mod substitute;

pub use command::execute_line;
pub use range::{Address, LineRange, LineRef};

use quadraui_vim::HostContext;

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
    /// bare `:s` (no args at all, or just new flags).
    pub last_substitution: Option<(String, String, String)>,
    /// The options `:set` reads and writes — the same struct a
    /// [`crate::keymap::VimKeymap`] drives its engine with. This crate
    /// never reads these back into a live `VimKeymap` itself; a host
    /// wiring `:set` into a vim session copies the fields it cares about
    /// back out after each [`execute_line`] call.
    pub ctx: HostContext,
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
}
