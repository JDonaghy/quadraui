//! Side effects an editor engine asks its host to perform.
//!
//! An engine (vim, a VS Code keymap, an editor core) doesn't call the host
//! directly — it returns `Effect`s alongside whatever buffer edits it made,
//! and the host decides how (or whether) to carry each one out. This keeps
//! the engine testable with no host at all: a test just inspects the
//! returned `Vec<Effect>`.

use crate::key::{Key, Modifiers};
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
    /// Like [`Self::Jump`], but `pos` is a linewise target (`:h linewise`)
    /// rather than an exact one: once the host lands in `file` (or the
    /// current document), it moves to the first non-blank on `pos.line`
    /// rather than `pos` itself. Vim's `'{mark}` (unlike `` `{mark} ``)
    /// crossing into a document other than the one open when it was
    /// followed emits this instead of [`Self::Jump`] — the engine that
    /// emitted it has no buffer for the destination document, so it can't
    /// resolve that line's first non-blank itself.
    JumpLinewise { file: Option<String>, pos: Pos },
    /// A `:`-command line an engine's own text-collecting prompt (vim's
    /// `:`, say) gathered and submitted, verbatim and with no leading
    /// colon, for a host with its own ex layer to parse and run. Distinct
    /// from [`Effect::HostCommand`], which an engine emits for a *bare*
    /// key chord it has no grammar of its own for (vim's `gd`/`gr`/
    /// `Ctrl-W`/`g@`): a host that treats both the same can't tell
    /// `:gd<CR>` (this crate's `:s`, `:g`, `:set`, … ex syntax, none of
    /// which this crate parses) apart from a bare `gd` keypress (always a
    /// single verb, never ex syntax) — `:gd` runs an ex command happening
    /// to be named `gd`, while bare `gd` is one keychord.
    ExCommand(String),
}

/// Whether one key (or, mid-chord, the key sequence ending in it) a host
/// handed an engine was dispatched to a complete command, is still
/// waiting for more keys to complete one, or matches no binding in that
/// engine's own grammar at all — the fallback path a host needs to run
/// its own bindings (a leader key, a Lua mapping, a command this engine
/// doesn't implement) for exactly the keys this engine declined, instead
/// of guessing from an empty `Vec<Effect>`, which a recognised no-op
/// command (Vim's `j` at the buffer's last line) returns too.
///
/// `#[non_exhaustive]`: an engine-specific refinement is a new variant
/// here, not a second outcome-like enum elsewhere.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum KeyOutcome {
    /// A complete command ran — whether or not it changed the buffer
    /// (Vim's `j` at the buffer's last line is still "consumed": it's a
    /// real binding that simply had nothing further to do).
    Consumed,
    /// Still mid-chord: this key (plus whatever preceded it, Vim's `d`
    /// waiting for its motion or `g` waiting for its own next key) didn't
    /// yet resolve to a complete command, and the engine expects more
    /// keys before it does.
    Pending,
    /// No binding in this engine's grammar matches the full key sequence
    /// typed since the last [`Self::Consumed`]/[`Self::Unhandled`]
    /// result, given in the order they were typed — a host runs its own
    /// binding for exactly this sequence (`zo`, `gt`, `K`, `ZZ`, `gx`,
    /// `]c`, a leader key, a Lua mapping, …) instead of guessing from an
    /// empty effect list.
    Unhandled(Vec<(Key, Modifiers)>),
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

    #[test]
    fn jump_linewise_differs_from_an_exact_jump_to_the_same_spot() {
        let exact = Effect::Jump {
            file: Some("other.rs".into()),
            pos: Pos::new(0, 0),
        };
        let linewise = Effect::JumpLinewise {
            file: Some("other.rs".into()),
            pos: Pos::new(0, 0),
        };
        assert_ne!(exact, linewise);
    }

    #[test]
    fn ex_command_differs_from_host_command_of_the_same_name() {
        // `:gd<CR>` and a bare `gd` keychord name the same text but must
        // not compare equal — a host matching on the effect's own variant
        // (not just its payload) is how it tells them apart.
        let ex = Effect::ExCommand("gd".to_string());
        let host = Effect::HostCommand("gd".to_string(), Vec::new());
        assert_ne!(ex, host);
        match ex {
            Effect::ExCommand(line) => assert_eq!(line, "gd"),
            _ => panic!("expected ExCommand"),
        }
    }

    #[test]
    fn key_outcomes_compare_by_value() {
        assert_eq!(KeyOutcome::Consumed, KeyOutcome::Consumed);
        assert_eq!(KeyOutcome::Pending, KeyOutcome::Pending);
        assert_ne!(KeyOutcome::Consumed, KeyOutcome::Pending);
        let seq = vec![(Key::Char('g'), Modifiers::default())];
        assert_eq!(
            KeyOutcome::Unhandled(seq.clone()),
            KeyOutcome::Unhandled(seq)
        );
        assert_ne!(
            KeyOutcome::Unhandled(vec![(Key::Char('g'), Modifiers::default())]),
            KeyOutcome::Unhandled(vec![(Key::Char('z'), Modifiers::default())])
        );
    }

    #[test]
    fn unhandled_carries_the_whole_key_sequence_in_order() {
        let seq = vec![
            (Key::Char('g'), Modifiers::default()),
            (Key::Char('t'), Modifiers::default()),
        ];
        match KeyOutcome::Unhandled(seq.clone()) {
            KeyOutcome::Unhandled(keys) => assert_eq!(keys, seq),
            _ => panic!("expected Unhandled"),
        }
    }
}
