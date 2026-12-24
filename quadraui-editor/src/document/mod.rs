//! [`Document`]: the UI-free half of an editor — a rope buffer, undo
//! storage (linear or tree), range marks that shift with edits, and an
//! optionally attached `quadraui-syntax` tree. No key handling, no
//! rendering, no host integration: an editor core (vim engine, VS Code
//! keymap, …) drives it and turns its own key events into [`Edit`]s and
//! [`quadraui_text::Effect`]s, the same seam [`quadraui_text::TextBuffer`]
//! already defines.

pub mod buffer;
pub mod marks;
mod undo;

use std::borrow::Cow;

pub use buffer::RopeBuffer;
pub use marks::{Mark, MarkId, MarkSet};
use quadraui_text::{Edit, EditError, Range, TextBuffer};
use undo::UndoHistory;
pub use undo::UndoKind;

#[cfg(feature = "syntax")]
use quadraui_syntax::Syntax;

/// Everything undo/redo restores wholesale when jumping between committed
/// states: the buffer's content and its marks. Deliberately private —
/// [`Document`] already exposes each piece directly (`buffer()`,
/// `marks()`); this type only exists to move both together as one undo
/// step's before/after state.
///
/// Holds a [`RopeBuffer`] clone rather than `buffer.text()`: `RopeBuffer`
/// wraps a `ropey::Rope`, whose clone shares structure with the original in
/// O(1) instead of reassembling every line into a fresh `String`, and it
/// preserves the buffer's exact bytes (CRLF line endings, lone `\r`,
/// `\x0C`, …) that joining lines with `"\n"` would otherwise normalise
/// away.
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    buffer: RopeBuffer,
    marks: MarkSet,
}

/// A rope-backed document: buffer, undo history, marks, and (behind the
/// `syntax` feature) an attached parse tree — everything an editor layer
/// needs below its own key handling and rendering.
pub struct Document {
    buffer: RopeBuffer,
    marks: MarkSet,
    undo: UndoHistory<Snapshot>,
    #[cfg(feature = "syntax")]
    syntax: Option<Syntax>,
    /// Depth of nested [`Self::begin_undo_group`] calls. `0` means no
    /// group is open, so [`Self::apply`] commits its own edit immediately
    /// as a one-edit group — the common case (a single keystroke outside
    /// Insert mode, say).
    group_depth: usize,
    /// Snapshot taken just before the group currently being accumulated
    /// (explicit or the implicit one-edit kind) made its first change.
    /// `None` between groups.
    group_start: Option<Snapshot>,
    /// Every [`Edit`] applied through [`Self::apply`] since the last
    /// [`Self::take_pending_edits`] call. `crate::view::Editor` drains
    /// this after every top-level call (see
    /// `crate::view::Editor::edit_document`/`finish_edit`) so it can
    /// re-map every *other* open view on this document by the same edits,
    /// keeping their selections pointing at the same text a view that
    /// didn't make the edit. Capped at [`MAX_PENDING_EDITS`] only while
    /// [`Self::has_editor`] is false: a document with a live
    /// `crate::view::Editor` drains this list exactly once per
    /// `edit_document`/`handle_key` call, not once per [`Self::apply`], so
    /// a single ex command that makes more edits than the cap (`:g//d` on
    /// a large file, `:%s` on one) must not lose any of them before that
    /// drain — losing an edit here desyncs every other view's selections
    /// and every view's fold regions by the edits dropped. A `Document`
    /// driven with no `Editor` ever attached to it — so nothing ever calls
    /// [`Self::take_pending_edits`] — would otherwise grow this forever,
    /// one entry per edit, for the document's whole lifetime; that case
    /// has nothing depending on per-edit precision, so trimming it is
    /// free.
    pending_edits: Vec<Edit>,
    /// Set once by `crate::view::Editor::open_document` right after this
    /// `Document` is created. While `true`, [`Self::apply`] never trims
    /// [`Self::pending_edits`] — see the field's own doc for why a
    /// capped-while-undrained queue would desync every other view mid
    /// multi-edit ex command.
    has_editor: bool,
}

