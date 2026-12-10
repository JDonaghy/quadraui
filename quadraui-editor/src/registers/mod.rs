//! Shared registers and global marks: state that outlives any one
//! [`crate::Document`], owned by [`crate::Editor`] and reachable by every
//! view and document it holds — vimcode keeps the same two stores on its
//! `Engine`, global across every buffer it has open
//! (`registers`/`global_marks` on `src/core/engine/mod.rs::Engine`).

use std::collections::HashMap;

use quadraui_text::{Pos, RegisterStore};

use crate::view::DocumentId;

/// [`quadraui_text::RegisterStore`] backed by a plain map — this crate's
/// own register store, owned by [`crate::Editor`]. `quadraui-vim`'s
/// operator grammar (not yet implemented — see that crate's own docs)
/// reads/writes through the [`RegisterStore`] trait, not this type
/// directly, so a host could swap in its own store (one that persists
/// across process restarts, say) without this crate's cooperation.
#[derive(Debug, Clone, Default)]
pub struct Registers {
    entries: HashMap<char, (String, bool)>,
}

impl Registers {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RegisterStore for Registers {
    fn get_register(&self, name: char) -> Option<(String, bool)> {
        self.entries.get(&name).cloned()
    }

    fn set_register(&mut self, name: char, text: String, linewise: bool) {
        self.entries.insert(name, (text, linewise));
    }
}

/// Vim's global (uppercase, `'A'`-`'Z'`) marks: a position that can name a
/// file other than the one currently open, unlike a [`crate::Document`]'s
/// own local marks (`crate::document::MarkSet`), which are anchored to one
/// document's buffer. `doc` is `None` when the mark was set in a document
/// not tracked by any [`crate::Editor`] — e.g. recorded before this crate
/// owned it, or restored from a session file naming a file not currently
/// open.
#[derive(Debug, Clone, Default)]
pub struct GlobalMarks {
    marks: HashMap<char, (Option<DocumentId>, Pos)>,
}

impl GlobalMarks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: char, doc: Option<DocumentId>, pos: Pos) {
        self.marks.insert(name, (doc, pos));
    }

    pub fn get(&self, name: char) -> Option<(Option<DocumentId>, Pos)> {
        self.marks.get(&name).copied()
    }

    pub fn remove(&mut self, name: char) -> Option<(Option<DocumentId>, Pos)> {
        self.marks.remove(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_round_trip_through_the_register_store_trait() {
        let mut regs = Registers::new();
        assert_eq!(regs.get_register('a'), None);
        regs.set_register('a', "hi".to_string(), false);
        assert_eq!(regs.get_register('a'), Some(("hi".to_string(), false)));
    }

    #[test]
    fn global_marks_round_trip_and_remove() {
        let mut marks = GlobalMarks::new();
        marks.set('A', Some(DocumentId(0)), Pos::new(3, 1));
        assert_eq!(marks.get('A'), Some((Some(DocumentId(0)), Pos::new(3, 1))));
        assert_eq!(
            marks.remove('A'),
            Some((Some(DocumentId(0)), Pos::new(3, 1)))
        );
        assert_eq!(marks.get('A'), None);
    }
}
