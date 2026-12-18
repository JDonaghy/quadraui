//! Marks, the jump list (`Ctrl-O`/`Ctrl-I`) and the change list (`g;`/`g,`)
//! — [`MarkTable`], [`VimEngine`](crate::VimEngine)'s own storage for every
//! mark name this crate resolves locally, plus [`TrackedBuffer`], the
//! [`TextBuffer`] decorator that lets [`MarkTable`] see every edit this
//! engine applies to its host's buffer without every operator/insert module
//! having to call back into it explicitly.
//!
//! `a`-`z`/`A`-`Z` are set by `m{char}` ([`MarkTable::set`]); `.`/`[`/`]`
//! are set automatically by [`MarkTable::record_edit`] after any edit;
//! `` ` ``/`'` (the "pcmark") and the jump list are maintained by
//! [`MarkTable::record_jump`]/[`MarkTable::jump_back`]/
//! [`MarkTable::jump_forward`]; `<`/`>` (the last Visual selection's bounds)
//! are plumbed through [`MarkTable::get`] but never written, since this
//! crate's Normal mode doesn't yet enter Visual mode
//! (`Mode::Visual(_) => Vec::new()` in
//! [`VimEngine::handle_key_mod_with_registers`](crate::VimEngine::handle_key_mod_with_registers)).
//! Every stored position shifts as edits happen through [`shift_pos_for_edit`],
//! the same [`Edit`]-driven algorithm `quadraui-editor`'s own
//! `Document::MarkSet::notify_edit` shifts its range marks by (ported here
//! rather than depended on, since `quadraui-editor` itself depends on this
//! crate) — [`VimEngine::notify_edit`](crate::VimEngine::notify_edit) reuses
//! the very same function to shift a host-originated edit's selections, so
//! there is exactly one position-shifting algorithm in this crate rather
//! than a second one per caller.

use std::collections::HashMap;

use quadraui_text::{Edit, EditError, Pos, Range, TextBuffer};

/// Vim's local marks (`m{a-z}`), global marks (`m{A-Z}`, tracked here too so
/// a single-document host sees them resolve without any wiring of its own —
/// see [`MarkTable::get`]), the automatic marks, the pcmark (`` ` ``/`'`)
/// and the jump/change lists — every piece of mark state one [`VimEngine`]
/// needs for one buffer.
///
/// [`VimEngine`]: crate::VimEngine
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MarkTable {
    /// `m{a-z}`/`m{A-Z}`.
    named: HashMap<char, Pos>,
    /// `` `. ``/`'.`: the position of the last change.
    change_mark: Option<Pos>,
    /// `` `[ ``/`'[`: the start of the last changed or yanked text.
    bracket_open: Option<Pos>,
    /// `` `] ``/`']`: the end of the last changed or yanked text.
    bracket_close: Option<Pos>,
    /// `` `< ``/`'<`: the start of the last Visual selection.
    visual_start: Option<Pos>,
    /// `` `> ``/`'>`: the end of the last Visual selection.
    visual_end: Option<Pos>,
    /// `` `` ``/`''`: the pcmark — where the cursor was before the most
    /// recent jump, toggled by every further jump (including a jump to
    /// this very mark: `:h ''`).
    last_jump_pos: Option<Pos>,
    /// The persistent jump list `Ctrl-O`/`Ctrl-I` walk, oldest first.
    jump_list: Vec<Pos>,
    /// Index into [`Self::jump_list`] the next `Ctrl-O` lands before and
    /// the next `Ctrl-I` lands after; equal to `jump_list.len()` at the
    /// "live" end (no backward navigation done yet).
    jump_list_pos: usize,
    /// Where the cursor was when this table was created — seeds the jump
    /// list the first time `Ctrl-O` is asked to go somewhere and no real
    /// jump has recorded one yet (`:h jumplist`'s startup-position case).
    startup_pos: Option<Pos>,
    /// The change list `g;`/`g,` walk, oldest first.
    change_list: Vec<Pos>,
    /// Index into [`Self::change_list`]; equal to `change_list.len()` at
    /// the live end, same convention as [`Self::jump_list_pos`].
    change_list_pos: usize,
}

/// Both lists are capped at this many entries, same as Neovim's own
/// `'tagstack'`-adjacent jump/change lists (`:h jumplist`).
const MAX_LIST_LEN: usize = 100;

impl MarkTable {
    /// A fresh table for a buffer whose cursor starts at `start`.
    pub(crate) fn new(start: Pos) -> Self {
        Self {
            startup_pos: Some(start),
            ..Self::default()
        }
    }