/// [`Document::pending_edits`]'s cap, applied only to a document with no
/// [`Document::has_editor`]: once it holds this many un-drained edits,
/// [`Document::apply`] drops the oldest rather than growing the list
/// further. That document is one nobody is re-mapping any other view by in
/// the first place, so losing the oldest entries there costs nothing but
/// their own precision; a view that shows up afterwards still lands inside
/// the document, just through `crate::view::Editor::edit_document`'s own
/// clamp rather than an exact per-edit shift.
const MAX_PENDING_EDITS: usize = 512;

impl Document {
    /// An empty document (one empty line, no undo history).
    pub fn new(kind: UndoKind) -> Self {
        Self::from_text("", kind)
    }

    /// A document seeded with `text`, no undo history yet — the initial
    /// load point; undoing never goes further back than this.
    pub fn from_text(text: &str, kind: UndoKind) -> Self {
        Self {
            buffer: RopeBuffer::from_text(text),
            marks: MarkSet::new(),
            undo: UndoHistory::new(kind),
            #[cfg(feature = "syntax")]
            syntax: None,
            group_depth: 0,
            group_start: None,
            pending_edits: Vec::new(),
            has_editor: false,
        }
    }

    /// Marks this document as owned by a live `crate::view::Editor`, which
    /// drains [`Self::pending_edits`] once per top-level edit rather than
    /// once per [`Self::apply`] — see that field's doc. Called once, from
    /// `crate::view::Editor::open_document`, right after the document is
    /// created.
    pub(crate) fn set_has_editor(&mut self) {
        self.has_editor = true;
    }

    /// Which undo backend this document uses.
    pub fn undo_kind(&self) -> UndoKind {
        self.undo.kind()
    }

    pub fn buffer(&self) -> &RopeBuffer {
        &self.buffer
    }

    pub fn marks(&self) -> &MarkSet {
        &self.marks
    }

    /// Adds a mark over `range`, optionally painted with `hl_group`.
    pub fn insert_mark(&mut self, range: Range, hl_group: Option<String>) -> MarkId {
        self.marks.insert(range, hl_group)
    }

    pub fn mark(&self, id: MarkId) -> Option<&Mark> {
        self.marks.get(id)
    }

    /// Removes a mark directly. Like any other change made outside
    /// [`Self::apply`]/[`Self::begin_undo_group`], this is not itself an
    /// undo step: it simply becomes part of whatever snapshot the next
    /// commit (or undo/redo jump) captures or restores.
    pub fn remove_mark(&mut self, id: MarkId) -> Option<Mark> {
        self.marks.remove(id)
    }

    /// Number of lines in the buffer. Always `>= 1`.
    pub fn line_count(&self) -> usize {
        self.buffer.line_count()
    }

