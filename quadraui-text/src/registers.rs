//! `RegisterStore`: the seam an editor engine reads/writes named registers
//! through, independent of where they're actually kept.
//!
//! Vim keeps registers global across every buffer it has open (`:h
//! registers`), not per-document — so this trait is implemented by
//! whatever owns that lifetime (an editor's top-level state), not by
//! [`crate::TextBuffer`] or a document type. An engine that supports
//! registers takes `&mut impl RegisterStore` alongside its buffer and
//! selections, the same way it already takes a host context.

/// Named-register get/set, with the `linewise` flag Vim's own registers
/// carry (`:h linewise`) — a register holding `yy`'d whole line(s) pastes
/// differently (as new line(s) above/below the cursor) than one holding a
/// `yw`'d char span (pasted inline at the cursor).
pub trait RegisterStore {
    /// `name`'s current content, or `None` if it has never been set.
    fn get_register(&self, name: char) -> Option<(String, bool)>;

    /// Overwrites `name`'s content.
    fn set_register(&mut self, name: char, text: String, linewise: bool);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MapStore(HashMap<char, (String, bool)>);

    impl RegisterStore for MapStore {
        fn get_register(&self, name: char) -> Option<(String, bool)> {
            self.0.get(&name).cloned()
        }

        fn set_register(&mut self, name: char, text: String, linewise: bool) {
            self.0.insert(name, (text, linewise));
        }
    }

    #[test]
    fn unset_register_reads_back_empty() {
        let store = MapStore::default();
        assert_eq!(store.get_register('a'), None);
    }

    #[test]
    fn set_register_round_trips_text_and_linewise_flag() {
        let mut store = MapStore::default();
        store.set_register('a', "hello\n".to_string(), true);
        assert_eq!(store.get_register('a'), Some(("hello\n".to_string(), true)));
    }
}
