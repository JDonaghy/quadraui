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

pub mod document;
pub mod host;
pub mod keymap;
pub mod registers;
pub mod view;

pub use document::{Document, MarkId, MarkSet, RopeBuffer, UndoKind};
pub use host::EditorHost;
pub use keymap::{Keymap, VimKeymap, VsCodeKeymap};
pub use registers::{GlobalMarks, Registers};
pub use view::{DocumentId, Editor, View, ViewId};