    /// The text of line `index`, or `None` if it doesn't exist. See
    /// [`TextBuffer::line`] for why this borrows only when it can.
    pub fn line(&self, index: usize) -> Option<Cow<'_, str>> {
        self.buffer.line(index)
    }

    /// The document's full text.
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// Attaches `syntax`, parsing the document's current text into it
    /// immediately so it reflects this document from the start.
    #[cfg(feature = "syntax")]
    pub fn attach_syntax(&mut self, mut syntax: Syntax) {
        syntax.reparse(&self.buffer.text());
        self.syntax = Some(syntax);
    }

    #[cfg(feature = "syntax")]
    pub fn syntax(&self) -> Option<&Syntax> {
        self.syntax.as_ref()
    }

    #[cfg(feature = "syntax")]
    pub fn detach_syntax(&mut self) -> Option<Syntax> {
        self.syntax.take()
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            buffer: self.buffer.clone(),
            marks: self.marks.clone(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.buffer = snapshot.buffer;
        self.marks = snapshot.marks;
        #[cfg(feature = "syntax")]
        if let Some(syntax) = &mut self.syntax {
            syntax.reparse(&self.buffer.text());
        }
    }

    /// Applies `edit` to the buffer, shifts marks for it, keeps an
    /// attached syntax tree in sync, and — unless a [`Self::begin_undo_group`]
    /// is currently open — commits it as its own undo step immediately.
    ///
    /// # Errors
    /// Returns [`EditError`] if `edit` names a position or range outside
    /// the buffer's current content; nothing is mutated.
    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        // Only commit this snapshot into `group_start` once the edit it
        // guards has actually applied: a failed edit must leave undo state
        // exactly as it found it, whether that's "no group open" (so the
        // next `apply` opens its own implicit group from the *current*
        // state) or a group `begin_undo_group` already opened (left
        // untouched either way, since `group_start` is `Some` already).
        let opened_implicit_group = self.group_start.is_none();
        if opened_implicit_group {
            self.group_start = Some(self.snapshot());
        }
        if let Err(err) = self.buffer.apply(edit.clone()) {
            if opened_implicit_group {
                self.group_start = None;
            }
            return Err(err);
        }
        self.marks.notify_edit(&edit);
        #[cfg(feature = "syntax")]
        if let Some(syntax) = &mut self.syntax {
            // Best-effort: the buffer is already the source of truth: an
            // out-of-sync `Syntax` (which cannot happen here, since `edit`
            // just applied cleanly to the same buffer it was derived from)
            // would only cost staler highlights, never a wrong document.
            let _ = syntax.apply_edit(&edit);
        }
        self.pending_edits.push(edit);
        if !self.has_editor && self.pending_edits.len() > MAX_PENDING_EDITS {
            self.pending_edits.remove(0);
        }
        if self.group_depth == 0 {
            self.commit_group();
        }
        Ok(())
    }

    /// Drains every [`Edit`] applied through [`Self::apply`] since the
    /// last call. `crate::view::Editor` calls this right after driving one
    /// view's keymap, so it can shift every *other* view open on this
    /// document by the same edits, keeping them pointed at the same text.
    ///
    /// `undo()`/`redo()`/[`Self::undo_tree_jump_to`] restore a whole
    /// snapshot rather than replaying edits, so they produce none of these
    /// — a jump across undo history re-points other views by clamping
    /// them into the restored document instead (see `crate::view::Editor`).
    pub fn take_pending_edits(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.pending_edits)
    }

    /// Starts (or extends) a group of edits the undo history treats as one
    /// step — driven by [`quadraui_text::Effect::UndoGroupBegin`].
    pub fn begin_undo_group(&mut self) {
        if self.group_depth == 0 && self.group_start.is_none() {
            self.group_start = Some(self.snapshot());
        }
        self.group_depth += 1;
    }

    /// Ends the innermost open group — [`quadraui_text::Effect::UndoGroupEnd`].
    /// Commits the group once every matching `begin_undo_group` has ended.
    pub fn end_undo_group(&mut self) {
        self.group_depth = self.group_depth.saturating_sub(1);
        if self.group_depth == 0 {
            self.commit_group();
        }
    }

    fn commit_group(&mut self) {
        let Some(before) = self.group_start.take() else {
            return;
        };
        let after = self.snapshot();
        if before != after {
            self.undo.commit(before, after);
        }
    }

    /// Undoes one step (or one whole group). `false` if there's nothing to
    /// undo, or a [`Self::begin_undo_group`] is still open.
    pub fn undo(&mut self) -> bool {
        if self.group_depth > 0 {
            return false;
        }
        match self.undo.undo(self.snapshot()) {
            Some(prior) => {
                self.restore(prior);
                true
            }
            None => false,
        }
    }

    /// Redoes one step. `false` if there's nothing to redo, or a
    /// [`Self::begin_undo_group`] is still open.
    pub fn redo(&mut self) -> bool {
        if self.group_depth > 0 {
            return false;
        }
        match self.undo.redo(self.snapshot()) {
            Some(next) => {
                self.restore(next);
                true
            }
            None => false,
        }
    }

    /// Whether the committed history behind [`Self::undo`] isn't empty.
    /// Stays accurate while a [`Self::begin_undo_group`] is open: closing
    /// a group only ever adds to this history, so `true` here already
    /// guarantees [`Self::undo`] will succeed once the group closes.
    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    /// [`Self::can_undo`]'s counterpart. Unlike it, this can go stale
    /// while a [`Self::begin_undo_group`] is open: if the group has
    /// already edited the text, closing it records a new undo step, which
    /// discards the redo history this reports on.
    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// Drops all undo history. Subsequent edits can still be undone, but
    /// never back past this point.
    pub fn clear_undo_history(&mut self) {
        self.undo.clear();
        self.group_start = None;
        self.group_depth = 0;
    }

    /// The undo tree's current node id — `None` on [`UndoKind::Linear`],
    /// which has no tree to name a node in.
    pub fn undo_tree_current_id(&self) -> Option<usize> {
        self.undo.tree_current_id()
    }

    /// Every child of the undo tree's current node, including ones a
    /// later edit abandoned — `None` on [`UndoKind::Linear`].
    pub fn undo_tree_children_of_current(&self) -> Option<Vec<usize>> {
        self.undo.tree_children_of_current()
    }

    /// Jumps straight to undo-tree node `id`, across branches if needed —
    /// the primitive `:earlier`/`:later` parity is built on. `false` on
    /// [`UndoKind::Linear`], an unknown `id`, or a still-open undo group.
    pub fn undo_tree_jump_to(&mut self, id: usize) -> bool {
        if self.group_depth > 0 {
            return false;
        }
        match self.undo.tree_jump_to(id) {
            Some(state) => {
                self.restore(state);
                true
            }
            None => false,
        }
    }
}

