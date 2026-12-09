//! Side effects an editor engine asks its host to perform.
//!
//! An engine (vim, a VS Code keymap, an editor core) doesn't call the host
//! directly — it returns `Effect`s alongside whatever buffer edits it made,
//! and the host decides how (or whether) to carry each one out. This keeps
//! the engine testable with no host at all: a test just inspects the
//! returned `Vec<Effect>`.

use crate::pos::Pos;

/// `#[non_exhaustive]`: an engine-specific effect is a new variant on this
/// enum (added here, not as a second `Effect`-like enum elsewhere), so every
/// host keeps handling every effect through one `match`. Construction and
/// single-variant destructuring are unaffected by `#[non_exhaustive]`; only
/// an exhaustive match without a wildcard arm needs updating when a variant
/// is added.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Effect {
    /// Requests the host's clipboard contents, delivered back to the
    /// engine out-of-band (e.g. as a synthesized paste input) rather than
    /// as a return value, since reading the clipboard may be async.
    ClipboardGet,
    /// Requests the host set its clipboard to `text`.
    ///
    /// `linewise` marks a copy of whole line(s) rather than a character
    /// span — vim's `yy`/`dd`/linewise `p` (`:h linewise`), and VS Code's
    /// own "Copy Line" (Ctrl+C with no selection, which pastes as a new
    /// line above the cursor rather than inline). A host pasting this back
    /// inserts it as whole line(s) before/after the cursor's line instead
    /// of at the exact cursor column.
    ClipboardSet { text: String, linewise: bool },
    /// Starts a group of edits the host's undo stack should treat as one
    /// step (e.g. vim's `.` or a multi-cursor edit).
    UndoGroupBegin,
    /// Ends the most recently started undo group.
    UndoGroupEnd,
    /// Requests the host undo `count` steps.
    Undo { count: usize },
    /// Requests the host redo `count` steps.
    Redo { count: usize },
    /// A user-facing message (status line, command output).
    Message(String),
    /// The engine's own mode changed (e.g. vim's Normal -> Insert), named
    /// by the engine so the host can reflect it without knowing the
    /// engine's mode type.
    ModeChanged(String),
    /// An engine-specific command passed through verbatim for the host to
    /// interpret, named plus positional arguments (e.g. vim's `:w`, `:q`,
    /// a `:`-command line in general).
    HostCommand(String, Vec<String>),
    /// Requests the host navigate to `pos`, in `file` if given or the
    /// current document otherwise — vim's marks (`` `a ``, `` '' ``) and
    /// jumplist (`Ctrl-O`/`Ctrl-I`), both of which can name a position in a
    /// file other than the one currently open.
    Jump { file: Option<String>, pos: Pos },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_compare_by_value() {
        assert_eq!(Effect::Message("hi".into()), Effect::Message("hi".into()));
        assert_ne!(Effect::Undo { count: 1 }, Effect::Redo { count: 1 });
    }

    #[test]
    fn host_command_carries_name_and_args() {
        let effect = Effect::HostCommand("write".into(), vec!["file.txt".into()]);
        match effect {
            Effect::HostCommand(name, args) => {
                assert_eq!(name, "write");
                assert_eq!(args, vec!["file.txt".to_string()]);
            }
            _ => panic!("expected HostCommand"),
        }
    }

    #[test]
    fn clipboard_set_carries_text_and_linewise_flag() {
        let charwise = Effect::ClipboardSet {
            text: "hi".into(),
            linewise: false,
        };
        let linewise = Effect::ClipboardSet {
            text: "hi\n".into(),
            linewise: true,
        };
        assert_ne!(charwise, linewise);
        match linewise {
            Effect::ClipboardSet { text, linewise } => {
                assert_eq!(text, "hi\n");
                assert!(linewise);
            }
            _ => panic!("expected ClipboardSet"),
        }
    }

    #[test]
    fn jump_defaults_to_the_current_document() {
        let effect = Effect::Jump {
            file: None,
            pos: Pos::new(3, 0),
        };
        match effect {
            Effect::Jump { file, pos } => {
                assert_eq!(file, None);
                assert_eq!(pos, Pos::new(3, 0));
            }
            _ => panic!("expected Jump"),
        }
    }

    #[test]
    fn jump_can_name_another_file() {
        let effect = Effect::Jump {
            file: Some("other.rs".into()),
            pos: Pos::new(0, 0),
        };
        match effect {
            Effect::Jump { file, .. } => assert_eq!(file, Some("other.rs".to_string())),
            _ => panic!("expected Jump"),
        }
    }
}
