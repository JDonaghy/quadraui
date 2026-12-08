//! Side effects an editor engine asks its host to perform.
//!
//! An engine (vim, a VS Code keymap, an editor core) doesn't call the host
//! directly — it returns `Effect`s alongside whatever buffer edits it made,
//! and the host decides how (or whether) to carry each one out. This keeps
//! the engine testable with no host at all: a test just inspects the
//! returned `Vec<Effect>`.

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
    ClipboardSet(String),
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
    /// interpret, named plus positional arguments (e.g. vim's `:w`, `:q`).
    HostCommand(String, Vec<String>),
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
}
