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

pub use document::{Document, MarkId, MarkSet, RopeBuffer, UndoKind};