    /// `m{name}`: records the current cursor position under `name`. Only
    /// `a`-`z`/`A`-`Z` are valid mark names (`:h mark-motions`); any other
    /// character is ignored.
    pub(crate) fn set(&mut self, name: char, pos: Pos) {
        if name.is_ascii_alphabetic() {
            self.named.insert(name, pos);
        }
    }

    /// Resolves any mark name this table owns: `a`-`z`/`A`-`Z`, the
    /// automatic `.`/`[`/`]`/`<`/`>`, and the pcmark under either of its
    /// two spellings (`` ` ``/`'`). `^` (the last Insert-mode left
    /// position) isn't resolved here — [`crate::VimEngine`] already tracks
    /// it as `last_insert_left_pos`, so a caller reads that directly
    /// instead of this table growing a second copy of the same state.
    pub(crate) fn get(&self, name: char) -> Option<Pos> {
        match name {
            'a'..='z' | 'A'..='Z' => self.named.get(&name).copied(),
            '.' => self.change_mark,
            '[' => self.bracket_open,
            ']' => self.bracket_close,
            '<' => self.visual_start,
            '>' => self.visual_end,
            '`' | '\'' => self.last_jump_pos,
            _ => None,
        }
    }

    /// Records that a jump is about to move the cursor from `from` to a
    /// position on `dest_line`: unconditionally toggles the pcmark to
    /// `from` (`:h ''`), and — only when the jump actually changes line,
    /// matching real Neovim's `getjumplist()` for a same-line `` ` ``/`%`/
    /// `(`/`)` — appends `from` to the persistent jump list.
    pub(crate) fn record_jump(&mut self, from: Pos, dest_line: usize) {
        self.last_jump_pos = Some(from);
        if dest_line == from.line {
            return;
        }
        self.append_jump_entry(from);
    }

    fn append_jump_entry(&mut self, entry: Pos) {
        self.jump_list.truncate(self.jump_list_pos);
        if self.jump_list.last() == Some(&entry) {
            return;
        }
        self.jump_list.push(entry);
        if self.jump_list.len() > MAX_LIST_LEN {
            self.jump_list.remove(0);
        }
        self.jump_list_pos = self.jump_list.len();
    }

    /// `Ctrl-O`: the previous entry in the jump list, or `None` when
    /// already at the oldest one (including an empty, never-seeded list).
    pub(crate) fn jump_back(&mut self, current: Pos) -> Option<Pos> {
        self.seed_startup_entry(current);
        if self.jump_list_pos == self.jump_list.len() {
            if self.jump_list.is_empty() {
                return None;
            }
            if self.jump_list.last() != Some(&current) {
                self.jump_list.push(current);
                if self.jump_list.len() > MAX_LIST_LEN {
                    self.jump_list.remove(0);
                }
            }
            if self.jump_list.len() < 2 {
                return None;
            }
            self.jump_list_pos = self.jump_list.len() - 2;
            return self.jump_list.get(self.jump_list_pos).copied();
        }
        if self.jump_list_pos == 0 {
            return None;
        }
        self.jump_list_pos -= 1;
        self.jump_list.get(self.jump_list_pos).copied()
    }

    /// `Ctrl-I`: the next entry in the jump list, or `None` when already at
    /// the newest ("live") position.
    pub(crate) fn jump_forward(&mut self) -> Option<Pos> {
        if self.jump_list_pos + 1 >= self.jump_list.len() {
            return None;
        }
        self.jump_list_pos += 1;
        self.jump_list.get(self.jump_list_pos).copied()
    }

    /// Seeds the jump list with the startup position the first time
    /// `Ctrl-O` is asked to go somewhere and no real jump has recorded one
    /// yet — but only once the cursor has actually left the startup line;
    /// a line-changing-but-not-jump-worthy motion (`j`/`k`, even `20j`)
    /// still leaves a bare `Ctrl-O` able to return to where editing began.
    fn seed_startup_entry(&mut self, current: Pos) {
        if !self.jump_list.is_empty() {
            return;
        }
        if let Some(start) = self.startup_pos {
            if start.line != current.line {
                self.jump_list.push(start);
                self.jump_list_pos = self.jump_list.len();
            }
        }
    }

