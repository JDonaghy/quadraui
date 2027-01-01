//! Side effects an editor engine asks its host to perform.
//!
//! An engine (vim, a VS Code keymap, an editor core) doesn't call the host
//! directly — it returns `Effect`s alongside whatever buffer edits it made,
//! and the host decides how (or whether) to carry each one out. This keeps
//! the engine testable with no host at all: a test just inspects the
//! returned `Vec<Effect>`.

use std::borrow::Cow;

use crate::key::{Key, Modifiers};
use crate::pos::{Pos, Range};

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
    /// A session-only fold action for the host's own fold store (never
    /// persisted alongside a document's saved state — see
    /// `quadraui_editor::view::View::folds`'s own doc for why): vim's
    /// `za`/`zA`/`zc`/`zC`/`zo`/`zO`/`zv`/`zR`/`zM`/`zf{motion}`/`zF`/
    /// `zd`/`zD`/`zE` and VS Code's fold/unfold-at-cursor and
    /// fold/unfold-all key chords all resolve to one [`FoldAction`] here,
    /// already
    /// decided by the engine (which fold, and whether it was open or
    /// closed) from its own [`crate::Range`]-shaped host query, so the
    /// host only has to carry the action out, not re-derive it.
    Fold(FoldAction),
}

/// [`Effect::Fold`]'s payload — see that variant's own doc for which key
/// chords produce each one.
///
/// `#[non_exhaustive]`: a host-specific fold action is a new variant
/// here, not a second fold-action-like enum elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FoldAction {
    /// Opens the fold whose header is `range.start.line` (`zo`; `za`/`zA`
    /// opening an already-closed fold; VS Code's unfold-at-cursor). With
    /// `recursive`, also opens every fold nested inside it (`zO`; `zA`'s
    /// own recursive-open branch).
    Open { range: Range, recursive: bool },
    /// Closes the fold spanning `range`, defining it first if it's new
    /// (`zc`/`zC`; `za`/`zA` closing an already-open fold;
    /// `zf{motion}`/`zF`'s fold creation; VS Code's fold-at-cursor).
    Close { range: Range },
    /// Permanently removes the fold whose header is `range.start.line`
    /// (`zd`). With `recursive`, also removes every fold nested inside
    /// it (`zD`).
    Delete { range: Range, recursive: bool },
    /// Opens every fold in the view (`zR`).
    OpenAll,
    /// Closes every defined fold in the view (`zM`).
    CloseAll,
    /// Permanently removes every fold in the view (`zE`).
    DeleteAll,
}

impl Effect {
    /// Builds an [`Effect::ModeChanged`] from a typed [`ModeId`], carrying
    /// [`ModeId::as_str`] as its name so a host matching on the string
    /// payload and one reading [`Self::mode_id`] see the same mode.
    pub fn mode_changed(mode: ModeId) -> Self {
        Effect::ModeChanged(mode.as_str().to_string())
    }

    /// Builds an [`Effect::HostCommand`] from a typed [`CommandId`] and its
    /// positional arguments, carrying [`CommandId::as_str`] as its name.
    pub fn host_command(id: impl Into<CommandId>, args: Vec<String>) -> Self {
        Effect::HostCommand(id.into().into_string(), args)
    }

    /// The typed mode an [`Effect::ModeChanged`] names, or `None` for any
    /// other variant or a mode name [`ModeId::from_name`] doesn't know.
    pub fn mode_id(&self) -> Option<ModeId> {
        match self {
            Effect::ModeChanged(name) => ModeId::from_name(name),
            _ => None,
        }
    }

    /// The typed id of an [`Effect::HostCommand`], or `None` for any other
    /// variant.
    pub fn command_id(&self) -> Option<CommandId> {
        match self {
            Effect::HostCommand(name, _) => Some(CommandId::new(name.clone())),
            _ => None,
        }
    }

    /// The positional arguments of an [`Effect::HostCommand`], or `None`
    /// for any other variant.
    pub fn command_args(&self) -> Option<&[String]> {
        match self {
            Effect::HostCommand(_, args) => Some(args),
            _ => None,
        }
    }
}

/// An editor engine's mode, as [`Effect::ModeChanged`] reports it — the
/// typed counterpart of that variant's string payload. Each variant's
/// [`Self::as_str`] is exactly the string the variant carries, so
/// [`Self::from_name`] round-trips it.
///
/// `#[non_exhaustive]`: an engine's new mode is a new variant here, not a
/// second mode-id type elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ModeId {
    /// Vim's Normal mode.
    Normal,
    /// Text entry (vim's Insert mode).
    Insert,
    /// Overtype entry (vim's `R`/`gR` Replace mode).
    Replace,
    /// Characterwise Visual mode (vim's `v`).
    Visual,
    /// Linewise Visual mode (vim's `V`).
    VisualLine,
    /// Blockwise Visual mode (vim's `Ctrl-V`).
    VisualBlock,
}

impl ModeId {
    /// Every mode id, in declaration order.
    pub const ALL: [ModeId; 6] = [
        ModeId::Normal,
        ModeId::Insert,
        ModeId::Replace,
        ModeId::Visual,
        ModeId::VisualLine,
        ModeId::VisualBlock,
    ];