/// Lets a keymap engine (`VimEngine`, `EditEngine`) drive a `Document`
/// directly as its `TextBuffer`: every `buf.apply(edit)` call it makes
/// then goes through [`Document::apply`] itself, so undo history and
/// marks stay in sync with no separate bookkeeping step on `crate::view`'s
/// part. Delegates to the inherent methods of the same name/signature;
/// adds nothing of its own.
impl TextBuffer for Document {
    fn line_count(&self) -> usize {
        self.line_count()
    }

    fn line(&self, index: usize) -> Option<Cow<'_, str>> {
        self.line(index)
    }

    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.apply(edit)
    }

    fn text(&self) -> String {
        self.text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::Pos;

    fn pos(line: usize, col: usize) -> Pos {
        Pos::new(line, col)
    }

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(pos(a.0, a.1), pos(b.0, b.1))
    }

    #[test]
    fn apply_and_undo_round_trips_on_linear_backend() {
        let mut doc = Document::from_text("hello", UndoKind::Linear);
        doc.apply(Edit::insert(pos(0, 5), " world")).unwrap();
        assert_eq!(doc.text(), "hello world");
        assert!(doc.undo());
        assert_eq!(doc.text(), "hello");
        assert!(!doc.undo());
        assert!(doc.redo());
        assert_eq!(doc.text(), "hello world");
    }

    #[test]
    fn apply_and_undo_round_trips_on_tree_backend() {
        let mut doc = Document::from_text("hello", UndoKind::Tree);
        doc.apply(Edit::insert(pos(0, 5), " world")).unwrap();
        assert_eq!(doc.text(), "hello world");
        assert!(doc.undo());
        assert_eq!(doc.text(), "hello");
        assert!(doc.redo());
        assert_eq!(doc.text(), "hello world");
    }

    #[test]
    fn undo_group_collapses_several_edits_into_one_step() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
        doc.apply(Edit::insert(pos(0, 3), "bar")).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "foobar");
        assert!(doc.undo());
        assert_eq!(doc.text(), "");
        assert!(!doc.can_undo());
    }

    #[test]
    fn ungrouped_edits_are_each_their_own_undo_step() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
        doc.apply(Edit::insert(pos(0, 3), "bar")).unwrap();
        assert_eq!(doc.text(), "foobar");
        assert!(doc.undo());
        assert_eq!(doc.text(), "foo");
        assert!(doc.undo());
        assert_eq!(doc.text(), "");
    }

    #[test]
    fn nested_groups_only_commit_once_the_outermost_ends() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        doc.begin_undo_group();
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "a")).unwrap();
        doc.end_undo_group();
        doc.apply(Edit::insert(pos(0, 1), "b")).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "ab");
        assert!(doc.undo());
        assert_eq!(doc.text(), "");
    }

    #[test]
    fn a_no_op_group_records_no_undo_step() {
        let mut doc = Document::from_text("abc", UndoKind::Linear);
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "x")).unwrap();
        doc.apply(Edit::delete(range((0, 0), (0, 1)))).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "abc");
        assert!(!doc.can_undo());
    }

    #[test]
    fn marks_shift_live_across_an_insert_and_a_delete() {
        let mut doc = Document::from_text("hello world", UndoKind::Linear);
        let id = doc.insert_mark(range((0, 6), (0, 11)), Some("Comment".into()));
        doc.apply(Edit::insert(pos(0, 0), ">> ")).unwrap();
        assert_eq!(doc.mark(id).unwrap().range, range((0, 9), (0, 14)));
        doc.apply(Edit::delete(range((0, 0), (0, 3)))).unwrap();
        assert_eq!(doc.mark(id).unwrap().range, range((0, 6), (0, 11)));
    }

    #[test]
    fn undo_restores_mark_positions_from_before_the_edit() {
        let mut doc = Document::from_text("hello world", UndoKind::Tree);
        let id = doc.insert_mark(range((0, 6), (0, 11)), None);
        doc.apply(Edit::insert(pos(0, 0), "say "))
            .expect("insert at start of buffer");
        assert_eq!(doc.mark(id).unwrap().range, range((0, 10), (0, 15)));
        assert!(doc.undo());
        assert_eq!(doc.text(), "hello world");
        assert_eq!(doc.mark(id).unwrap().range, range((0, 6), (0, 11)));
    }

    #[test]
    fn tree_branch_abandoned_by_a_new_edit_still_survives() {
        let mut doc = Document::from_text("", UndoKind::Tree);
        doc.apply(Edit::insert(pos(0, 0), "A")).unwrap();
        let branch_a = doc.undo_tree_current_id().unwrap();
        doc.undo();
        doc.apply(Edit::insert(pos(0, 0), "B")).unwrap(); // abandons branch A

        assert_eq!(doc.text(), "B");
        assert!(doc.undo_tree_jump_to(branch_a));
        assert_eq!(doc.text(), "A");

        doc.undo();
        let children = doc.undo_tree_children_of_current().unwrap();
        assert_eq!(children.len(), 2, "both A and B must still be listed");
    }

    #[test]
    fn apply_rejects_an_out_of_bounds_edit_without_mutating() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let err = doc.apply(Edit::insert(pos(5, 0), "x"));
        assert!(err.is_err());
        assert_eq!(doc.text(), "hi");
        assert!(!doc.can_undo());
    }

    /// `undo()`/`restore()` must give back the buffer's exact bytes, not a
    /// line-joined approximation that drops the `\r` of a CRLF terminator.
    /// `Document::text()` goes through `TextBuffer::text()`'s own line-join
    /// (lossy for CRLF independent of this fix — a `quadraui-text` seam
    /// concern, not a `Document` one), so this compares the buffer's raw
    /// rope content directly rather than through that getter.
    #[test]
    fn undo_round_trips_crlf_line_endings_exactly() {
        let mut doc = Document::from_text("a\r\nb\r\nc", UndoKind::Linear);
        let before = doc.buffer().clone();
        doc.apply(Edit::insert(pos(1, 0), "X")).unwrap();
        assert_ne!(*doc.buffer(), before);
        assert!(doc.undo());
        assert_eq!(
            *doc.buffer(),
            before,
            "undo must restore the exact CRLF content, not an LF-normalised approximation"
        );
    }

    /// A failed `apply` must leave `group_start` exactly as it found it: if
    /// no group was open, the stale pre-failure snapshot it took must not
    /// linger for the *next* successful edit to commit against. Sequence:
    /// insert "x" (commits "hi" -> "xhi"), a failing out-of-bounds edit
    /// (must not leave "xhi" sitting in `group_start`), undo (back to
    /// "hi"), insert "y" (must commit "hi" -> "yhi", not "xhi" -> "yhi"),
    /// undo (must land back on "hi", not "xhi").
    #[test]
    fn a_failed_apply_does_not_poison_the_next_undo_step() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        doc.apply(Edit::insert(pos(0, 0), "x")).unwrap();
        assert_eq!(doc.text(), "xhi");

        assert!(doc.apply(Edit::insert(pos(5, 0), "z")).is_err());

        assert!(doc.undo());
        assert_eq!(doc.text(), "hi");

        doc.apply(Edit::insert(pos(0, 0), "y")).unwrap();
        assert_eq!(doc.text(), "yhi");

        assert!(doc.undo());
        assert_eq!(doc.text(), "hi");
    }

    /// The same stale-snapshot bug would also let a mark removed between a
    /// failed edit and the next successful one come back on undo, since
    /// `restore` overwrites `self.marks` wholesale with whatever
    /// `group_start` held.
    #[test]
    fn a_failed_apply_does_not_resurrect_a_mark_removed_afterwards() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);
        let id = doc.insert_mark(range((0, 0), (0, 2)), None);

        doc.apply(Edit::insert(pos(0, 0), "x")).unwrap();
        assert!(doc.apply(Edit::insert(pos(5, 0), "z")).is_err());
        doc.remove_mark(id);

        doc.apply(Edit::insert(pos(0, 0), "y")).unwrap();
        assert!(doc.undo());
        assert!(
            doc.mark(id).is_none(),
            "a mark removed after the failed edit must stay removed across undo"
        );
    }

    /// A `Document` driven with no `crate::view::Editor` ever attached —
    /// so nothing ever calls [`Document::take_pending_edits`] — must not
    /// grow [`Document::pending_edits`] without bound: [`MAX_PENDING_EDITS`]
    /// caps it, dropping the oldest entries rather than piling up one per
    /// edit for the document's whole lifetime.
    #[test]
    fn pending_edits_stay_bounded_with_nothing_ever_draining_them() {
        let mut doc = Document::from_text("x", UndoKind::Linear);
        for _ in 0..(MAX_PENDING_EDITS * 3) {
            doc.apply(Edit::insert(pos(0, 0), "a")).unwrap();
        }
        assert_eq!(doc.take_pending_edits().len(), MAX_PENDING_EDITS);
    }

    /// A representative, deliberately translated subset of vimcode's
    /// `nvim_conformance.rs::CASES_UNDO` corpus: each case there drives a
    /// vim keystroke sequence through a full engine, which this crate has
    /// none of. What a buffer-level `Document` *can* verify is the pure
    /// undo-storage semantics those cases exercise once translated to
    /// direct [`Edit`]/undo-group calls — grouping decisions (one `x` per
    /// undo step, one whole Insert-mode session per step, …) made exactly
    /// the way the real vim engine groups them.
    mod undo_corpus {
        use super::*;

        /// `"xxx u"`: three ungrouped single-char deletes, one `u` — only
        /// the last one is undone.
        #[test]
        fn three_ungrouped_deletes_then_one_undo() {
            let mut doc = Document::from_text("abcdef", UndoKind::Linear);
            for _ in 0..3 {
                doc.apply(Edit::delete(range((0, 0), (0, 1)))).unwrap();
            }
            assert_eq!(doc.text(), "def");
            assert!(doc.undo());
            assert_eq!(doc.text(), "cdef");
        }

        /// `"xxx uu"`: undoing twice undoes two of the three deletes.
        #[test]
        fn three_ungrouped_deletes_then_two_undos() {
            let mut doc = Document::from_text("abcdef", UndoKind::Linear);
            for _ in 0..3 {
                doc.apply(Edit::delete(range((0, 0), (0, 1)))).unwrap();
            }
            doc.undo();
            assert!(doc.undo());
            assert_eq!(doc.text(), "bcdef");
        }

        /// `"xxxu<C-r>"`: undo then redo restores the undone step exactly.
        #[test]
        fn undo_then_redo_restores_the_undone_delete() {
            let mut doc = Document::from_text("abcdef", UndoKind::Linear);
            for _ in 0..3 {
                doc.apply(Edit::delete(range((0, 0), (0, 1)))).unwrap();
            }
            doc.undo();
            assert!(doc.redo());
            assert_eq!(doc.text(), "def");
        }

        /// `"ifoo<Esc>ibar<Esc>u"`: two separate Insert-mode sessions, each
        /// its own undo group — `u` undoes only the second.
        #[test]
        fn two_insert_sessions_undo_only_the_second() {
            let mut doc = Document::from_text("ab", UndoKind::Linear);
            doc.begin_undo_group();
            doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
            doc.end_undo_group();
            doc.begin_undo_group();
            doc.apply(Edit::insert(pos(0, 3), "bar")).unwrap();
            doc.end_undo_group();
            assert_eq!(doc.text(), "foobarab");
            assert!(doc.undo());
            assert_eq!(doc.text(), "fooab");
        }

        /// `"ihello<CR>world<Esc>u"`: a multi-line insert within one
        /// Insert-mode session is still one undo step.
        #[test]
        fn a_multiline_insert_session_is_one_undo_step() {
            let mut doc = Document::from_text("ab", UndoKind::Linear);
            doc.begin_undo_group();
            doc.apply(Edit::insert(pos(0, 0), "hello\nworld")).unwrap();
            doc.end_undo_group();
            assert_eq!(doc.text(), "hello\nworldab");
            assert!(doc.undo());
            assert_eq!(doc.text(), "ab");
        }

        /// `"dw u"`: a single delete, one undo restores it exactly.
        #[test]
        fn a_single_delete_then_undo() {
            let mut doc = Document::from_text("foo bar baz", UndoKind::Linear);
            doc.apply(Edit::delete(range((0, 0), (0, 4)))).unwrap();
            assert_eq!(doc.text(), "bar baz");
            assert!(doc.undo());
            assert_eq!(doc.text(), "foo bar baz");
        }

        /// `"u"` on a document with no history: a no-op, reported as such.
        #[test]
        fn undo_on_unchanged_document_is_a_no_op() {
            let mut doc = Document::from_text("a", UndoKind::Linear);
            assert!(!doc.undo());
            assert_eq!(doc.text(), "a");
        }

        /// `"Ax<Esc>Ay<Esc>Az<Esc>2u"`: three separate one-char-append
        /// sessions, each its own step; undoing twice leaves only the
        /// first.
        #[test]
        fn two_undos_after_three_append_sessions_leaves_the_first() {
            let mut doc = Document::from_text("a", UndoKind::Linear);
            for ch in ["x", "y", "z"] {
                doc.begin_undo_group();
                let end = doc.line(0).unwrap().chars().count();
                doc.apply(Edit::insert(pos(0, end), ch)).unwrap();
                doc.end_undo_group();
            }
            assert_eq!(doc.text(), "axyz");
            doc.undo();
            assert!(doc.undo());
            assert_eq!(doc.text(), "ax");
        }

        /// `"3rx u"`: a counted replace is one undo step even though it's
        /// several delete+insert pairs underneath.
        #[test]
        fn a_grouped_counted_replace_undoes_as_one_step() {
            let mut doc = Document::from_text("abcdef", UndoKind::Linear);
            doc.begin_undo_group();
            for col in 0..3 {
                doc.apply(Edit::delete(range((0, col), (0, col + 1))))
                    .unwrap();
                doc.apply(Edit::insert(pos(0, col), "x")).unwrap();
            }
            doc.end_undo_group();
            assert_eq!(doc.text(), "xxxdef");
            assert!(doc.undo());
            assert_eq!(doc.text(), "abcdef");
        }

        /// Same grouped-replace case again, but on the tree backend — the
        /// corpus is backend-agnostic: both must agree.
        #[test]
        fn a_grouped_counted_replace_undoes_as_one_step_on_tree_backend() {
            let mut doc = Document::from_text("abcdef", UndoKind::Tree);
            doc.begin_undo_group();
            for col in 0..3 {
                doc.apply(Edit::delete(range((0, col), (0, col + 1))))
                    .unwrap();
                doc.apply(Edit::insert(pos(0, col), "x")).unwrap();
            }
            doc.end_undo_group();
            assert_eq!(doc.text(), "xxxdef");
            assert!(doc.undo());
            assert_eq!(doc.text(), "abcdef");
        }
    }

    #[cfg(feature = "syntax")]
    mod syntax_attachment {
        use super::*;
        use quadraui_syntax::{Syntax, SyntaxLanguage};

        #[test]
        fn attached_syntax_reparses_on_every_edit() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            let highlights_before = doc.syntax().unwrap().extract_highlights(&doc.text());
            assert!(!highlights_before.is_empty());

            doc.apply(Edit::insert(pos(0, 0), "// hi\n")).unwrap();

            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            let highlights_after = doc.syntax().unwrap().extract_highlights(&doc.text());
            assert!(
                highlights_after
                    .iter()
                    .any(|(_, _, scope)| scope == "comment"),
                "a freshly inserted `//` comment must show up in the reparsed tree"
            );
        }

        #[test]
        fn undo_reparses_the_syntax_tree_back_to_the_prior_text() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Tree);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            doc.apply(Edit::insert(pos(0, 0), "struct Foo;\n")).unwrap();
            assert!(doc.undo());
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            assert_eq!(doc.text(), "fn main() {}");
        }
    }
}