    /// Records that an edit's affected span is `open`..=`close` (inclusive,
    /// same as vim's `` `[ ``/`'[`/`` `] ``/`']` convention): sets `.`/`[`/
    /// `]` and pushes a change-list entry at `close`.
    pub(crate) fn record_edit(&mut self, open: Pos, close: Pos) {
        self.bracket_open = Some(open);
        self.bracket_close = Some(close);
        self.change_mark = Some(close);
        self.record_change(close);
    }

    /// Pushes `pos` onto the change list: a further change on the same
    /// line as the list's most recent entry replaces that entry rather
    /// than growing the list (`:h changelist` — Vim doesn't add a second
    /// entry for a second change to a line already at its head), and
    /// navigating with `g;`/`g,` before a new change truncates whatever
    /// was ahead of it, same as the jump list.
    fn record_change(&mut self, pos: Pos) {
        self.change_list.truncate(self.change_list_pos);
        if let Some(last) = self.change_list.last_mut() {
            if last.line == pos.line {
                *last = pos;
                self.change_list_pos = self.change_list.len();
                return;
            }
        }
        self.change_list.push(pos);
        if self.change_list.len() > MAX_LIST_LEN {
            self.change_list.remove(0);
        }
        self.change_list_pos = self.change_list.len();
    }

    /// `g;`: the previous (older) change-list entry, or `None` when the
    /// list is empty or already at the oldest entry.
    pub(crate) fn change_back(&mut self) -> Option<Pos> {
        if self.change_list_pos == 0 {
            return None;
        }
        self.change_list_pos -= 1;
        self.change_list.get(self.change_list_pos).copied()
    }

    /// `g,`: the next (newer) change-list entry, or `None` when the list
    /// is empty or already at the newest entry.
    pub(crate) fn change_forward(&mut self) -> Option<Pos> {
        if self.change_list.is_empty() || self.change_list_pos + 1 >= self.change_list.len() {
            return None;
        }
        self.change_list_pos += 1;
        self.change_list.get(self.change_list_pos).copied()
    }

    /// Shifts every position this table holds for `edit`, the same `Edit`
    /// just applied to the buffer it's anchored to — see
    /// [`shift_pos_for_edit`].
    ///
    /// A named (`a`-`z`/`A`-`Z`) mark a `Delete` range wholly covers is
    /// dropped outright (`:h mark-motions`: deleting the text a mark sits
    /// in deletes the mark), unlike every other position this table
    /// holds — the automatic marks, the pcmark, and the jump/change
    /// lists all collapse to the deletion's start instead, same as
    /// `quadraui-editor`'s own `MarkSet` (a decoration anchored to a span
    /// of text stays alive, pinned to a point, rather than vanishing out
    /// from under a caller still holding its id).
    pub(crate) fn notify_edit(&mut self, edit: &Edit) {
        if let Edit::Delete { range } = edit {
            self.named.retain(|_, pos| {
                let deleted = *pos >= range.start && *pos < range.end;
                if !deleted {
                    *pos = shift_pos_for_delete(*pos, *range);
                }
                !deleted
            });
        } else {
            for pos in self.named.values_mut() {
                *pos = shift_pos_for_edit(*pos, edit);
            }
        }
        for p in [
            &mut self.change_mark,
            &mut self.bracket_open,
            &mut self.bracket_close,
            &mut self.visual_start,
            &mut self.visual_end,
            &mut self.last_jump_pos,
            &mut self.startup_pos,
        ]
        .into_iter()
        .flatten()
        {
            *p = shift_pos_for_edit(*p, edit);
        }
        for pos in self.jump_list.iter_mut().chain(self.change_list.iter_mut()) {
            *pos = shift_pos_for_edit(*pos, edit);
        }
    }
}

/// `pos`'s position after `edit` — the same positional math
/// `quadraui-editor`'s `Document::MarkSet::notify_edit` shifts a range
/// mark's start/end by, ported here since this crate can't depend on that
/// one (`quadraui-editor` depends on `quadraui-vim`, not the other way
/// round). [`crate::VimEngine::notify_edit`] and [`MarkTable::notify_edit`]
/// both shift every position they own through this one function, so
/// there's a single place that knows how an `Edit` moves a `Pos`.
pub(crate) fn shift_pos_for_edit(pos: Pos, edit: &Edit) -> Pos {
    match edit {
        Edit::Insert { pos: at, text } => shift_pos_for_insert(pos, *at, text),
        Edit::Delete { range } => shift_pos_for_delete(pos, *range),
        // `Edit` is `#[non_exhaustive]`: a variant this crate doesn't yet
        // know how to shift a position for leaves it where it was, rather
        // than guessing.
        _ => pos,
    }
}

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

