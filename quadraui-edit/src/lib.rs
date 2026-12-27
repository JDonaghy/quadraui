//! VS Code-style editing engine for quadraui's editor layers.
//!
//! [`EditEngine`] turns a sequence of [`quadraui_text::Key`]s (plus the
//! [`quadraui_text::Modifiers`] held alongside each one) into cursor moves
//! applied to a host's [`quadraui_text::Selections`], against a
//! read-only view of its [`quadraui_text::TextBuffer`]. This crate defines
//! nothing the buffer/selection/key/effect seam already owns — see
//! `quadraui-text` for `TextBuffer`, `Edit`, `Pos`/`Range`, `Key`,
//! `Selection`/`Selections` and `Effect` — only what is specific to this
//! keymap: [`EditEngine`] itself and [`HostContext`] (the host options its
//! grammar reads, e.g. `word_separators`, `viewport_rows`).
//!
//! Unlike `quadraui-vim`'s `VimEngine`, this engine owns no mode and no
//! `Selections` of its own: every call is handed the host's live
//! `Selections` by reference and moves each one in place. That matches a
//! VS Code-style keymap, which never has a separate "Normal mode" cursor
//! state to reconcile with the editor's.
//!
//! Covers motions (arrow keys, `Ctrl+Left`/`Right` word motions, `Home`/
//! `End` with smart-Home, `Ctrl+Home`/`End`, `PageUp`/`PageDown`, each with
//! a `Shift+...` extend variant), typing (plain characters, `Enter`,
//! `Backspace`/`Delete`), clipboard (`Ctrl+C`/`Ctrl+X`/`Ctrl+V`), the
//! line-shaping and comment-toggle commands, and multi-cursor (`Ctrl+D`,
//! `Ctrl+Shift+L`, `Ctrl+Alt+Up`/`Down`, `Escape`) — every one of them
//! already generic over however many selections `Selections` holds, since
//! each operates on the whole set rather than on one cursor it owns
//! itself. This engine keeps no undo history of its own: every call
//! applies its edits straight to the buffer it's handed. `Ctrl+Z`/`Ctrl+Y`
//! return [`quadraui_text::Effect::Undo`]/[`quadraui_text::Effect::Redo`]
//! for the host's history to carry out, and typing returns
//! `UndoGroupBegin`/`UndoGroupEnd` effects so a whole burst (at every
//! cursor) undoes as one step, with VS Code's own undo stops; keeping
//! each call's own edits in one step is the host's job.
//!
//! [`HostContext::platform`] picks VS Code's Windows/Linux or macOS default
//! table ([`Platform`]); both cover the same commands, including
//! auto-closing and surrounding pairs (each switchable in [`HostContext`]),
//! bracket jump, expand/shrink selection, block comments, cursor undo and
//! column selection. Arrows, `Backspace` and `Delete` step by grapheme
//! cluster. Keys that need a find widget, a language service, the viewport
//! or the workbench come back [`quadraui_text::KeyOutcome::Unhandled`] for
//! the host to run; `tests/default_keys.rs` lists every one of them.
//!
//! # Example
//!
//! ```
//! use quadraui_text::{Key, Modifiers, NamedKey, Selections, TextBuffer, VecBuffer};
//! use quadraui_edit::{EditEngine, HostContext};
//!
//! let mut buf = VecBuffer::from_text("hello world");
//! let ctx = HostContext::default();
//! let mut engine = EditEngine::new();
//! let mut sel = Selections::default();
//!
//! // Ctrl+Right moves to the end of the word, as VS Code's does.
//! engine.handle_key(
//!     Key::Named(NamedKey::Right),
//!     Modifiers { ctrl: true, ..Modifiers::default() },
//!     &mut buf,
//!     &mut sel,
//!     &ctx,
//! );
//! assert_eq!(sel.primary().head.col, 5);
//! ```

mod comment;
mod engine;
mod pairs;

pub use comment::CommentStyleOwned;
pub use engine::{EditEngine, EnterContext, EnterRule, HostContext, IndentAction, Platform};
