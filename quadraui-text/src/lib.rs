//! Shared `TextBuffer` / `Edit` / `Pos` / `Range` / `Selections` / `Key` /
//! `Effect` seam for quadraui's editor layers.
//!
//! This crate is deliberately tiny and UI-free: it has no backend
//! dependency, no rendering, no key-binding tables. It exists so the vim
//! engine, a VS Code keymap, and an editor core all program against the
//! same buffer and selection model instead of each inventing its own —
//! the same model vimcode already maps VS Code's own selections onto
//! (`Mode::Visual*`), so switching which keymap drives a buffer at runtime
//! preserves cursor and selection state.
//!
//! # Example
//!
//! Drives the reference [`VecBuffer`] through a few [`Edit`]s and builds a
//! multi-selection over the result:
//!
//! ```
//! use quadraui_text::{Edit, Pos, Range, Selection, Selections, TextBuffer, VecBuffer};
//!
//! let mut buf = VecBuffer::from_text("hello world");
//!
//! // Delete "world", then insert "there" in its place.
//! buf.apply(Edit::delete(Range::new(Pos::new(0, 6), Pos::new(0, 11))))
//!     .unwrap();
//! buf.apply(Edit::insert(Pos::new(0, 6), "there")).unwrap();
//! assert_eq!(buf.text(), "hello there");
//!
//! // A multi-cursor selection: one cursor after "hello", one at the end.
//! let mut sels = Selections::cursor(Pos::new(0, 5));
//! sels.push(Selection::cursor(Pos::new(0, 11)));
//! assert_eq!(sels.len(), 2);
//! assert!(sels.iter().all(Selection::is_cursor));
//! ```

mod buffer;
mod edit;
mod effect;
mod key;
mod pos;
mod reference;
mod registers;
mod selection;

pub use buffer::{next_grapheme_col, prev_grapheme_col, TextBuffer};
pub use edit::{Edit, EditError};
pub use effect::{CommandId, Effect, FoldAction, KeyOutcome, ModeId};
pub use key::{Key, Modifiers, NamedKey};
pub use pos::{Pos, Range};
pub use reference::VecBuffer;
pub use registers::RegisterStore;
pub use selection::{Selection, Selections};
