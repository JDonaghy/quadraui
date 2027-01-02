//! UI-free editor document model for quadraui.
//!
//! [`Document`] is the half of an editor below any key handling or
//! rendering: a rope-backed [`quadraui_text::TextBuffer`], undo storage
//! behind one API with a linear and a tree backend
//! ([`document::UndoKind`]), range marks that shift as the document is
//! edited ([`document::MarkSet`]), and — behind the `syntax` feature — an
//! optionally attached `quadraui-syntax` tree kept in sync on every edit.
//!
//! An editor layer (a vim engine, a VS Code keymap, …) turns its own key
//! events into [`quadraui_text::Edit`]s and drives a `Document` with them;
//! this crate has no opinion on what produced an edit or how the result is
//! painted.
//!
//! On top of `Document`, [`Editor`] owns a whole editing session by id:
//! every open document, every [`View`] onto one (several views may show
//! the same document and stay consistent — [`Editor::handle_key`] re-maps
//! every other view by the edits one just made), the [`Keymap`] each view
//! swaps at runtime (vim <-> VS Code, over the same selections), and the
//! registers/global marks they share. [`EditorHost`] is the one trait a
//! host implements back: clipboard, save, cross-file jump, unrecognised
//! commands, and status messages — everything else (undo/redo, mode
//! tracking, the in-process clipboard fallback) [`Editor`] already
//! handles by default.
//!
//! [`ex::execute_line`] is a separate, minimal ex (`:`) command layer on
//! top of [`Document`] — range syntax plus a small built-in verb set
//! (`:s`, `:g`/`:v`, `:noh`, `:set`, `:d`, `:m`, `:t`/`:co`, `:norm`),
//! surfacing anything else (`:w`, `:wq`, `:e foo`, …) unexecuted for
//! [`EditorHost::unknown_command`]. [`find_match`]/[`line_matches`] are
//! the companion piece for a `/`/`?`-style interactive search prompt
//! (column-level, with wrapping next-match search), rather than a `:`
//! line.
//!
//! [`decorations`] layers diagnostics, gutter signs, spell errors, ghost
//! text, semantic tokens, blame and search matches onto a `Document`,
//! each host-owned and independently replaceable, anchored the same way
//! marks are. This crate carries no dependency on `quadraui`, so a
//! layer's severity/style payload (`DiagnosticSeverity`, `GitLineStatus`,
//! `DecorationStyle`) is this crate's own copy rather than `quadraui`'s
//! widget-primitive type; a host that paints through `quadraui`'s
//! `Editor`/`EditorLine` widget primitive converts between the two at
//! its own boundary, the same place it already turns a `Decorations`
//! into that primitive's fields.
//!
//! # Example
//!
//! ```
//! use quadraui_editor::{Document, UndoKind};
//! use quadraui_text::{Edit, Pos};
//!
//! let mut doc = Document::from_text("hello", UndoKind::Linear);
//! doc.apply(Edit::insert(Pos::new(0, 5), " world")).unwrap();
//! assert_eq!(doc.text(), "hello world");
//!
//! assert!(doc.undo());
//! assert_eq!(doc.text(), "hello");
//! ```

pub mod decorations;
pub mod document;
pub mod ex;
pub mod host;
pub mod indent;
pub mod keymap;
pub mod registers;
pub mod view;
pub mod view_option;

pub use decorations::{
    DecorationId, DecorationStyle, Decorations, Diagnostic, DiagnosticSeverity, GitLineStatus,
    GutterSign, RangeLayer, SemanticToken,
};
pub use document::{
    DecodeError, Document, Encoding, LineEnding, LineEndingSummary, LineEndings, MarkId, MarkSet,
    RopeBuffer, UndoKind,
};
pub use ex::{
    compile_search, execute_line, execute_line_with_registers, find_match, line_matches,
    line_matches_compiled, CompiledSearch, ExState,
};
pub use host::EditorHost;
pub use indent::IndentSettings;
pub use keymap::mapping::{MapMode, Mapping, MappingTable, Resolution, Rhs};
pub use keymap::{Keymap, VimKeymap, VsCodeKeymap};
pub use registers::{GlobalMarks, Registers};
pub use view::{DocumentId, Editor, View, ViewId};
pub use view_option::{ViewOption, ViewOptionCommand};