/// The position `edit` ends at: just past the last character `edit`
/// inserted or (for a `Delete`) the point it collapsed to — used by
/// [`edit_bracket_marks`] to compute `` `] ``/`']`'s position without
/// needing a `TextBuffer` to measure a previous line's length against.
fn end_of_insert(at: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(idx) => {
            let lines_crossed = text[..idx].matches('\n').count() + 1;
            let last_line_len = text[idx + 1..].chars().count();
            Pos::new(at.line + lines_crossed, last_line_len)
        }
        None => Pos::new(at.line, at.col + text.chars().count()),
    }
}

/// `` `[ ``/`'[`'s and `` `] ``/`']`'s positions for `edit`: the start and
/// (inclusive) end of what it just inserted, or the collapse point for a
/// deletion.
///
/// An insert text starting with `\n` (how a linewise put after the
/// buffer's last line, or `o`, routes a whole-line insert through a
/// single-line `Edit::Insert`) opens on the first column of the line
/// right after `pos` rather than `pos` itself — that leading newline is
/// only there to terminate the line `pos` sits on, so the inserted
/// content vim's own `` `[ `` names starts past it.
///
/// Never crosses a line boundary stepping `` `] `` back from an insert's
/// one-past-the-end position onto the previous line's last column — a
/// buffer-free approximation of vim's own rule, which does; `` `] ``
/// after an insert landing at column 0 of a line the insert didn't itself
/// just open is this function's own, listed deviation.
pub(crate) fn edit_bracket_marks(edit: &Edit) -> (Pos, Pos) {
    match edit {
        Edit::Insert { pos, text } if text.is_empty() => (*pos, *pos),
        Edit::Insert { pos, text } => {
            let open = match text.strip_prefix('\n') {
                Some(_) => Pos::new(pos.line + 1, 0),
                None => *pos,
            };
            let end = end_of_insert(*pos, text);
            let close = if end.col > 0 {
                Pos::new(end.line, end.col - 1)
            } else {
                end
            };
            (open, close)
        }
        Edit::Delete { range } => (range.start, range.start),
        _ => (Pos::default(), Pos::default()),
    }
}

/// A [`TextBuffer`] decorator that forwards every read/write to `inner`,
/// recording each successfully-applied [`Edit`] into `applied` — so
/// [`crate::VimEngine::handle_key_mod_with_registers`] can shift
/// [`MarkTable`] (and set the automatic marks/change list) for whatever
/// edits just happened, no matter which module (`operator`, `insert`, …)
/// made them, without any of those modules calling back into this one.
pub(crate) struct TrackedBuffer<'a, B: TextBuffer> {
    inner: &'a mut B,
    applied: &'a mut Vec<Edit>,
}

impl<'a, B: TextBuffer> TrackedBuffer<'a, B> {
    pub(crate) fn new(inner: &'a mut B, applied: &'a mut Vec<Edit>) -> Self {
        Self { inner, applied }
    }
}

