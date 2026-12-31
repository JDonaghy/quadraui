//! [`MarkSet`]: range marks (used for highlight groups, and anything else
//! an editor layer wants anchored to a moving span of text) that shift as
//! the document is edited.
//!
//! A mark's range shifts by [`MarkSet::notify_edit`], driven by the same
//! [`Edit`] the document applied to its buffer. This is a separate call
//! (rather than something [`crate::Document::apply`] does unconditionally
//! to a private field) so a *host*-originated edit — one applied directly
//! to a buffer this `MarkSet` doesn't own, bypassing `Document::apply`
//! entirely — can still keep marks in sync by calling it directly.

use quadraui_text::{Edit, Pos, Range};
use std::collections::HashMap;

/// Opaque id for one mark in a [`MarkSet`], unique within the set that
/// minted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MarkId(u64);

/// One range mark: a span of text plus the highlight group name painting
/// it, if any. `hl_group` is an opaque name (resolved against a host's own
/// theme, same as [`quadraui_text::Effect`]'s own host-resolves-it
/// convention) rather than a colour, so this crate stays UI-free.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub range: Range,
    pub hl_group: Option<String>,
}

/// Every mark anchored to one [`crate::Document`]'s buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkSet {
    marks: HashMap<MarkId, Mark>,
    next_id: u64,
}

impl MarkSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a mark over `range`, optionally painted with `hl_group`.
    pub fn insert(&mut self, range: Range, hl_group: Option<String>) -> MarkId {
        let id = MarkId(self.next_id);
        self.next_id += 1;
        self.marks.insert(id, Mark { range, hl_group });
        id
    }

    pub fn get(&self, id: MarkId) -> Option<&Mark> {
        self.marks.get(&id)
    }

    pub fn remove(&mut self, id: MarkId) -> Option<Mark> {
        self.marks.remove(&id)
    }

    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (MarkId, &Mark)> {
        self.marks.iter().map(|(id, mark)| (*id, mark))
    }

    /// Shifts every mark's range for `edit`, the same [`Edit`] just applied
    /// to the buffer this `MarkSet` is anchored to.
    ///
    /// A mark whose range falls entirely before the edit is untouched; one
    /// entirely after it moves by the edit's size; one a `Delete` range
    /// cuts through collapses to the deletion's start rather than being
    /// removed outright — it keeps existing (as a zero-width mark at that
    /// point) so a caller never has to handle a mark disappearing out from
    /// under a held [`MarkId`].
    pub fn notify_edit(&mut self, edit: &Edit) {
        for mark in self.marks.values_mut() {
            mark.range = shift_range_for_edit(mark.range, edit);
        }
    }

    /// Replaces this set's marks with `snapshot`'s own — [`crate::Document`]
    /// undo/redo's own path, rather than a plain assignment of the cloned
    /// `MarkSet` a jump to an older/newer snapshot carries.
    ///
    /// `next_id` only ever moves forward: it becomes
    /// `max(self.next_id, snapshot.next_id)`, never `snapshot.next_id`
    /// outright. An id minted after `snapshot` was taken (by an edit this
    /// jump undoes, or by a mark set outside the undo group the jump
    /// crosses) stays retired even though the mark it named is gone from
    /// the restored set — so [`Self::insert`] can never hand that id back
    /// out and have it alias a mark some other caller (a host's highlight,
    /// `crate::ex`'s own `ExState::named_marks`) still holds under it.
    pub fn restore(&mut self, snapshot: MarkSet) {
        let next_id = self.next_id.max(snapshot.next_id);
        self.marks = snapshot.marks;
        self.next_id = next_id;
    }
}

fn shift_range_for_edit(range: Range, edit: &Edit) -> Range {
    let start = shift_pos_for_edit(range.start, edit);
    let end = shift_pos_for_edit(range.end, edit);
    Range::new(start, end)
}

/// `pos`'s position after `edit` — the same positional math
/// [`MarkSet::notify_edit`] shifts a mark's range by, reused by
/// `crate::view` to re-map every other open view's selections onto the
/// same point in the edited text (anchor and head shifted independently,
/// never through [`Range::new`], so a reversed selection doesn't have its
/// ends swapped).
pub(crate) fn shift_pos_for_edit(pos: Pos, edit: &Edit) -> Pos {
    match edit {
        Edit::Insert { pos: at, text } => shift_pos_for_insert(pos, *at, text),
        Edit::Delete { range } => shift_pos_for_delete(pos, *range),
        // `Edit` is `#[non_exhaustive]`: an edit variant this crate doesn't
        // yet know how to shift a position for leaves every mark where it
        // was, rather than guessing.
        _ => pos,
    }
}

