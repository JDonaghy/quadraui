//! Shared registers and global marks: state that outlives any one
//! [`crate::Document`], owned by [`crate::Editor`] and reachable by every
//! view and document it holds — vimcode keeps the same two stores on its
//! `Engine`, global across every buffer it has open
//! (`registers`/`global_marks` on `src/core/engine/mod.rs::Engine`).

use std::collections::HashMap;

use quadraui_text::{Pos, RegisterStore};

use crate::view::DocumentId;

/// A host's hook for a live clipboard register read — see
/// [`Registers::set_clipboard_source`].
pub type ClipboardSource = fn() -> Option<(String, bool)>;

/// [`quadraui_text::RegisterStore`] backed by a plain map — this crate's
/// own register store, owned by [`crate::Editor`] and threaded into every
/// [`crate::Keymap::handle_key`]/[`crate::Keymap::paste`] call
/// (`quadraui-vim`'s own grammar reads/writes it through
/// [`quadraui_vim::VimEngine::handle_key_mod_with_registers`]), so a yank
/// in one [`crate::View`] is already there for a paste in another, and a
/// host could swap in its own store (one that persists across process
/// restarts, say) without this crate's cooperation.
#[derive(Debug, Clone, Default)]
pub struct Registers {
    entries: HashMap<char, (String, bool)>,
    /// Host hook for the system/selection clipboard registers (`'+'`/
    /// `'*'`): called on every read of either instead of `entries`' own
    /// stored value, so a host with a real OS clipboard integration
    /// serves whatever another application just put there, synchronously
    /// — set once (e.g. at startup), not swapped per call.
    /// [`RegisterStore::set_register`] still updates `entries` for `'+'`/
    /// `'*'` regardless, so a read falls back to that mirror when this is
    /// `None` or returns `None` itself (no host clipboard configured, or
    /// the OS clipboard is momentarily unreadable).
    clipboard_source: Option<ClipboardSource>,
}

impl Registers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`Self::clipboard_source`] — see its own doc for when a read
    /// of `'+'`/`'*'` calls it instead of reading back `entries`' own
    /// mirror.
    pub fn set_clipboard_source(&mut self, source: ClipboardSource) {
        self.clipboard_source = Some(source);
    }
}

impl RegisterStore for Registers {
    fn get_register(&self, name: char) -> Option<(String, bool)> {
        if matches!(name, '+' | '*') {
            if let Some(live) = self.clipboard_source.and_then(|source| source()) {
                return Some(live);
            }
        }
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

    /// A host-set `'+'`/`'*'` source answers a read live, not whatever this
    /// engine last wrote — the fix for `"+p` only ever pasting back its own
    /// last write regardless of what another application copied since.
    #[test]
    fn a_live_clipboard_source_answers_plus_and_star_reads_instead_of_the_stored_mirror() {
        fn live() -> Option<(String, bool)> {
            Some(("from the OS clipboard".to_string(), false))
        }

        let mut regs = Registers::new();
        regs.set_register('+', "stale".to_string(), false);
        assert_eq!(regs.get_register('+'), Some(("stale".to_string(), false)));

        regs.set_clipboard_source(live);
        assert_eq!(
            regs.get_register('+'),
            Some(("from the OS clipboard".to_string(), false))
        );
        assert_eq!(
            regs.get_register('*'),
            Some(("from the OS clipboard".to_string(), false))
        );
        // An ordinary register is untouched by the source.
        regs.set_register('a', "hi".to_string(), false);
        assert_eq!(regs.get_register('a'), Some(("hi".to_string(), false)));
    }

    #[test]
    fn a_clipboard_source_returning_none_falls_back_to_the_stored_mirror() {
        fn empty() -> Option<(String, bool)> {
            None
        }

        let mut regs = Registers::new();
        regs.set_register('+', "mirrored".to_string(), false);
        regs.set_clipboard_source(empty);
        assert_eq!(
            regs.get_register('+'),
            Some(("mirrored".to_string(), false))
        );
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