impl<B: TextBuffer> TextBuffer for TrackedBuffer<'_, B> {
    fn line_count(&self) -> usize {
        self.inner.line_count()
    }

    fn line(&self, index: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.inner.line(index)
    }

    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        let recorded = edit.clone();
        self.inner.apply(edit)?;
        self.applied.push(recorded);
        Ok(())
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
    fn mark_below_an_inserted_line_shifts_down_one_line() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(2, 1));
        marks.notify_edit(&Edit::insert(pos(0, 0), "x\n"));
        assert_eq!(marks.get('a'), Some(pos(3, 1)));
    }

    #[test]
    fn mark_inside_a_deleted_range_is_dropped() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 3));
        marks.notify_edit(&Edit::delete(range((0, 1), (0, 5))));
        assert_eq!(marks.get('a'), None);
    }

    #[test]
    fn mark_at_the_very_start_of_a_deleted_range_is_also_dropped() {
        // `dd` on the line a mark sits on deletes that whole line's range
        // (including its start, where the mark may sit) — unlike the
        // automatic marks/jump-change lists, a named mark doesn't survive
        // collapsed to the deletion point.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 0));
        marks.notify_edit(&Edit::delete(range((1, 0), (2, 0))));
        assert_eq!(marks.get('a'), None);
    }

    #[test]
    fn mark_wholly_before_an_edit_is_untouched() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 0));
        marks.notify_edit(&Edit::delete(range((0, 5), (0, 8))));
        assert_eq!(marks.get('a'), Some(pos(0, 0)));
    }

    #[test]
    fn unset_mark_resolves_to_none() {
        let marks = MarkTable::new(pos(0, 0));
        assert_eq!(marks.get('z'), None);
    }

    #[test]
    fn only_ascii_letters_are_settable_mark_names() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('.', pos(1, 1));
        assert_eq!(marks.get('.'), None);
    }

    #[test]
    fn record_edit_sets_bracket_and_change_marks() {
        let mut marks = MarkTable::new(pos(0, 0));
        let (open, close) = edit_bracket_marks(&Edit::insert(pos(0, 0), "hi"));
        marks.record_edit(open, close);
        assert_eq!(marks.get('['), Some(pos(0, 0)));
        assert_eq!(marks.get(']'), Some(pos(0, 1)));
        assert_eq!(marks.get('.'), Some(pos(0, 1)));
    }

    #[test]
    fn a_jump_toggles_the_pcmark() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 2);
        assert_eq!(marks.get('\''), Some(pos(0, 0)));
        marks.record_jump(pos(2, 0), 0);
        assert_eq!(marks.get('`'), Some(pos(2, 0)));
    }

    #[test]
    fn same_line_jump_updates_pcmark_but_not_the_jump_list() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 5), 0);
        assert_eq!(marks.get('\''), Some(pos(0, 5)));
        assert_eq!(marks.jump_back(pos(0, 2)), None);
    }

    #[test]
    fn jump_back_and_forward_walk_the_list() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 1);
        marks.record_jump(pos(1, 0), 2);
        assert_eq!(marks.jump_back(pos(2, 0)), Some(pos(1, 0)));
        assert_eq!(marks.jump_back(pos(1, 0)), Some(pos(0, 0)));
        assert_eq!(marks.jump_back(pos(0, 0)), None);
        assert_eq!(marks.jump_forward(), Some(pos(1, 0)));
        assert_eq!(marks.jump_forward(), Some(pos(2, 0)));
        assert_eq!(marks.jump_forward(), None);
    }

    #[test]
    fn jump_back_seeds_the_startup_position_once_the_line_has_moved() {
        let mut marks = MarkTable::new(pos(0, 0));
        // No real jump recorded yet, but 20 plain `j`s left the startup
        // line — `Ctrl-O` should still return to where editing began.
        assert_eq!(marks.jump_back(pos(20, 0)), Some(pos(0, 0)));
    }

    #[test]
    fn jump_back_does_not_seed_when_still_on_the_startup_line() {
        let mut marks = MarkTable::new(pos(0, 0));
        assert_eq!(marks.jump_back(pos(0, 5)), None);
    }

    #[test]
    fn change_list_replaces_a_second_change_on_the_same_line() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_edit(pos(0, 0), pos(0, 0));
        marks.record_edit(pos(0, 3), pos(0, 3));
        assert_eq!(marks.change_back(), Some(pos(0, 3)));
        assert_eq!(marks.change_back(), None);
    }

    #[test]
    fn change_list_walks_back_and_forward_across_lines() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_edit(pos(0, 0), pos(0, 0));
        marks.record_edit(pos(2, 0), pos(2, 0));
        assert_eq!(marks.change_back(), Some(pos(2, 0)));
        assert_eq!(marks.change_back(), Some(pos(0, 0)));
        assert_eq!(marks.change_back(), None);
        assert_eq!(marks.change_forward(), Some(pos(2, 0)));
    }

    #[test]
    fn tracked_buffer_forwards_reads_and_records_successful_edits() {
        use quadraui_text::VecBuffer;
        let mut buf = VecBuffer::from_text("ab");
        let mut applied = Vec::new();
        let mut tracked = TrackedBuffer::new(&mut buf, &mut applied);
        assert_eq!(tracked.line_count(), 1);
        tracked
            .apply(Edit::insert(pos(0, 0), "x"))
            .expect("insert within bounds");
        assert_eq!(applied, vec![Edit::insert(pos(0, 0), "x")]);
        assert_eq!(buf.text(), "xab");
    }

    #[test]
    fn tracked_buffer_does_not_record_a_failed_edit() {
        use quadraui_text::VecBuffer;
        let mut buf = VecBuffer::from_text("ab");
        let mut applied = Vec::new();
        let mut tracked = TrackedBuffer::new(&mut buf, &mut applied);
        assert!(tracked.apply(Edit::insert(pos(5, 0), "x")).is_err());
        assert!(applied.is_empty());
    }
}
