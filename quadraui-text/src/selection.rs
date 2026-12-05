//! Selections: the model both VS Code's selections and vim's Visual modes
//! map onto, so swapping which keymap drives a buffer preserves cursor and
//! selection state instead of each engine owning an incompatible model.

use crate::pos::{Pos, Range};

/// One selection: an `anchor` (where the selection started) and a `head`
/// (the end the cursor is currently at, and the end further input moves).
///
/// A collapsed selection (`anchor == head`) is a plain cursor. `anchor` and
/// `head` are kept in input order, not sorted — extending a selection left
/// vs. right needs to know which end `head` currently is; use
/// [`Selection::range`] to normalise for a buffer operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub const fn new(anchor: Pos, head: Pos) -> Self {
        Self { anchor, head }
    }

    /// A collapsed selection (a cursor) at `pos`.
    pub const fn cursor(pos: Pos) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn is_cursor(&self) -> bool {
        self.anchor == self.head
    }

    /// Whether `head` is before `anchor` — the selection was extended
    /// "backwards" from where it started.
    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// Normalised `[start, end)` span, regardless of which end `head` is.
    pub fn range(&self) -> Range {
        Range::new(self.anchor, self.head)
    }

    /// Collapses this selection to a cursor at its `head`, discarding the
    /// `anchor` — e.g. moving off a selection with an arrow key.
    pub fn collapse_to_head(&self) -> Self {
        Self::cursor(self.head)
    }
}

/// A primary selection plus zero or more extra selections (multi-cursor),
/// each independently an `{anchor, head}` pair.
///
/// Always holds at least one selection; there is no "no selection" state —
/// an editor with nothing explicitly selected still has a primary cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selections {
    items: Vec<Selection>,
    primary: usize,
}

impl Selections {
    /// A single selection, which becomes the primary.
    pub fn single(selection: Selection) -> Self {
        Self {
            items: vec![selection],
            primary: 0,
        }
    }

    /// A single cursor at `pos`.
    pub fn cursor(pos: Pos) -> Self {
        Self::single(Selection::cursor(pos))
    }

    pub fn primary(&self) -> &Selection {
        &self.items[self.primary]
    }

    pub fn primary_index(&self) -> usize {
        self.primary
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Always `false`: a `Selections` never holds zero selections.
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn iter(&self) -> impl Iterator<Item = &Selection> {
        self.items.iter()
    }

    pub fn as_slice(&self) -> &[Selection] {
        &self.items
    }

    /// Adds an extra selection and returns its index.
    pub fn push(&mut self, selection: Selection) -> usize {
        self.items.push(selection);
        self.items.len() - 1
    }

    /// Marks the selection at `index` as primary.
    ///
    /// # Panics
    /// Panics if `index` is out of bounds.
    pub fn set_primary(&mut self, index: usize) {
        assert!(index < self.items.len(), "selection index out of bounds");
        self.primary = index;
    }

    /// Drops every selection except the primary one, which becomes the
    /// sole (and so primary) remaining selection — e.g. `Escape` collapsing
    /// a multi-cursor edit back to one cursor.
    pub fn retain_primary_only(&mut self) {
        let kept = self.items[self.primary];
        self.items = vec![kept];
        self.primary = 0;
    }

    /// Replaces every selection's value by applying `f`, keeping the same
    /// count and the same primary index — e.g. shifting every cursor one
    /// position after an edit lands before it.
    pub fn map(&mut self, mut f: impl FnMut(Selection) -> Selection) {
        for item in &mut self.items {
            *item = f(*item);
        }
    }
}

impl Default for Selections {
    /// A single cursor at `Pos::default()` (line 0, col 0).
    fn default() -> Self {
        Self::cursor(Pos::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_is_collapsed() {
        let sel = Selection::cursor(Pos::new(1, 2));
        assert!(sel.is_cursor());
        assert!(sel.range().is_empty());
    }

    #[test]
    fn range_normalises_reversed_selection() {
        let sel = Selection::new(Pos::new(2, 0), Pos::new(0, 0));
        assert!(sel.is_reversed());
        let r = sel.range();
        assert_eq!(r.start, Pos::new(0, 0));
        assert_eq!(r.end, Pos::new(2, 0));
    }

    #[test]
    fn selections_always_has_a_primary() {
        let sels = Selections::cursor(Pos::new(0, 0));
        assert_eq!(sels.len(), 1);
        assert!(!sels.is_empty());
        assert_eq!(sels.primary(), &Selection::cursor(Pos::new(0, 0)));
    }

    #[test]
    fn selections_push_and_set_primary() {
        let mut sels = Selections::cursor(Pos::new(0, 0));
        let idx = sels.push(Selection::cursor(Pos::new(1, 0)));
        assert_eq!(sels.len(), 2);
        sels.set_primary(idx);
        assert_eq!(sels.primary_index(), idx);
        assert_eq!(sels.primary(), &Selection::cursor(Pos::new(1, 0)));
    }

    #[test]
    fn retain_primary_only_drops_extras() {
        let mut sels = Selections::cursor(Pos::new(0, 0));
        sels.push(Selection::cursor(Pos::new(1, 0)));
        sels.set_primary(1);
        sels.retain_primary_only();
        assert_eq!(sels.len(), 1);
        assert_eq!(sels.primary(), &Selection::cursor(Pos::new(1, 0)));
    }

    #[test]
    fn map_updates_every_selection() {
        let mut sels = Selections::cursor(Pos::new(0, 0));
        sels.push(Selection::cursor(Pos::new(0, 3)));
        sels.map(|sel| Selection::cursor(Pos::new(sel.head.line, sel.head.col + 1)));
        let cols: Vec<usize> = sels.iter().map(|s| s.head.col).collect();
        assert_eq!(cols, vec![1, 4]);
    }
}