/// `pos`'s position after inserting `text` at `at`.
fn shift_pos_for_insert(pos: Pos, at: Pos, text: &str) -> Pos {
    if pos < at {
        return pos;
    }
    let mut parts = text.split('\n');
    let first_len = parts.next().map_or(0, |s| s.chars().count());
    let mut added_lines = 0usize;
    let mut last_len = first_len;
    for part in parts {
        added_lines += 1;
        last_len = part.chars().count();
    }
    if pos.line == at.line {
        if added_lines == 0 {
            Pos::new(pos.line, pos.col + first_len)
        } else {
            Pos::new(pos.line + added_lines, last_len + (pos.col - at.col))
        }
    } else {
        Pos::new(pos.line + added_lines, pos.col)
    }
}

/// `pos`'s position after deleting `range`. A position strictly inside
/// `range` collapses to `range.start`.
fn shift_pos_for_delete(pos: Pos, range: Range) -> Pos {
    let Range { start, end } = range;
    if pos <= start {
        return pos;
    }
    if pos < end {
        return start;
    }
    if pos.line > end.line {
        Pos::new(pos.line - (end.line - start.line), pos.col)
    } else {
        Pos::new(start.line, start.col + (pos.col - end.col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(pos(a.0, a.1), pos(b.0, b.1))
    }

    #[test]
    fn insert_before_mark_shifts_it_right() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((0, 5), (0, 8)), Some("Comment".into()));
        marks.notify_edit(&Edit::insert(pos(0, 0), "ab"));
        assert_eq!(marks.get(id).unwrap().range, range((0, 7), (0, 10)));
    }

    #[test]
    fn insert_after_mark_leaves_it_untouched() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((0, 1), (0, 3)), None);
        marks.notify_edit(&Edit::insert(pos(0, 10), "ab"));
        assert_eq!(marks.get(id).unwrap().range, range((0, 1), (0, 3)));
    }

    #[test]
    fn multiline_insert_shifts_marks_on_later_lines_down() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((2, 0), (2, 3)), None);
        marks.notify_edit(&Edit::insert(pos(0, 0), "a\nb\n"));
        assert_eq!(marks.get(id).unwrap().range, range((4, 0), (4, 3)));
    }

    #[test]
    fn delete_before_mark_shifts_it_left() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((0, 10), (0, 13)), None);
        marks.notify_edit(&Edit::delete(range((0, 0), (0, 5))));
        assert_eq!(marks.get(id).unwrap().range, range((0, 5), (0, 8)));
    }

    #[test]
    fn delete_spanning_a_mark_collapses_it_to_the_deletion_point() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((0, 5), (0, 8)), None);
        marks.notify_edit(&Edit::delete(range((0, 2), (0, 20))));
        assert_eq!(marks.get(id).unwrap().range, range((0, 2), (0, 2)));
    }

    #[test]
    fn delete_merging_lines_shifts_a_mark_on_a_later_line() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((2, 1), (2, 4)), None);
        marks.notify_edit(&Edit::delete(range((0, 5), (1, 0))));
        assert_eq!(marks.get(id).unwrap().range, range((1, 1), (1, 4)));
    }

    #[test]
    fn mark_wholly_before_an_edit_is_untouched() {
        let mut marks = MarkSet::new();
        let id = marks.insert(range((0, 0), (0, 2)), None);
        marks.notify_edit(&Edit::delete(range((0, 5), (0, 8))));
        assert_eq!(marks.get(id).unwrap().range, range((0, 0), (0, 2)));
    }

    #[test]
    fn restore_never_lets_next_id_move_backward() {
        // Mirrors `crate::Document::restore` jumping back to a snapshot
        // taken before a mark a caller still holds an id for was created.
        let mut marks = MarkSet::new();
        let snapshot = marks.clone(); // next_id == 0, no marks.
        let stale_id = marks.insert(range((0, 0), (0, 1)), None); // next_id -> 1.

        marks.restore(snapshot);

        // The restored set has no marks (the snapshot predates the one
        // above), so the id the caller is still holding doesn't resolve...
        assert!(marks.get(stale_id).is_none());
        // ...but a new mark never reuses that id, so a caller holding
        // `stale_id` under some other name can never have it start
        // resolving to an unrelated mark this inserts next.
        let new_id = marks.insert(range((0, 2), (0, 3)), None);
        assert_ne!(new_id, stale_id);
    }

    #[test]
    fn restore_still_moves_next_id_forward_when_the_snapshot_is_newer() {
        // A redo (or any jump to a snapshot taken later) should still pick
        // up that snapshot's higher `next_id`, not get stuck behind it.
        let mut marks = MarkSet::new();
        let mut newer = marks.clone();
        newer.insert(range((0, 0), (0, 1)), None);
        newer.insert(range((0, 2), (0, 3)), None); // newer.next_id == 2.

        marks.restore(newer.clone());
        assert_eq!(marks, newer);
        let next = marks.insert(range((0, 4), (0, 5)), None);
        assert_eq!(next, MarkId(2));
    }
}
