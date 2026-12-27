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
//!
//! A named mark (`a`-`z`/`A`-`Z`) and every jump-list entry carry the
//! document identity ([`VimEngine::document_id`](crate::VimEngine::document_id))
//! that was current when they were set, alongside their [`Pos`]. An
//! uppercase mark (`A`-`Z`) is global — one entry per letter, regardless of
//! which document is open — and a jump-list entry or an uppercase mark
//! recorded while a *different* document was open than the one open now
//! names a document other than the current one, which
//! [`VimEngine::jump_to_mark`](crate::VimEngine::jump_to_mark)/
//! [`VimEngine::jump_list_navigate`] read back to decide between moving the
//! cursor locally and asking the host to switch documents first
//! ([`quadraui_text::Effect::Jump`]'s own `file` field). A lowercase mark
//! (`a`-`z`) is buffer-local the way Vim's own is: each document keeps its
//! own `a`-`z`, so [`MarkTable::set`]/[`MarkTable::get_with_doc`] key it by
//! name *and* document — setting `a` in one document never overwrites, or
//! is visible from, `a` in another.
//!
//! Every stored position shifts as edits happen through [`ShiftPos`], the
//! one position-shifting algorithm in this crate (mirroring
//! `quadraui-editor`'s own `Document::MarkSet::notify_edit`, which shifts
//! its range marks by the same algorithm) —
//! [`VimEngine::notify_edit`](crate::VimEngine::notify_edit) reuses it to
//! shift a host-originated edit's selections too, so there is exactly one
//! place in this crate that knows how an edit moves a position.

use std::collections::HashMap;

use quadraui_text::{Edit, EditError, Pos, Range, TextBuffer};

/// Shifts a position by an [`Edit`] — a position strictly before the edit
/// is untouched, one at or after it moves by the edit's size, and one a
/// `Delete` range cuts through collapses to the deletion's start. Exposed
/// as a trait (rather than a free function) so every call site keeps the
/// `edit.shift_pos(pos)` shape used throughout this module and
/// [`crate::engine`].
pub(crate) trait ShiftPos {
    fn shift_pos(&self, pos: Pos) -> Pos;
}

impl ShiftPos for Edit {
    fn shift_pos(&self, pos: Pos) -> Pos {
        match self {
            Edit::Insert { pos: at, text } => shift_pos_for_insert(pos, *at, text),
            Edit::Delete { range } => shift_pos_for_delete(pos, *range),
            // `Edit` is `#[non_exhaustive]`: an edit variant this crate
            // doesn't yet know how to shift a position for leaves every
            // mark where it was, rather than guessing.
            _ => pos,
        }
    }
}