    /// The name [`Effect::ModeChanged`] carries for this mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            ModeId::Normal => "Normal",
            ModeId::Insert => "Insert",
            ModeId::Replace => "Replace",
            ModeId::Visual => "Visual",
            ModeId::VisualLine => "VisualLine",
            ModeId::VisualBlock => "VisualBlock",
        }
    }

    /// The mode whose [`Self::as_str`] is `name`, or `None` for a name no
    /// variant carries.
    pub fn from_name(name: &str) -> Option<ModeId> {
        ModeId::ALL.into_iter().find(|m| m.as_str() == name)
    }
}

impl std::fmt::Display for ModeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The name of an [`Effect::HostCommand`] — the typed counterpart of that
/// variant's string payload. Command names are open-ended (an ex verb, a
/// keychord, a host plugin's own id), so this is a newtype over the name
/// rather than an enum; the associated constants name the commands this
/// workspace's engines emit themselves.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(Cow<'static, str>);

impl CommandId {
    /// Vim's `gd`: go to definition.
    pub const GO_TO_DEFINITION: CommandId = CommandId::from_static("gd");
    /// Vim's `gr`: go to references.
    pub const GO_TO_REFERENCES: CommandId = CommandId::from_static("gr");
    /// Vim's `=` reindent over a line span, which the host performs; its
    /// arguments are the first and last line.
    pub const INDENT: CommandId = CommandId::from_static("indent");
    /// Vim's `Ctrl-W` window command; its argument is the following key.
    pub const WINDOW: CommandId = CommandId::from_static("ctrl-w");
    /// Vim's `g@` operatorfunc call.
    pub const OPERATOR_FUNC: CommandId = CommandId::from_static("g@");
    /// The VS Code keymap's `Ctrl+G` go-to-line prompt.
    pub const GO_TO_LINE: CommandId = CommandId::from_static("goToLine");
    /// The ex `:w` write command.
    pub const WRITE: CommandId = CommandId::from_static("w");

    /// A command id naming `name`.
    pub fn new(name: impl Into<String>) -> Self {
        CommandId(Cow::Owned(name.into()))
    }

    /// A command id naming a `'static` string, usable in a `const`.
    pub const fn from_static(name: &'static str) -> Self {
        CommandId(Cow::Borrowed(name))
    }

    /// The name [`Effect::HostCommand`] carries for this command.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name, as an owned string.
    pub fn into_string(self) -> String {
        self.0.into_owned()
    }
}

impl std::fmt::Display for CommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for CommandId {
    fn from(name: &str) -> Self {
        CommandId::new(name)
    }
}

impl From<String> for CommandId {
    fn from(name: String) -> Self {
        CommandId::new(name)
    }
}

impl PartialEq<str> for CommandId {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for CommandId {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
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

    #[test]
    fn mode_changed_constructor_carries_the_mode_name() {
        for mode in ModeId::ALL {
            let effect = Effect::mode_changed(mode);
            assert_eq!(effect, Effect::ModeChanged(mode.as_str().to_string()));
            assert_eq!(effect.mode_id(), Some(mode));
        }
    }

    #[test]
    fn mode_id_reads_a_string_built_mode_change() {
        assert_eq!(
            Effect::ModeChanged("VisualBlock".into()).mode_id(),
            Some(ModeId::VisualBlock)
        );
        assert_eq!(Effect::ModeChanged("Bogus".into()).mode_id(), None);
        assert_eq!(Effect::Message("Insert".into()).mode_id(), None);
    }

    #[test]
    fn host_command_constructor_matches_the_string_variant() {
        let typed = Effect::host_command(CommandId::GO_TO_DEFINITION, Vec::new());
        assert_eq!(typed, Effect::HostCommand("gd".into(), Vec::new()));
        assert_eq!(typed.command_id(), Some(CommandId::GO_TO_DEFINITION));
        assert_eq!(typed.command_args(), Some(&[][..]));

        let with_args = Effect::HostCommand("write".into(), vec!["f.txt".into()]);
        assert_eq!(with_args.command_id(), Some(CommandId::new("write")));
        assert_eq!(with_args.command_args(), Some(&["f.txt".to_string()][..]));
        assert_eq!(Effect::ExCommand("gd".into()).command_id(), None);
        assert_eq!(Effect::ExCommand("gd".into()).command_args(), None);
    }

    #[test]
    fn fold_actions_of_different_shapes_are_not_equal() {
        let range = Range::at(Pos::new(2, 0));
        assert_ne!(
            Effect::Fold(FoldAction::Open {
                range,
                recursive: false
            }),
            Effect::Fold(FoldAction::Close { range })
        );
        assert_ne!(
            Effect::Fold(FoldAction::Open {
                range,
                recursive: false
            }),
            Effect::Fold(FoldAction::Open {
                range,
                recursive: true
            })
        );
        assert_eq!(
            Effect::Fold(FoldAction::OpenAll),
            Effect::Fold(FoldAction::OpenAll)
        );
        assert_ne!(
            Effect::Fold(FoldAction::OpenAll),
            Effect::Fold(FoldAction::CloseAll)
        );
        assert_ne!(
            Effect::Fold(FoldAction::CloseAll),
            Effect::Fold(FoldAction::DeleteAll)
        );
    }

    #[test]
    fn command_ids_compare_by_name_regardless_of_storage() {
        assert_eq!(CommandId::from_static("gr"), CommandId::new("gr"));
        assert_eq!(CommandId::GO_TO_REFERENCES, "gr");
        assert_eq!(CommandId::from("w").to_string(), "w");
    }
}
