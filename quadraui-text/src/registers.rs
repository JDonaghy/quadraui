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

    /// Overwrites `name`'s content. A store that also implements
    /// [`set_register_blockwise`](Self::set_register_blockwise) clears
    /// `name`'s blockwise flag here, so the flag always describes the
    /// register's *current* content.
    fn set_register(&mut self, name: char, text: String, linewise: bool);

    /// Overwrites `name` with blockwise content (`:h blockwise-register`,
    /// a `Ctrl-V` yank/delete): `text` holds one block row per
    /// `\n`-separated line, and a put re-threads those rows column by
    /// column across consecutive buffer lines instead of inserting `text`
    /// as one run.
    ///
    /// The default stores `text` as charwise through
    /// [`set_register`](Self::set_register) and keeps no flag, so a store
    /// that doesn't override this pair still holds the block's text — it
    /// just pastes back charwise.
    fn set_register_blockwise(&mut self, name: char, text: String) {
        self.set_register(name, text, false);
    }

    /// Whether `name`'s current content was written by
    /// [`set_register_blockwise`](Self::set_register_blockwise) (and not
    /// overwritten by [`set_register`](Self::set_register) since). The
    /// default is always `false`.
    fn is_register_blockwise(&self, name: char) -> bool {
        let _ = name;
        false
    }
}

/// Forwards to `T`, so a `&mut dyn RegisterStore` trait object (the shape
/// an object-safe caller — a `Box<dyn Trait>` host's own adapter, say —
/// is stuck holding) can still be handed to a generic `fn foo<R:
/// RegisterStore>(reg: &mut R, ...)`: pass `&mut store` (a `&mut &mut dyn
/// RegisterStore`, which is `Sized` since the outer reference is, even
/// though the `dyn RegisterStore` it points to isn't) and `R` resolves to
/// `&mut dyn RegisterStore` through this impl instead of to the unsized
/// `dyn RegisterStore` itself.
impl<T: RegisterStore + ?Sized> RegisterStore for &mut T {
    fn get_register(&self, name: char) -> Option<(String, bool)> {
        (**self).get_register(name)
    }

    fn set_register(&mut self, name: char, text: String, linewise: bool) {
        (**self).set_register(name, text, linewise);
    }

    fn set_register_blockwise(&mut self, name: char, text: String) {
        (**self).set_register_blockwise(name, text);
    }

    fn is_register_blockwise(&self, name: char) -> bool {
        (**self).is_register_blockwise(name)
    }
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

    #[test]
    fn default_blockwise_write_falls_back_to_charwise_without_a_flag() {
        let mut store = MapStore::default();
        store.set_register_blockwise('a', "ab\ncd".to_string());
        assert_eq!(store.get_register('a'), Some(("ab\ncd".to_string(), false)));
        assert!(!store.is_register_blockwise('a'));
    }
}