/// Shifts a batch's own accumulated `` `[ `` through a later edit in the
/// same batch, the way [`ShiftPos::shift_pos`] shifts any other mark
/// *except* at one point: an `Insert` landing exactly at `pos` leaves it
/// where it is instead of pushing it past the inserted text.
///
/// `ShiftPos::shift_pos`'s ordinary right-gravity-at-the-insertion-point
/// is correct for a mark that merely *happens* to sit where unrelated
/// text gets inserted later (it should end up after that text, same as
/// Vim's own marks do) — but `` `[ `` here isn't an unrelated mark, it's
/// the open corner of the very edit sequence producing this insert: `r`/
/// `~`/`Ctrl-A`/`Ctrl-X` each delete a character then insert its
/// replacement at the same spot, and the batch's open corner needs to
/// stay anchored to where that replace began, not drift to its far
/// (right) side the way a bystander mark would.
pub(crate) fn shift_batch_open(edit: &Edit, pos: Pos) -> Pos {
    if let Edit::Insert { pos: at, .. } = edit {
        if pos == *at {
            return pos;
        }
    }
    edit.shift_pos(pos)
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

/// Whether `range` (a `Delete`'s own range, with the pre-edit line lengths
/// `lens` when the caller knows them — see [`MarkTable::notify_edit`])
/// removes the whole line `pos` sits on, same rule for every named mark
/// regardless of which of [`MarkTable`]'s two maps holds it.
fn whole_line_deleted(pos: Pos, range: Range, lens: Option<DeleteLineLens>) -> bool {
    let line = pos.line;
    let runs_past_line = range.end.line > line;
    let takes_rest_of_last_line = range.start.line < line
        && range.end.line == line
        && lens.is_some_and(|lens| {
            range.end.col >= lens.end
                && (range.start.line + 1 < line || range.start.col >= lens.start)
        });
    range.start <= Pos::new(line, 0) && (runs_past_line || takes_rest_of_last_line)
}

/// Vim's local marks (`m{a-z}`), global marks (`m{A-Z}`, tracked here too so
/// a single-document host sees them resolve without any wiring of its own —
/// see [`MarkTable::get`]), the automatic marks, the pcmark (`` ` ``/`'`)
/// and the jump/change lists — every piece of mark state one [`VimEngine`]
/// needs for one buffer.
///
/// [`VimEngine`]: crate::VimEngine
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MarkTable {
    /// `m{A-Z}`: one entry per letter, with the document identity
    /// ([`VimEngine::document_id`](crate::VimEngine::document_id)) that was
    /// current when it was set — see this module's own doc comment.
    global_marks: HashMap<char, (Pos, Option<String>)>,
    /// `m{a-z}`: keyed by name *and* the document the mark was set in, so
    /// each document has its own independent `a`-`z` — see this module's
    /// own doc comment.
    local_marks: HashMap<(char, Option<String>), Pos>,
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
    /// The persistent jump list `Ctrl-O`/`Ctrl-I` walk, oldest first, each
    /// entry carrying the document identity that was current when it was
    /// recorded — see this module's own doc comment.
    jump_list: Vec<(Pos, Option<String>)>,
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
/// jump list and change list (`JUMPLISTSIZE`, `:h jumplist`).
const MAX_LIST_LEN: usize = 100;

/// Pushes `entry` onto `list`, dropping its oldest entry once that would
/// put it over [`MAX_LIST_LEN`] — the cap both [`MarkTable::append_jump_entry`]
/// and [`MarkTable::jump_back`]'s live-end push share. Generic over the
/// jump list's `(Pos, Option<String>)` entries and the change list's bare
/// `Pos` ones.
fn push_capped<T>(list: &mut Vec<T>, entry: T) {
    list.push(entry);
    if list.len() > MAX_LIST_LEN {
        list.remove(0);
    }
}

impl MarkTable {
    /// A fresh table for a buffer whose cursor starts at `start`.
    pub(crate) fn new(start: Pos) -> Self {
        Self {
            startup_pos: Some(start),
            ..Self::default()
        }
    }

    /// `m{name}`: records the current cursor position under `name`, tagged
    /// with `doc` (the document it was recorded in — see this module's own
    /// doc comment). Only `a`-`z`/`A`-`Z` are valid mark names
    /// (`:h mark-motions`); any other character is ignored. A lowercase
    /// name is stored under `doc` as part of its own key, so it never
    /// overwrites the same letter set in a different document.
    pub(crate) fn set(&mut self, name: char, pos: Pos, doc: Option<String>) {
        if name.is_ascii_lowercase() {
            self.local_marks.insert((name, doc), pos);
        } else if name.is_ascii_uppercase() {
            self.global_marks.insert(name, (pos, doc));
        }
    }

    /// Resolves any mark name this table owns as if no document were open
    /// (`current_doc: None` — see [`Self::get_with_doc`]): every uppercase
    /// mark (global, so this always resolves the same as
    /// [`Self::get_with_doc`]), the automatic `.`/`[`/`]`/`<`/`>`, and the
    /// pcmark under either of its two spellings (`` ` ``/`'`), but only a
    /// lowercase mark set while no document was open — a caller tracking
    /// more than one document reads [`Self::get_with_doc`] with its own
    /// current document instead, the same as [`crate::VimEngine`] itself
    /// does. `^` (the last Insert-mode left position) isn't resolved here
    /// — [`crate::VimEngine`] already tracks it as `last_insert_left_pos`,
    /// so a caller reads that directly instead of this table growing a
    /// second copy of the same state.
    ///
    /// Drops a named mark's own document — a caller that needs to tell a
    /// same-document mark apart from a cross-file one (`` `A ``/`'A`) reads
    /// [`Self::get_with_doc`] instead.
    pub(crate) fn get(&self, name: char) -> Option<Pos> {
        self.get_with_doc(name, None).map(|(pos, _)| pos)
    }

    /// Like [`Self::get`], but also returns the document identity recorded
    /// alongside a named mark (`a`-`z`/`A`-`Z`) — `None` for every other
    /// mark name, which this table never tags with a document.
    ///
    /// `current_doc` is which document is open now. An uppercase mark
    /// resolves the same regardless (it's global — see this module's own
    /// doc comment), but a lowercase one only resolves to the entry set
    /// while `current_doc` itself was open; one set in a different
    /// document resolves to `None`, the same as if it had never been set.
    pub(crate) fn get_with_doc(
        &self,
        name: char,
        current_doc: Option<&str>,
    ) -> Option<(Pos, Option<String>)> {
        match name {
            'a'..='z' => {
                let key = (name, current_doc.map(str::to_string));
                self.local_marks
                    .get(&key)
                    .map(|&pos| (pos, current_doc.map(str::to_string)))
            }
            'A'..='Z' => self.global_marks.get(&name).cloned(),
            '.' => self.change_mark.map(|p| (p, None)),
            '[' => self.bracket_open.map(|p| (p, None)),
            ']' => self.bracket_close.map(|p| (p, None)),
            '<' => self.visual_start.map(|p| (p, None)),
            '>' => self.visual_end.map(|p| (p, None)),
            '`' | '\'' => self.last_jump_pos.map(|p| (p, None)),
            _ => None,
        }
    }

    /// Every named mark (`a`-`z`/`A`-`Z`) this table currently holds, with
    /// its position and the document it was set in — for a host's own
    /// `:marks` display (`VimEngine::marks`).
    pub(crate) fn named_entries(&self) -> impl Iterator<Item = (char, Pos, Option<&str>)> + '_ {
        let global = self
            .global_marks
            .iter()
            .map(|(&name, (pos, doc))| (name, *pos, doc.as_deref()));
        let local = self
            .local_marks
            .iter()
            .map(|(&(name, ref doc), &pos)| (name, pos, doc.as_deref()));
        global.chain(local)
    }

    /// Records that a jump is about to move the cursor from `from` (in
    /// document `doc`) to a position on `dest_line`: unconditionally
    /// toggles the pcmark to `from` (`:h ''`), and — only when the jump
    /// actually changes line, matching real Neovim's `getjumplist()` for a
    /// same-line `` ` ``/`%`/`(`/`)` — appends `from` to the persistent
    /// jump list.
    pub(crate) fn record_jump(&mut self, from: Pos, dest_line: usize, doc: Option<String>) {
        self.last_jump_pos = Some(from);
        if dest_line == from.line {
            return;
        }
        self.append_jump_entry((from, doc));
    }

    /// Records that a jump is about to move the cursor from `from` (in
    /// document `doc`) to a *different* document — unlike [`Self::record_jump`],
    /// always toggles the pcmark and always appends a jump-list entry,
    /// since "same line" is meaningless once the destination is a
    /// different document's buffer.
    pub(crate) fn record_cross_file_jump(&mut self, from: Pos, doc: Option<String>) {
        self.last_jump_pos = Some(from);
        self.append_jump_entry((from, doc));
    }

    /// Compares `entry` against the live end's own (position, document)
    /// pair, not just its position — two documents can easily share a
    /// position (`(0, 0)` is the common case), and collapsing those into
    /// one entry would make a later `Ctrl-I` land in the wrong document.
    fn append_jump_entry(&mut self, entry: (Pos, Option<String>)) {
        self.jump_list.truncate(self.jump_list_pos);
        if self.jump_list.last() == Some(&entry) {
            return;
        }
        push_capped(&mut self.jump_list, entry);
        self.jump_list_pos = self.jump_list.len();
    }

    /// `Ctrl-O`: the previous entry in the jump list, or `None` when
    /// already at the oldest one (including an empty, never-seeded list).
    /// `current`/`current_doc` are this engine's own position and document,
    /// pushed onto the live end of the list the first time it's walked.
    pub(crate) fn jump_back(
        &mut self,
        current: Pos,
        current_doc: Option<String>,
    ) -> Option<(Pos, Option<String>)> {
        self.seed_startup_entry(current);
        if self.jump_list_pos == self.jump_list.len() {
            if self.jump_list.is_empty() {
                return None;
            }
            let live_entry = (current, current_doc);
            if self.jump_list.last() != Some(&live_entry) {
                push_capped(&mut self.jump_list, live_entry);
            }
            if self.jump_list.len() < 2 {
                return None;
            }
            self.jump_list_pos = self.jump_list.len() - 2;
            return self.jump_list.get(self.jump_list_pos).cloned();
        }
        if self.jump_list_pos == 0 {
            return None;
        }
        self.jump_list_pos -= 1;
        self.jump_list.get(self.jump_list_pos).cloned()
    }

    /// `Ctrl-I`: the next entry in the jump list, or `None` when already at
    /// the newest ("live") position.
    pub(crate) fn jump_forward(&mut self) -> Option<(Pos, Option<String>)> {
        if self.jump_list_pos + 1 >= self.jump_list.len() {
            return None;
        }
        self.jump_list_pos += 1;
        self.jump_list.get(self.jump_list_pos).cloned()
    }

    /// Every entry in the persistent jump list, oldest first, with the
    /// index [`Self::jump_back`]/[`Self::jump_forward`] would read/write
    /// next — for a host's own jump-list display (`VimEngine::jump_list`).
    pub(crate) fn jump_list_entries(&self) -> &[(Pos, Option<String>)] {
        &self.jump_list
    }

    pub(crate) fn jump_list_index(&self) -> usize {
        self.jump_list_pos
    }

    /// Seeds the jump list with the startup position the first time
    /// `Ctrl-O` is asked to go somewhere and no real jump has recorded one
    /// yet — but only once the cursor has actually left the startup line;
    /// a line-changing-but-not-jump-worthy motion (`j`/`k`, even `20j`)
    /// still leaves a bare `Ctrl-O` able to return to where editing began.
    /// The startup position was always recorded before this table could
    /// have known any document identity, so it seeds with `None` — never
    /// itself read as a cross-file entry.
    fn seed_startup_entry(&mut self, current: Pos) {
        if !self.jump_list.is_empty() {
            return;
        }
        if let Some(start) = self.startup_pos {
            if start.line != current.line {
                self.jump_list.push((start, None));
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

    /// `v`/`V`/`Ctrl-V` leaving Visual mode (`<Esc>`, an operator applied to
    /// the selection, toggling the same kind off): records the selection's
    /// sorted bounds as `` `< ``/`` `> `` — `gv`'s reselect target, and
    /// what a `'<,'>` ex-command range would read (this crate forwards the
    /// text verbatim; a host's own ex layer resolves the marks).
    pub(crate) fn set_visual(&mut self, start: Pos, end: Pos) {
        self.visual_start = Some(start);
        self.visual_end = Some(end);
    }

    /// Overrides `` `[ `` alone, leaving `` `] ``/`.`/the change list as
    /// whatever the most recent [`Self::record_edit`] already set. An
    /// Insert/Replace session spans several [`Self::record_edit`] calls,
    /// one per keystroke, each of which moves `` `[ `` to just that
    /// keystroke's own one-character edit; the engine calls this once,
    /// leaving the session, to pull it back to where the whole session
    /// actually started.
    pub(crate) fn set_bracket_open(&mut self, open: Pos) {
        self.bracket_open = Some(open);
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
        push_capped(&mut self.change_list, pos);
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
    /// just applied to the buffer it's anchored to — see [`ShiftPos`].
    ///
    /// `current_doc` is the document `edit` was actually applied to (this
    /// engine's own [`VimEngine::document_id`](crate::VimEngine::document_id)
    /// at the time). A named mark or jump-list entry tagged with a
    /// *different* document (or no document at all, while this one names
    /// one) names a position in a buffer `edit` never touched, so it is
    /// left exactly where it is — neither shifted nor dropped. The
    /// untagged automatic marks (`.`/`[`/`]`/`<`/`>`, the pcmark, the
    /// startup position) and the change list always shift: this table
    /// never tags them with a document (see this module's own doc
    /// comment), so they are only ever meaningful for whichever document
    /// is open when `edit` lands.
    ///
    /// A named (`a`-`z`/`A`-`Z`) mark whose *entire line* a `Delete` range
    /// removes is dropped outright (`:h mark-motions`: Vim's own
    /// `mark_adjust` only deletes a lowercase mark when its whole line is
    /// deleted). A charwise delete that merely passes through the mark's
    /// column — `>>`/`<<` re-indenting the line, `~`/`g~`/`gu`/`gU` toggling
    /// a case, `Ctrl-A`/`Ctrl-X` replacing a number, all of which delete
    /// the old text before inserting its replacement — collapses the mark
    /// to the deletion's start instead, same as every other position this
    /// table holds (the automatic marks, the pcmark, and the jump/change
    /// lists), matching `quadraui-editor`'s own `MarkSet` (a decoration
    /// anchored to a span of text stays alive, pinned to a point, rather
    /// than vanishing out from under a caller still holding its id).
    ///
    /// `lens` holds the pre-edit lengths of the lines a `Delete` range
    /// starts and ends on. It lets a delete that runs from the end of the
    /// previous line to the end of the mark's line (`dd` on the buffer's
    /// last line) count as removing that line too. `None` when the caller
    /// can't know them (a host-originated edit): only a delete running onto
    /// the next line then counts as removing a whole line.
    pub(crate) fn notify_edit(
        &mut self,
        edit: &Edit,
        lens: Option<DeleteLineLens>,
        current_doc: Option<&str>,
    ) {
        if let Edit::Delete { range } = edit {
            self.global_marks.retain(|_, (pos, doc)| {
                if doc.as_deref() != current_doc {
                    return true;
                }
                let deleted = whole_line_deleted(*pos, *range, lens);
                if !deleted {
                    *pos = edit.shift_pos(*pos);
                }
                !deleted
            });
            self.local_marks.retain(|(_, doc), pos| {
                if doc.as_deref() != current_doc {
                    return true;
                }
                let deleted = whole_line_deleted(*pos, *range, lens);
                if !deleted {
                    *pos = edit.shift_pos(*pos);
                }
                !deleted
            });
        } else {
            for (pos, doc) in self.global_marks.values_mut() {
                if doc.as_deref() == current_doc {
                    *pos = edit.shift_pos(*pos);
                }
            }
            for ((_, doc), pos) in self.local_marks.iter_mut() {
                if doc.as_deref() == current_doc {
                    *pos = edit.shift_pos(*pos);
                }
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
            *p = edit.shift_pos(*p);
        }
        for (pos, doc) in self.jump_list.iter_mut() {
            if doc.as_deref() == current_doc {
                *pos = edit.shift_pos(*pos);
            }
        }
        for pos in self.change_list.iter_mut() {
            *pos = edit.shift_pos(*pos);
        }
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
///
/// `lens` is [`TrackedBuffer`]'s own record of the pre-edit length of
/// whichever line(s) a `Delete` touches — needed here because
/// [`crate::operator::delete_lines`] deletes a whole-line range spanning
/// through the buffer's last line by removing the *previous* line's
/// trailing newline instead (there is no next line's newline to remove),
/// so `range.start` sits at that previous line's end rather than at
/// column 0 of the line the deletion conceptually starts on. `range`
/// running from its start line's own end through its end line's own end
/// — `lens.start`/`lens.end` matching `range.start.col`/`range.end.col`
/// exactly — is this convention's own tell: open on the next line's
/// column 0 instead of `range.start` itself. `J`'s own trailing-newline
/// delete has the same `range.start.col == lens.start` shape but only
/// consumes the next line's leading blanks, not the whole thing, so the
/// `range.end.col == lens.end` half of the check keeps this from also
/// firing for it.
pub(crate) fn edit_bracket_marks(edit: &Edit, lens: Option<DeleteLineLens>) -> (Pos, Pos) {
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
        Edit::Delete { range } => {
            let open = match lens {
                Some(lens)
                    if range.start.col > 0
                        && range.start.col == lens.start
                        && range.end.col == lens.end =>
                {
                    Pos::new(range.start.line + 1, 0)
                }
                _ => range.start,
            };
            (open, open)
        }
        _ => (Pos::default(), Pos::default()),
    }
}

/// Feeds a [`TrackedBuffer`]-recorded edit batch through `table` —
/// [`MarkTable::notify_edit`] for every edit (shifting every mark this
/// table holds, `` `[ ``/`` `] `` included, the same as any other edit) —
/// then extends the span `` `[ ``/`` `] `` already name to end at this
/// batch's own last edit, leaving `` `[ `` itself untouched.
///
/// For a second edit batch that continues the same logical change as an
/// earlier one already recorded through [`MarkTable::record_edit`] in the
/// same key (the blockwise `I`/`A`/`c` replay onto the rest of the block,
/// once `<Esc>` closes the first row's own Insert session and
/// [`crate::VimEngine::handle_key_mod_with_registers`]'s own dispatch has
/// already set `` `[ `` at that session's start): `` `[ `` keeps naming
/// the block's own top-left corner, `` `] ``/`.`/the change list move to
/// wherever this batch's own last edit landed — the whole replay reads as
/// one change spanning the block, not two.
pub(crate) fn extend_edit_batch(
    table: &mut MarkTable,
    applied: &[(Edit, Option<DeleteLineLens>)],
    current_doc: Option<&str>,
) {
    let mut close = None;
    for (edit, lens) in applied {
        table.notify_edit(edit, *lens, current_doc);
        close = Some(edit_bracket_marks(edit, *lens).1);
    }
    if let Some(close) = close {
        table.bracket_close = Some(close);
        table.change_mark = Some(close);
        table.record_change(close);
    }
}

/// A [`TextBuffer`] decorator that forwards every read/write to `inner`,
/// recording each successfully-applied [`Edit`] into `applied` — so
/// [`crate::VimEngine::handle_key_mod_with_registers`] can shift
/// [`MarkTable`] (and set the automatic marks/change list) for whatever
/// edits just happened, no matter which module (`operator`, `insert`, …)
/// made them, without any of those modules calling back into this one.
///
/// Each recorded `Delete` carries the [`DeleteLineLens`]
/// [`MarkTable::notify_edit`] needs to tell a whole-line delete from a
/// charwise one once the buffer has moved on.
pub(crate) struct TrackedBuffer<'a, B: TextBuffer> {
    inner: &'a mut B,
    applied: &'a mut Vec<(Edit, Option<DeleteLineLens>)>,
}

/// Pre-edit lengths, in chars, of the lines a `Delete` range starts and
/// ends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeleteLineLens {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl<'a, B: TextBuffer> TrackedBuffer<'a, B> {
    pub(crate) fn new(
        inner: &'a mut B,
        applied: &'a mut Vec<(Edit, Option<DeleteLineLens>)>,
    ) -> Self {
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
        let lens = match &edit {
            Edit::Delete { range } => Some(DeleteLineLens {
                start: self.inner.line_len(range.start.line),
                end: self.inner.line_len(range.end.line),
            }),
            _ => None,
        };
        let recorded = edit.clone();
        self.inner.apply(edit)?;
        self.applied.push((recorded, lens));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::Range;

    fn pos(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(pos(a.0, a.1), pos(b.0, b.1))
    }

    #[test]
    fn mark_below_an_inserted_line_shifts_down_one_line() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(2, 1), None);
        marks.notify_edit(&Edit::insert(pos(0, 0), "x\n"), None, None);
        assert_eq!(marks.get('a'), Some(pos(3, 1)));
    }

    #[test]
    fn mark_inside_a_charwise_deleted_range_collapses_to_its_start() {
        // A charwise delete that doesn't remove the mark's whole line (the
        // shape `>>`/`~`/`Ctrl-A` all delete-then-reinsert through) merely
        // collapses the mark, same as every other position — it does not
        // destroy it.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 3), None);
        marks.notify_edit(&Edit::delete(range((0, 1), (0, 5))), None, None);
        assert_eq!(marks.get('a'), Some(pos(0, 1)));
    }

    #[test]
    fn mark_on_a_linewise_deleted_line_is_dropped() {
        // `dd` on the line a mark sits on deletes that whole line's range
        // (including its start, where the mark may sit) — unlike the
        // automatic marks/jump-change lists, a named mark doesn't survive
        // collapsed to the deletion point.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 0), None);
        marks.notify_edit(&Edit::delete(range((1, 0), (2, 0))), None, None);
        assert_eq!(marks.get('a'), None);
    }

    #[test]
    fn mark_on_a_deleted_last_line_is_dropped() {
        // `dd` on the buffer's last line deletes from the end of the line
        // above through the end of the marked line.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 2), None);
        marks.notify_edit(
            &Edit::delete(range((0, 3), (1, 5))),
            Some(DeleteLineLens { start: 3, end: 5 }),
            None,
        );
        assert_eq!(marks.get('a'), None);
    }

    #[test]
    fn mark_on_the_tail_line_of_a_charwise_join_survives() {
        // A charwise delete from mid-line through the end of the next line
        // joins the two in Vim; the second line's mark moves, it isn't lost.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 2), None);
        marks.notify_edit(
            &Edit::delete(range((0, 1), (1, 5))),
            Some(DeleteLineLens { start: 3, end: 5 }),
            None,
        );
        assert_eq!(marks.get('a'), Some(pos(0, 1)));
    }

    #[test]
    fn mark_on_an_indented_line_survives_a_reindent() {
        // `>>`/`<<` (`replace_indent`) deletes the old leading whitespace
        // on the line before inserting the new indent — a charwise delete
        // starting at column 0 but not spanning onto the next line, so the
        // mark it sits under is kept, collapsed to the line's start.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 2), None);
        marks.notify_edit(&Edit::delete(range((0, 0), (0, 4))), None, None);
        marks.notify_edit(&Edit::insert(pos(0, 0), "        "), None, None);
        assert_eq!(marks.get('a'), Some(pos(0, 8)));
    }

    #[test]
    fn mark_on_a_toggled_character_survives_the_case_operator() {
        // `~`/`g~`/`gu`/`gU` delete the old character(s) before reinserting
        // the toggled-case text — a charwise delete through the middle of
        // the line, which keeps a mark anywhere on that line.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 0), None);
        marks.notify_edit(&Edit::delete(range((0, 2), (0, 3))), None, None);
        marks.notify_edit(&Edit::insert(pos(0, 2), "X"), None, None);
        assert_eq!(marks.get('a'), Some(pos(0, 0)));
    }

    #[test]
    fn mark_wholly_before_an_edit_is_untouched() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(0, 0), None);
        marks.notify_edit(&Edit::delete(range((0, 5), (0, 8))), None, None);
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
        marks.set('.', pos(1, 1), None);
        assert_eq!(marks.get('.'), None);
    }

    #[test]
    fn record_edit_sets_bracket_and_change_marks() {
        let mut marks = MarkTable::new(pos(0, 0));
        let (open, close) = edit_bracket_marks(&Edit::insert(pos(0, 0), "hi"), None);
        marks.record_edit(open, close);
        assert_eq!(marks.get('['), Some(pos(0, 0)));
        assert_eq!(marks.get(']'), Some(pos(0, 1)));
        assert_eq!(marks.get('.'), Some(pos(0, 1)));
    }

    #[test]
    fn a_jump_toggles_the_pcmark() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 2, None);
        assert_eq!(marks.get('\''), Some(pos(0, 0)));
        marks.record_jump(pos(2, 0), 0, None);
        assert_eq!(marks.get('`'), Some(pos(2, 0)));
    }

    #[test]
    fn same_line_jump_updates_pcmark_but_not_the_jump_list() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 5), 0, None);
        assert_eq!(marks.get('\''), Some(pos(0, 5)));
        assert_eq!(marks.jump_back(pos(0, 2), None), None);
    }

    #[test]
    fn jump_back_and_forward_walk_the_list() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 1, None);
        marks.record_jump(pos(1, 0), 2, None);
        assert_eq!(marks.jump_back(pos(2, 0), None), Some((pos(1, 0), None)));
        assert_eq!(marks.jump_back(pos(1, 0), None), Some((pos(0, 0), None)));
        assert_eq!(marks.jump_back(pos(0, 0), None), None);
        assert_eq!(marks.jump_forward(), Some((pos(1, 0), None)));
        assert_eq!(marks.jump_forward(), Some((pos(2, 0), None)));
        assert_eq!(marks.jump_forward(), None);
    }

    #[test]
    fn jump_back_and_forward_keep_entries_from_different_documents_at_the_same_position() {
        // Jumping away from `(0, 0)` in doc 1, then from `(0, 0)` in doc 2,
        // must push two distinct jump-list entries — comparing position
        // alone would see the second as a repeat of the first and drop it,
        // which would leave `Ctrl-I` with nowhere to return to doc 2.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 1, Some("doc-1".to_string()));
        marks.record_cross_file_jump(pos(0, 0), Some("doc-2".to_string()));
        assert_eq!(
            marks.jump_list_entries(),
            &[
                (pos(0, 0), Some("doc-1".to_string())),
                (pos(0, 0), Some("doc-2".to_string())),
            ]
        );
        assert_eq!(
            marks.jump_back(pos(0, 0), Some("doc-2".to_string())),
            Some((pos(0, 0), Some("doc-1".to_string())))
        );
        assert_eq!(
            marks.jump_forward(),
            Some((pos(0, 0), Some("doc-2".to_string())))
        );
    }

    #[test]
    fn jump_back_seeds_the_startup_position_once_the_line_has_moved() {
        let mut marks = MarkTable::new(pos(0, 0));
        // No real jump recorded yet, but 20 plain `j`s left the startup
        // line — `Ctrl-O` should still return to where editing began.
        assert_eq!(marks.jump_back(pos(20, 0), None), Some((pos(0, 0), None)));
    }

    #[test]
    fn jump_back_does_not_seed_when_still_on_the_startup_line() {
        let mut marks = MarkTable::new(pos(0, 0));
        assert_eq!(marks.jump_back(pos(0, 5), None), None);
    }

    #[test]
    fn a_global_mark_carries_the_document_it_was_set_in() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('A', pos(3, 1), Some("doc-1".to_string()));
        assert_eq!(
            marks.get_with_doc('A', None),
            Some((pos(3, 1), Some("doc-1".to_string())))
        );
        assert_eq!(marks.get('A'), Some(pos(3, 1)));
    }

    #[test]
    fn a_jump_list_entry_carries_the_document_it_was_recorded_in() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(0, 0), 1, Some("doc-1".to_string()));
        assert_eq!(
            marks.jump_list_entries(),
            &[(pos(0, 0), Some("doc-1".to_string()))]
        );
    }

    #[test]
    fn an_edit_in_another_document_does_not_shift_or_drop_this_documents_mark() {
        // `mA` in doc 1, switch to doc 2, delete doc 2's line 0 (the same
        // line number `A` sits on in doc 1), switch back to doc 1 — `A`
        // must be untouched: it belongs to a different buffer than the one
        // the delete just applied to.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('A', pos(0, 3), Some("doc-1".to_string()));
        marks.notify_edit(
            &Edit::delete(range((0, 0), (1, 0))),
            Some(DeleteLineLens { start: 5, end: 0 }),
            Some("doc-2"),
        );
        assert_eq!(
            marks.get_with_doc('A', None),
            Some((pos(0, 3), Some("doc-1".to_string())))
        );
    }

    #[test]
    fn an_edit_in_another_document_does_not_shift_this_documents_jump_list_entry() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.record_jump(pos(2, 1), 5, Some("doc-1".to_string()));
        marks.notify_edit(&Edit::insert(pos(0, 0), "x\n"), None, Some("doc-2"));
        assert_eq!(
            marks.jump_list_entries(),
            &[(pos(2, 1), Some("doc-1".to_string()))]
        );
    }

    #[test]
    fn an_edit_in_the_same_document_still_shifts_and_drops_its_own_mark() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('A', pos(1, 0), Some("doc-1".to_string()));
        marks.notify_edit(&Edit::delete(range((1, 0), (2, 0))), None, Some("doc-1"));
        assert_eq!(marks.get_with_doc('A', None), None);
    }

    #[test]
    fn a_lowercase_mark_is_kept_separately_per_document() {
        // `ma` in doc 1 and `ma` in doc 2 must not share one slot — each
        // document keeps its own `a`, the way Vim's own buffer-local marks
        // do.
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 2), Some("doc-1".to_string()));
        marks.set('a', pos(3, 4), Some("doc-2".to_string()));
        assert_eq!(
            marks.get_with_doc('a', Some("doc-1")),
            Some((pos(1, 2), Some("doc-1".to_string())))
        );
        assert_eq!(
            marks.get_with_doc('a', Some("doc-2")),
            Some((pos(3, 4), Some("doc-2".to_string())))
        );
    }

    #[test]
    fn a_lowercase_mark_set_in_another_document_does_not_resolve() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 2), Some("doc-1".to_string()));
        assert_eq!(marks.get_with_doc('a', Some("doc-2")), None);
    }

    #[test]
    fn an_unset_lowercase_mark_in_a_document_with_other_marks_does_not_resolve() {
        let mut marks = MarkTable::new(pos(0, 0));
        marks.set('a', pos(1, 2), Some("doc-1".to_string()));
        assert_eq!(marks.get_with_doc('b', Some("doc-1")), None);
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
        assert_eq!(applied, vec![(Edit::insert(pos(0, 0), "x"), None)]);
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
