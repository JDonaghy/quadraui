//! [`Document`]: the UI-free half of an editor — a rope buffer, undo
//! storage (linear or tree), range marks that shift with edits, and an
//! optionally attached `quadraui-syntax` tree. No key handling, no
//! rendering, no host integration: an editor core (vim engine, VS Code
//! keymap, …) drives it and turns its own key events into [`Edit`]s and
//! [`quadraui_text::Effect`]s, the same seam [`quadraui_text::TextBuffer`]
//! already defines.

pub mod buffer;
pub mod line_endings;
pub mod marks;
mod undo;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;

pub use buffer::RopeBuffer;
pub use line_endings::{
    DecodeError, DecodedText, Encoding, LineEnding, LineEndingSummary, LineEndings,
};
pub use marks::{Mark, MarkId, MarkSet};
use quadraui_text::{Edit, EditError, Range, Selections, TextBuffer};
use undo::UndoHistory;
pub use undo::UndoKind;

#[cfg(feature = "syntax")]
use quadraui_syntax::tree_sitter::InputEdit;
#[cfg(feature = "syntax")]
use quadraui_syntax::{invert_edit, Syntax, SyntaxReparseOutcome};

/// Everything undo/redo restores wholesale when jumping between committed
/// states: the buffer's content, its line endings and its marks.
/// Deliberately private — [`Document`] already exposes each piece directly
/// (`buffer()`, `line_endings()`, `marks()`); this type only exists to move
/// them together as one undo step's before/after state.
///
/// Holds a [`RopeBuffer`] clone rather than `buffer.text()`: `RopeBuffer`
/// wraps a `ropey::Rope`, whose clone shares structure with the original in
/// O(1) instead of reassembling every line into a fresh `String`.
/// [`LineEndings`] is run-length encoded, so its clone is O(runs).
///
/// Also carries [`Document::cursor_state`] as it stood when the snapshot
/// was taken, so undo/redo hands back the selections that went with the
/// restored text.
///
/// Whether a group built around a `Snapshot` is worth an undo step is
/// tracked separately, by [`Document::group_dirty`] — not by comparing a
/// `Snapshot` against another one. Content equality on a whole document
/// (`RopeBuffer`'s `ropey::Rope` included) is O(document size); doing that
/// on every key, even a pure cursor motion that opens and closes an empty
/// group, is the cost [`Document::commit_group`] used to pay per key
/// regardless of document size.
#[derive(Debug, Clone)]
struct Snapshot {
    buffer: RopeBuffer,
    endings: LineEndings,
    marks: MarkSet,
    cursors: Option<CursorState>,
    /// The exact tree-sitter `InputEdit`s that turned *this* snapshot's
    /// predecessor's text into this snapshot's own text, in the order
    /// [`quadraui_syntax::Syntax::reparse_with_edits_from_chunks`] needs
    /// them — `Document::restore`'s source for undo (inverted, reverse
    /// order) and redo (as-is, in order), instead of diffing the whole
    /// text. `None` when they couldn't be tracked exactly for this step
    /// (no `Syntax` attached at the time, or a mid-step full reparse),
    /// in which case `restore` falls back to the diff-based path. `Some`
    /// of an empty `Vec` means the step genuinely changed nothing the
    /// tree cares about (a line-ending conversion, a mark edit).
    #[cfg(feature = "syntax")]
    syntax_edits: Option<Vec<InputEdit>>,
}

/// One view's selections, tagged with that view's owner id (the same id
/// [`Document::set_edit_owner`] takes) — what `crate::view::Editor` records
/// with every undo snapshot so undo/redo can put that view's cursors back.
pub(crate) type CursorState = (u64, Selections);

/// A rope-backed document: buffer, undo history, marks, and (behind the
/// `syntax` feature) an attached parse tree — everything an editor layer
/// needs below its own key handling and rendering.
///
/// The buffer only ever holds `"\n"` line breaks; [`Self::text`] is that
/// normalised view. The file's own terminators (`"\r\n"`, a lone `"\r"`,
/// mixed per line), its final-newline presence and its encoding/BOM are
/// kept alongside it and shifted with every edit, so [`Self::from_bytes`]
/// followed by [`Self::to_bytes`] gives back the same bytes, and an edit to
/// one line changes only that line's bytes.
pub struct Document {
    buffer: RopeBuffer,
    /// The terminator of every line break in [`Self::buffer`].
    endings: LineEndings,
    /// The file encoding [`Self::to_bytes`] writes. Not part of undo
    /// history: it describes the file, not its content.
    encoding: Encoding,
    marks: MarkSet,
    undo: UndoHistory<Snapshot>,
    #[cfg(feature = "syntax")]
    syntax: Option<Syntax>,
    /// Nesting depth of each owner's open [`Self::begin_undo_group`]
    /// calls, keyed by the opaque per-view owner [`Self::set_edit_owner`]
    /// names (`crate::view::ViewId`'s own id). `None` is the shared
    /// bucket every caller that never names an owner uses — an ex
    /// command, a host editing a document with no view attached — which
    /// reproduces exactly the single global depth counter this type had
    /// before the per-owner concept existed, since none of those callers
    /// ever change [`Self::current_owner`] away from its `None` default.
    /// An owner missing from this map, or mapped to `0`, has no explicit
    /// group open: its own edit closes as its own one-edit undo step
    /// immediately, whether or not some *other* owner's group is open —
    /// see [`Self::apply`].
    group_depth: HashMap<Option<u64>, usize>,
    /// The owner [`Self::current_owner`] named, and the snapshot taken,
    /// when the group currently being accumulated (explicit or the
    /// implicit one-edit kind) made its first change. `None` between
    /// groups. An [`Self::apply`]/[`Self::begin_undo_group`] call made on
    /// behalf of any *other* owner than the one recorded here force-
    /// commits this early, splitting it into its own step, before that
    /// other owner's own edit starts accumulating — see
    /// [`Self::close_foreign_group`].
    group_start: Option<(Option<u64>, Snapshot)>,
    /// Whether anything worth an undo step has happened since
    /// [`Self::group_start`] was taken — set by [`Self::apply`] on every
    /// edit it successfully applies, and by [`Self::convert_line_endings`]/
    /// [`Self::insert_mark`]/[`Self::remove_mark`] when they actually
    /// change something while a group is open. [`Self::commit_group`]
    /// reads this instead of comparing the before/after [`Snapshot`]s by
    /// content, which is what let a key that makes no edit at all (a pure
    /// motion, wrapped in its own group by `crate::view::Editor::
    /// drive_keymap` just like any other key) walk the whole buffer twice
    /// to learn what this flag already knows for free. Reset to `false`
    /// whenever a fresh group opens ([`Self::group_start`] goes from
    /// `None` to `Some`), so it never carries a stale `true` from the
    /// group before into the one now starting.
    group_dirty: bool,
    /// Whoever `crate::view::Editor` is driving right now, named through
    /// [`Self::set_edit_owner`] right before it calls into a view's
    /// keymap or runs an edit on that view's behalf. Read (never written
    /// outside that setter) by [`Self::apply`], [`Self::begin_undo_group`],
    /// [`Self::end_undo_group`], [`Self::undo`], [`Self::redo`] and
    /// [`Self::undo_tree_jump_to`] to know whose [`Self::group_depth`]
    /// entry applies and whether a group left open by a *different* owner
    /// needs closing first. `None` is the default every caller outside
    /// `crate::view::Editor` keeps using.
    current_owner: Option<u64>,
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
    /// The selections `crate::view::Editor` last reported for the view
    /// it is editing on behalf of, recorded into every snapshot taken from
    /// here on and replaced by the restored snapshot's own on undo/redo.
    /// `None` for an edit no view made.
    cursor_state: Option<CursorState>,
    /// [`Self::max_line_chars`]'s cache — `None` whenever it needs
    /// recomputing. Cell'd rather than plain, so a render path reading
    /// this every frame through a `&Document` (not `&mut`) still only
    /// pays the O(line count) scan once per edit, not once per frame.
    max_line_chars: Cell<Option<usize>>,
    /// Bumped by one every time the buffer's content actually changes:
    /// a successful [`Self::apply`], and a [`Self::restore`] that lands
    /// [`Self::undo`]/[`Self::redo`]/`undo_tree_jump_to` on a different
    /// state. A caller that needs to know "did this document's content
    /// change" without walking the buffer — [`Self::pending_edits`] alone
    /// can't answer that for undo/redo, which restore a whole snapshot
    /// rather than replaying edits — compares this before and after
    /// instead of diffing [`Self::text`] by content. See [`Self::revision`].
    revision: u64,
    /// What the edit that produced the current [`Self::revision`] touched
    /// — see [`LineEdit`]. Always set alongside `revision`, so a reader
    /// that compares `revision` before and after a call and finds it
    /// bumped by exactly one can trust this describes that one change.
    last_line_edit: Cell<LineEdit>,
    /// The `InputEdit`s that produced the document's *current* live
    /// content from whatever preceded it in the undo history — the same
    /// meaning as [`Snapshot::syntax_edits`], kept for the live state
    /// (which has no `Snapshot` of its own until the next commit).
    /// [`Self::undo`] inverts this, in reverse order, to feed the tree
    /// exactly what undoing needs; [`Self::commit_group`]/[`Self::restore`]
    /// are its only writers. `None` whenever it can't be trusted — see
    /// [`Snapshot::syntax_edits`].
    #[cfg(feature = "syntax")]
    live_syntax_edits: Option<Vec<InputEdit>>,
    /// `InputEdit`s recorded from every [`Self::apply`] call since the
    /// currently-open group started — becomes the committed step's own
    /// [`Snapshot::syntax_edits`] (or, if
    /// [`Self::pending_group_syntax_edits_trustworthy`] went `false`,
    /// `None`) once [`Self::commit_group`] runs.
    #[cfg(feature = "syntax")]
    pending_group_syntax_edits: Vec<InputEdit>,
    /// Set `false` the moment any edit in the currently-open group
    /// couldn't be captured as an exact `InputEdit` — a mid-group full
    /// reparse (shouldn't happen once a `Syntax` has parsed once, but
    /// handled defensively) or a `Syntax::apply_edit` error on an edit
    /// the buffer itself already accepted (would mean the two have
    /// drifted out of sync, never expected). Reset to `true` at the
    /// start of every group by [`Self::commit_group`].
    #[cfg(feature = "syntax")]
    pending_group_syntax_edits_trustworthy: bool,
}

/// What the most recent edit changed about the buffer's line layout —
/// read by `crate::view::wrap`'s row-plan cache to decide whether it can
/// patch just the touched line in place instead of rebuilding its whole
/// plan from scratch. Irrelevant, and never consulted, when more than one
/// [`Document::revision`] has passed since a cache last read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LineEdit {
    /// No edit has landed on this document yet.
    #[default]
    None,
    /// Touched only `line`'s own content; no line was added or removed
    /// anywhere in the buffer.
    Single { line: usize },
    /// Anything else: an edit that added or removed a line (an inserted
    /// `\n`, a delete spanning more than one line), or a whole-snapshot
    /// swap ([`Document::undo`]/[`Document::redo`]/
    /// [`Document::undo_tree_jump_to`]) that replays no [`Edit`] at all.
    Bulk,
}

impl LineEdit {
    /// Classifies `edit`, already normalised by [`Document::apply`] (so
    /// its inserted text's line breaks are all plain `\n`).
    fn for_edit(edit: &Edit) -> Self {
        match edit {
            Edit::Insert { pos, text } if !text.contains('\n') => Self::Single { line: pos.line },
            Edit::Delete { range } if range.start.line == range.end.line => Self::Single {
                line: range.start.line,
            },
            _ => Self::Bulk,
        }
    }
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
    ///
    /// `"\r\n"` and lone `"\r"` breaks in `text` are normalised to `"\n"`
    /// in the buffer and remembered per line, exactly as
    /// [`Self::from_bytes`] does, so [`Self::to_text_with_endings`] returns
    /// `text` unchanged. The encoding is [`Encoding::Utf8`].
    pub fn from_text(text: &str, kind: UndoKind) -> Self {
        let (normalised, endings) = line_endings::split_line_endings(text);
        Self::from_parts(&normalised, endings, Encoding::Utf8, kind)
    }

    /// Decodes a file's raw `bytes` into a document — see
    /// [`line_endings::decode`] for what is accepted. The detected
    /// encoding and every line's terminator are kept for
    /// [`Self::to_bytes`].
    ///
    /// # Errors
    /// [`DecodeError`] for binary (NUL-containing) input, invalid UTF-8,
    /// or invalid UTF-16 after a UTF-16 BOM.
    pub fn from_bytes(bytes: &[u8], kind: UndoKind) -> Result<Self, DecodeError> {
        let decoded = line_endings::decode(bytes)?;
        Ok(Self::from_parts(
            &decoded.text,
            decoded.endings,
            decoded.encoding,
            kind,
        ))
    }

    fn from_parts(text: &str, endings: LineEndings, encoding: Encoding, kind: UndoKind) -> Self {
        Self {
            buffer: RopeBuffer::from_text(text),
            endings,
            encoding,
            marks: MarkSet::new(),
            undo: UndoHistory::new(kind),
            #[cfg(feature = "syntax")]
            syntax: None,
            group_depth: HashMap::new(),
            group_start: None,
            group_dirty: false,
            current_owner: None,
            pending_edits: Vec::new(),
            has_editor: false,
            cursor_state: None,
            max_line_chars: Cell::new(None),
            revision: 0,
            last_line_edit: Cell::new(LineEdit::None),
            #[cfg(feature = "syntax")]
            live_syntax_edits: Some(Vec::new()),
            #[cfg(feature = "syntax")]
            pending_group_syntax_edits: Vec::new(),
            #[cfg(feature = "syntax")]
            pending_group_syntax_edits_trustworthy: true,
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

    /// Names the owner every following [`Self::apply`]/
    /// [`Self::begin_undo_group`]/[`Self::end_undo_group`]/[`Self::undo`]/
    /// [`Self::redo`]/[`Self::undo_tree_jump_to`] call is made on behalf
    /// of, until the next call to this. `crate::view::Editor` calls this
    /// with a view's own id right before driving it, and with `None`
    /// before an edit that names no view (a host editing a document with
    /// no view open on it at all). Nothing outside `crate::view::Editor`
    /// ever calls this, so every other caller — an ex command, a direct
    /// `Document` user with no `Editor` in the mix — keeps sharing the
    /// `None` default: today's one global undo-group state, unaffected
    /// by any view's own group.
    pub(crate) fn set_edit_owner(&mut self, owner: Option<u64>) {
        self.current_owner = owner;
    }

    /// Drops `owner`'s own undo-group bookkeeping — `crate::view::Editor`
    /// calls this from `close_view` once nothing will ever drive a
    /// mutation tagged with that view's id again, so its
    /// [`Self::group_depth`] entry doesn't sit in the map forever. Flushes
    /// (commits) `owner`'s currently open group first, if it has one,
    /// rather than discarding whatever it had accumulated.
    pub(crate) fn forget_owner(&mut self, owner: u64) {
        let owner = Some(owner);
        if matches!(&self.group_start, Some((o, _)) if *o == owner) {
            self.commit_group();
        }
        self.group_depth.remove(&owner);
    }

    /// Commits whatever undo group is currently open — whichever owner it
    /// belongs to, not just [`Self::current_owner`]'s — as its own step,
    /// and resets [`Self::current_owner`] back to `None`. A no-op with
    /// nothing open.
    ///
    /// A host driving a bare `Document` directly, with no
    /// `crate::view::Editor`/`View` of its own (an ex-style
    /// find-and-replace routine, say, sharing the document with an
    /// `Editor` elsewhere in the app), calls this once before its own
    /// [`Self::begin_undo_group`]/[`Self::apply`] call. Without it, that
    /// call would reuse whatever group [`Self::current_owner`] was last
    /// left pointing at by `crate::view::Editor` driving the same
    /// document — a vim Insert session, or a VS Code typing burst not yet
    /// closed by `crate::view::Editor::close_undo_burst` — landing the
    /// host's own edit inside a step whose "before" snapshot predates it,
    /// so undoing that step afterwards would discard more than the host
    /// ever wrote.
    ///
    /// This only closes the group as [`Self::group_start`]/
    /// [`Self::group_depth`] see it; it has no way to tell a keymap still
    /// mid-burst that its own burst just ended (that needs the keymap
    /// itself — [`crate::keymap::Keymap::close_undo_burst`], reachable
    /// only through `crate::view::Editor::close_undo_burst`, which takes a
    /// full `EditorHost`). The next key that keymap handles may find the
    /// document's group already closed and start its own single-edit step
    /// instead of resuming the burst — exactly as if the user had paused
    /// typing — and resyncs cleanly the next time that keymap reports its
    /// own burst boundary.
    pub fn close_pending_undo_group(&mut self) {
        if let Some((owner, _)) = self.group_start {
            self.group_depth.remove(&owner);
        }
        self.commit_group();
        self.current_owner = None;
    }

    /// Sets the selections the next undo snapshot records — see
    /// [`Self::cursor_state`].
    pub(crate) fn set_cursor_state(&mut self, state: Option<CursorState>) {
        self.cursor_state = state;
    }

    /// The selections recorded alongside the document's current state:
    /// after [`Self::undo`]/[`Self::redo`]/[`Self::undo_tree_jump_to`],
    /// the ones the restored snapshot was taken with — the editing view's
    /// selections before the undone step, or after the redone one.
    pub(crate) fn cursor_state(&self) -> Option<&CursorState> {
        self.cursor_state.as_ref()
    }

    /// Which undo backend this document uses.
    pub fn undo_kind(&self) -> UndoKind {
        self.undo.kind()
    }

    /// Caps committed undo history at `limit` steps, oldest dropped first
    /// — `None` (the default) keeps every step for the document's whole
    /// lifetime. A linear backend drops straight off the tail of its undo
    /// stack; a tree backend only ever trims a purely linear prefix from
    /// its root (a branch point stops it, since which branch to keep past
    /// that point isn't this cap's call) — see [`undo::UndoTree`].
    pub fn set_history_limit(&mut self, limit: Option<usize>) {
        self.undo.set_limit(limit);
    }

    /// [`Self::set_history_limit`]'s current value.
    pub fn history_limit(&self) -> Option<usize> {
        self.undo.limit()
    }

    pub fn buffer(&self) -> &RopeBuffer {
        &self.buffer
    }

    pub fn marks(&self) -> &MarkSet {
        &self.marks
    }

    /// Adds a mark over `range`, optionally painted with `hl_group`. Always
    /// a real change, so flags [`Self::group_dirty`] while a group is open
    /// — see [`Self::remove_mark`] for why only "while a group is open"
    /// matters.
    pub fn insert_mark(&mut self, range: Range, hl_group: Option<String>) -> MarkId {
        let id = self.marks.insert(range, hl_group);
        if self.group_start.is_some() {
            self.group_dirty = true;
        }
        id
    }

    pub fn mark(&self, id: MarkId) -> Option<&Mark> {
        self.marks.get(id)
    }

    /// Removes a mark directly. Like any other change made outside
    /// [`Self::apply`]/[`Self::begin_undo_group`], this is not itself an
    /// undo step: it simply becomes part of whatever snapshot the next
    /// commit (or undo/redo jump) captures or restores. If a group
    /// happens to be open right now, the removal flags
    /// [`Self::group_dirty`] so that group's eventual commit records it;
    /// with none open, there is nothing to flag — the removal just
    /// becomes part of the baseline the next group's own snapshot starts
    /// from, exactly as it did before this flag existed.
    pub fn remove_mark(&mut self, id: MarkId) -> Option<Mark> {
        let removed = self.marks.remove(id);
        if removed.is_some() && self.group_start.is_some() {
            self.group_dirty = true;
        }
        removed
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

    /// The longest line's `char` count — e.g. a host's "how far right can
    /// this view scroll with wrap off" bound. Cached: a single-line edit
    /// ([`Self::apply`] with [`LineEdit::Single`]) keeps the cache
    /// current in O(1) instead of invalidating it, so repeatedly typing
    /// into a document never pays an O(line count) rescan; only a
    /// shrinking edit on what was the longest line, or anything that
    /// adds/removes a line or swaps the whole buffer ([`Self::undo`]/
    /// [`Self::redo`]/[`Self::undo_tree_jump_to`]), forces the next call
    /// here to walk every line once more.
    pub fn max_line_chars(&self) -> usize {
        if let Some(cached) = self.max_line_chars.get() {
            return cached;
        }
        let max = (0..self.buffer.line_count())
            .map(|line| self.buffer.line_len(line))
            .max()
            .unwrap_or(0);
        self.max_line_chars.set(Some(max));
        max
    }

    /// The document's full text, every line break normalised to `"\n"`.
    /// See [`Self::to_text_with_endings`]/[`Self::to_bytes`] for the text
    /// as the file holds it.
    pub fn text(&self) -> String {
        self.buffer.text()
    }

    /// Bumped by one every time this document's content actually
    /// changes — see the field's own doc. A caller that just wants to
    /// know whether anything changed across a call compares this before
    /// and after, in O(1), instead of comparing [`Self::text`] by
    /// content.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What the edit that produced the current [`Self::revision`]
    /// touched — crate-internal, for `crate::view::wrap`'s row-plan
    /// cache; see [`LineEdit`].
    pub(crate) fn last_line_edit(&self) -> LineEdit {
        self.last_line_edit.get()
    }

    /// The document's full text with every line's own terminator restored
    /// (no BOM — that is [`Self::to_bytes`]'s concern).
    pub fn to_text_with_endings(&self) -> String {
        let lines = (0..self.buffer.line_count()).map(|i| self.buffer.line(i).unwrap_or_default());
        line_endings::join_lines(lines, &self.endings)
    }

    /// The document as file bytes: [`Self::to_text_with_endings`] encoded
    /// in [`Self::encoding`], BOM included. Byte-identical to what
    /// [`Self::from_bytes`] read when nothing has been edited.
    pub fn to_bytes(&self) -> Vec<u8> {
        line_endings::encode_text(&self.to_text_with_endings(), self.encoding)
    }

    /// The encoding [`Self::to_bytes`] writes.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Changes the encoding [`Self::to_bytes`] writes — e.g. adding or
    /// dropping a UTF-8 BOM. Not an undo step.
    pub fn set_encoding(&mut self, encoding: Encoding) {
        self.encoding = encoding;
    }

    /// Every line break's terminator, plus the default new ones get.
    pub fn line_endings(&self) -> &LineEndings {
        &self.endings
    }

    /// The document's line ending at a glance: uniform, or
    /// [`LineEndingSummary::Mixed`].
    pub fn line_ending(&self) -> LineEndingSummary {
        self.endings.summary()
    }

    /// The terminator after line `index`; `None` for the last line, which
    /// has none.
    pub fn line_ending_at(&self, index: usize) -> Option<LineEnding> {
        self.endings.get(index)
    }

    /// The terminator a newly inserted `"\n"` gets.
    pub fn default_line_ending(&self) -> LineEnding {
        self.endings.default_ending()
    }

    /// Sets the terminator newly inserted `"\n"`s get, leaving existing
    /// lines alone.
    pub fn set_default_line_ending(&mut self, ending: LineEnding) {
        self.endings.set_default_ending(ending);
    }

    /// Converts every line's terminator (and the default for new ones) to
    /// `ending`. One undo step of its own outside a
    /// [`Self::begin_undo_group`], part of the open group inside one; a
    /// no-op conversion records nothing. [`LineEndings`] is run-length
    /// encoded, so comparing it before/after here to tell whether anything
    /// actually changed costs O(runs), not O(lines) — cheap enough to keep
    /// doing directly, unlike the whole-buffer compare [`Self::group_dirty`]
    /// replaces for [`Self::apply`]'s own, much hotter, path.
    pub fn convert_line_endings(&mut self, ending: LineEnding) {
        let owner = self.current_owner;
        self.close_foreign_group(owner);
        if self.group_start.is_none() {
            self.group_start = Some((owner, self.snapshot()));
            self.group_dirty = false;
        }
        let before = self.endings.clone();
        self.endings.convert_to(ending);
        if self.endings != before {
            self.group_dirty = true;
        }
        if self.depth_for(owner) == 0 {
            self.commit_group();
        }
    }

    /// Whether the file ends with a line terminator — i.e. the buffer's
    /// last line is empty and is not its only line.
    pub fn has_final_newline(&self) -> bool {
        let last = self.buffer.line_count() - 1;
        last > 0 && self.buffer.line_len(last) == 0
    }

    /// Attaches `syntax`, parsing the document's current text into it
    /// immediately so it reflects this document from the start — unless
    /// the document is already past [`Self::SYNTAX_MAX_BYTES`], in which
    /// case `syntax` is dropped unattached and the document stays plain
    /// text: a first `tree-sitter` parse of a multi-hundred-megabyte file
    /// would itself cost seconds, before a single highlight has painted.
    /// [`Self::syntax`] reports `None` either way, so a caller can't tell
    /// the two apart — which is exactly the "no highlighter" case every
    /// caller already has to handle (an unrecognised language, the
    /// `syntax` feature compiled out).
    #[cfg(feature = "syntax")]
    pub fn attach_syntax(&mut self, mut syntax: Syntax) {
        if self.buffer.text().len() > Self::SYNTAX_MAX_BYTES {
            return;
        }
        syntax.reparse(&self.buffer.text());
        self.syntax = Some(syntax);
        // `self.live_syntax_edits`/every committed `Snapshot::syntax_edits`
        // so far may have gaps from whatever happened while this document
        // had no `Syntax` attached (or a different one) — untrustworthy
        // for replaying against *this* fresh tree. The next undo/redo
        // falls back to `Syntax::reparse_incremental_owned`'s full-text
        // diff instead of risking a wrong `InputEdit` sequence.
        self.live_syntax_edits = None;
    }

    /// Byte size above which [`Self::attach_syntax`] leaves a document as
    /// plain text rather than running a first full `tree-sitter` parse —
    /// comfortably above a 100k-line source file (a few megabytes for most
    /// languages), so the common "huge but still a real source file" case
    /// still highlights; well below a log dump or data export, where a
    /// first parse's latency would otherwise show up as the editor
    /// appearing to hang on open.
    #[cfg(feature = "syntax")]
    const SYNTAX_MAX_BYTES: usize = 32 * 1024 * 1024;

    #[cfg(feature = "syntax")]
    pub fn syntax(&self) -> Option<&Syntax> {
        self.syntax.as_ref()
    }

    /// The mutable counterpart of [`Self::syntax`] — for a caller that
    /// needs to drive [`Syntax::continue_parse`] on an attached tree that
    /// went stale (see that method's own doc), or change its
    /// [`Syntax::set_parse_budget`]/[`Syntax::set_parse_clock`] after
    /// [`Self::attach_syntax`]. Every edit path in this module already
    /// reaches the attached `Syntax` itself; this is for a caller outside
    /// it.
    #[cfg(feature = "syntax")]
    pub fn syntax_mut(&mut self) -> Option<&mut Syntax> {
        self.syntax.as_mut()
    }

    #[cfg(feature = "syntax")]
    pub fn detach_syntax(&mut self) -> Option<Syntax> {
        self.syntax.take()
    }

    /// The foldable range headed by `line`: the attached [`Syntax`]'s own
    /// parse tree ([`Syntax::fold_range_at`]) when one is attached and it
    /// finds something there, otherwise
    /// [`crate::view::folds::detect_indent_fold_range`]'s indentation
    /// heuristic. [`crate::view::View::toggle_fold`] is the one caller —
    /// it doesn't need to know which source produced the range, only that
    /// a `Syntax`-derived one takes priority when both could answer.
    pub(crate) fn fold_range_at(&self, line: usize) -> Option<(usize, usize)> {
        #[cfg(feature = "syntax")]
        if let Some(range) = self.syntax.as_ref().and_then(|s| s.fold_range_at(line)) {
            return Some(range);
        }
        crate::view::folds::detect_indent_fold_range(self, line)
    }

    /// Whether the attached parse tree has a foldable node starting on
    /// `line` — the existence-only counterpart to [`Self::fold_range_at`]'s
    /// `Syntax` branch that [`crate::view::View::fold_markers`] asks for
    /// every visible row, a tree descent rather than a scan (see
    /// [`quadraui_syntax::Syntax::fold_range_at`]'s own doc). Always
    /// `false` with no tree attached (or the `syntax` feature off),
    /// leaving the indent check as the only answer.
    pub(crate) fn syntax_is_fold_header(&self, line: usize) -> bool {
        #[cfg(feature = "syntax")]
        if let Some(s) = self.syntax.as_ref() {
            return s.fold_range_at(line).is_some();
        }
        let _ = line;
        false
    }

    /// Re-indents `start_line..=end_line` as one undo step — the
    /// buffer-only half of `EditorWidget`'s `=`: no cursor movement, and
    /// nothing else about [`crate::Editor`]'s own state (that's the
    /// app-layer caller's job, the same split [`crate::keymap::VimKeymap`]
    /// already draws for `<`/`>`). Each line's new depth comes from the
    /// attached [`Syntax`]'s own parse tree when one answers
    /// ([`Syntax::indent_depths`]), from [`Syntax::preserves_indent_depth`]
    /// keeping it unchanged for a whitespace-significant language
    /// (Python, YAML — normalising only which characters express it), or
    /// otherwise from [`crate::indent::reindent_lines`]'s own bracket
    /// heuristic. Returns whether anything actually changed.
    pub fn reindent_lines(
        &mut self,
        start_line: usize,
        end_line: usize,
        settings: &crate::indent::IndentSettings,
    ) -> bool {
        #[cfg(feature = "syntax")]
        let preserve_depth = self
            .syntax
            .as_ref()
            .is_some_and(Syntax::preserves_indent_depth);
        #[cfg(not(feature = "syntax"))]
        let preserve_depth = false;

        #[cfg(feature = "syntax")]
        let depth_plan = self
            .syntax
            .as_ref()
            .and_then(|s| s.indent_depths(start_line, end_line));
        #[cfg(not(feature = "syntax"))]
        let depth_plan: Option<Vec<Option<usize>>> = None;

        // Any line whose depth doesn't come from a container-tree plan —
        // `preserve_depth`'s whitespace-significant languages, but also a
        // language with no `indent_node_kinds` table, an as-yet-unparsed
        // or stale tree, or a parse error in range — falls through to the
        // bracket-depth fallback below, so it needs the same opaque mask
        // `preserve_depth` gets: otherwise that fallback reflows the
        // inside of a multi-line string, heredoc or fenced code block.
        #[cfg(feature = "syntax")]
        let opaque = if preserve_depth || depth_plan.is_none() {
            self.syntax
                .as_ref()
                .and_then(|s| s.opaque_content_lines(start_line, end_line))
        } else {
            None
        };
        #[cfg(not(feature = "syntax"))]
        let opaque: Option<Vec<bool>> = None;

        self.begin_undo_group();
        let changed = crate::indent::reindent_lines(
            self,
            start_line,
            end_line,
            settings,
            depth_plan.as_deref(),
            opaque.as_deref(),
            preserve_depth,
        );
        self.end_undo_group();
        changed
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            buffer: self.buffer.clone(),
            endings: self.endings.clone(),
            marks: self.marks.clone(),
            cursors: self.cursor_state.clone(),
            #[cfg(feature = "syntax")]
            syntax_edits: self.live_syntax_edits.clone(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot, direction: SyntaxRestoreDirection) {
        let _ = direction;
        #[cfg(feature = "syntax")]
        let transition_edits = match direction {
            SyntaxRestoreDirection::Undo => self.live_syntax_edits.clone(),
            SyntaxRestoreDirection::Redo => snapshot.syntax_edits.clone(),
            SyntaxRestoreDirection::Unknown => None,
        };
        self.buffer = snapshot.buffer;
        self.endings = snapshot.endings;
        self.marks.restore(snapshot.marks);
        self.cursor_state = snapshot.cursors;
        self.max_line_chars.set(None);
        self.revision += 1;
        self.last_line_edit.set(LineEdit::Bulk);
        #[cfg(feature = "syntax")]
        {
            self.live_syntax_edits = snapshot.syntax_edits.clone();
            if let Some(syntax) = &mut self.syntax {
                let fed_exactly = match (direction, transition_edits) {
                    (SyntaxRestoreDirection::Undo, Some(edits)) => {
                        // Each edit's own byte offsets are already
                        // expressed relative to whatever text immediately
                        // preceded *it* (see `invert_edit`'s own doc), so
                        // inverting and reversing is all `Tree::edit`
                        // needs — no text access, no diffing.
                        let inverted: Vec<InputEdit> =
                            edits.iter().rev().copied().map(invert_edit).collect();
                        feed_syntax_edits(&self.buffer, syntax, &inverted);
                        true
                    }
                    (SyntaxRestoreDirection::Redo, Some(edits)) => {
                        feed_syntax_edits(&self.buffer, syntax, &edits);
                        true
                    }
                    _ => false,
                };
                if !fed_exactly {
                    // No exact edit log for this transition (a
                    // cross-branch jump, or a step whose edits couldn't
                    // be tracked — see `Snapshot::syntax_edits`) — fall
                    // back to diffing the whole text, same as every
                    // restore did before this edit log existed.
                    syntax.reparse_incremental_owned(self.buffer.text());
                }
            }
        }
    }

    /// Applies `edit` to the buffer, shifts marks for it, keeps an
    /// attached syntax tree in sync, and — unless [`Self::current_owner`]
    /// has a [`Self::begin_undo_group`] currently open — commits it as its
    /// own undo step immediately.
    ///
    /// If a *different* owner's group is currently accumulating (set
    /// through [`Self::set_edit_owner`] before this call), that group is
    /// force-committed first — see [`Self::close_foreign_group`] — so this
    /// edit always starts its own step (or its own owner's still-open
    /// group) rather than silently joining whichever other view's Insert
    /// session happened to be in progress.
    ///
    /// An insert's `"\r\n"` and lone `"\r"` breaks are normalised to
    /// `"\n"` and remembered as that line's terminator; a bare `"\n"` gets
    /// [`Self::default_line_ending`]. Marks, the syntax tree and
    /// [`Self::take_pending_edits`] all see the normalised edit, so their
    /// positions agree with the buffer's.
    ///
    /// # Errors
    /// Returns [`EditError`] if `edit` names a position or range outside
    /// the buffer's current content; nothing is mutated.
    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        let (edit, inserted_endings) = match edit {
            Edit::Insert { pos, text } => {
                let (normalised, endings) = self.endings.normalise_inserted(&text);
                let text = normalised.unwrap_or(text);
                (Edit::insert(pos, text), endings)
            }
            other => (other, Vec::new()),
        };
        // Classified, and — for a `Single` edit — this line's own
        // pre-edit length read, before the buffer underneath it changes,
        // so `Self::max_line_chars` can be kept up to date in O(1) below
        // instead of forcing the next read to rescan every line.
        let line_edit = LineEdit::for_edit(&edit);
        let pre_edit_single_line_len = match line_edit {
            LineEdit::Single { line } => Some(self.buffer.line_len(line)),
            _ => None,
        };
        let owner = self.current_owner;
        self.close_foreign_group(owner);
        // Only commit this snapshot into `group_start` once the edit it
        // guards has actually applied: a failed edit must leave undo state
        // exactly as it found it, whether that's "no group open" (so the
        // next `apply` opens its own implicit group from the *current*
        // state) or a group `begin_undo_group` already opened (left
        // untouched either way, since `group_start` is `Some` already).
        let opened_implicit_group = self.group_start.is_none();
        if opened_implicit_group {
            self.group_start = Some((owner, self.snapshot()));
            self.group_dirty = false;
        }
        if let Err(err) = self.buffer.apply(edit.clone()) {
            if opened_implicit_group {
                self.group_start = None;
            }
            return Err(err);
        }
        // An edit just landed on the buffer: whatever group is open around
        // it is worth an undo step. `commit_group` reads this flag instead
        // of comparing the group's before/after `Snapshot`s, which would
        // otherwise walk the whole buffer on every single key.
        self.group_dirty = true;
        // The edit may have changed which line is longest. A `Single`
        // edit only ever touches one line's length, so `max_line_chars`
        // is kept current in O(1) rather than invalidated wholesale: a
        // line that grew past the cached max raises it directly; one
        // that was at the max and may have shrunk below it is the only
        // case this can't resolve without rescanning, since another line
        // could now be the true max — that one case invalidates, same as
        // every `Bulk` edit (added/removed a line, or a whole-snapshot
        // undo/redo/jump swap) still does unconditionally.
        match line_edit {
            LineEdit::Single { line } => {
                if let Some(cached) = self.max_line_chars.get() {
                    let new_len = self.buffer.line_len(line);
                    let old_len = pre_edit_single_line_len.unwrap_or(new_len);
                    if new_len > cached {
                        self.max_line_chars.set(Some(new_len));
                    } else if old_len >= cached {
                        self.max_line_chars.set(None);
                    }
                }
            }
            _ => self.max_line_chars.set(None),
        }
        self.revision += 1;
        self.last_line_edit.set(line_edit);
        self.endings.apply_edit(&edit, &inserted_endings);
        self.marks.notify_edit(&edit);
        #[cfg(feature = "syntax")]
        if let Some(syntax) = &mut self.syntax {
            // Best-effort: the buffer is already the source of truth: an
            // out-of-sync `Syntax` (which cannot happen here, since `edit`
            // just applied cleanly to the same buffer it was derived from)
            // would only cost staler highlights, never a wrong document.
            //
            // The `InputEdit` tree-sitter actually used is also recorded
            // into the currently-open group's own edit log, so an
            // eventual undo/redo of this step can replay it exactly
            // (`Self::restore`) instead of diffing the whole document.
            // Anything other than a clean incremental reparse means that
            // log can no longer be trusted for this step.
            match syntax.apply_edit(&edit) {
                Ok(SyntaxReparseOutcome::Incremental {
                    edit: input_edit, ..
                })
                // A cancelled (stale) parse still reports the same
                // `InputEdit` an uncancelled one would have — `tree.edit()`
                // already applied it, so it is just as exact to record
                // here for a later `Self::restore` replay as it would
                // have been had the parse not been cancelled; staleness
                // only affects whether *highlights* are current, not
                // whether this recorded edit is.
                | Ok(SyntaxReparseOutcome::Stale {
                    edit: Some(input_edit),
                }) => {
                    self.pending_group_syntax_edits.push(input_edit);
                }
                Ok(SyntaxReparseOutcome::Unchanged) => {}
                // `Full` and a stale first parse (`edit: None` — nothing
                // to diff against at all) record no `InputEdit`; same
                // bucket as an error, for the same reason: this step's
                // log can no longer be trusted to replay the edit exactly.
                Ok(SyntaxReparseOutcome::Full | SyntaxReparseOutcome::Stale { edit: None })
                | Err(_) => {
                    self.pending_group_syntax_edits_trustworthy = false;
                }
            }
        } else {
            // No `Syntax` is attached right now, so this step records no
            // `InputEdit`s at all — not an empty-but-trustworthy log. Left
            // untouched, `commit_group` would store `Some(vec![])`, which
            // `restore` treats identically to "nothing changed" and skips
            // re-syncing the tree once a `Syntax` is attached later.
            self.pending_group_syntax_edits_trustworthy = false;
        }
        self.pending_edits.push(edit);
        if !self.has_editor && self.pending_edits.len() > MAX_PENDING_EDITS {
            self.pending_edits.remove(0);
        }
        if self.depth_for(owner) == 0 {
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

    /// [`Self::current_owner`]'s own nesting depth of open
    /// [`Self::begin_undo_group`] calls — `0` if it has none open, whether
    /// or not some *other* owner does.
    fn depth_for(&self, owner: Option<u64>) -> usize {
        self.group_depth.get(&owner).copied().unwrap_or(0)
    }

    /// If a group is currently accumulating for an owner other than
    /// `owner`, force-commits it now as its own step, so `owner`'s next
    /// edit never silently joins it. A no-op when no group is open, or
    /// the open one already belongs to `owner` — e.g. two calls in a row
    /// from the same view mid-Insert, which must keep accumulating into
    /// the *same* group rather than each splitting it.
    fn close_foreign_group(&mut self, owner: Option<u64>) {
        if matches!(&self.group_start, Some((o, _)) if *o != owner) {
            self.commit_group();
        }
    }

    /// Starts (or extends) a group of edits the undo history treats as one
    /// step — driven by [`quadraui_text::Effect::UndoGroupBegin`]. Scoped
    /// to [`Self::current_owner`]: if a *different* owner's group is
    /// currently open, it is force-committed first, so this owner's group
    /// starts clean from the document's state right now rather than
    /// absorbing whatever the other owner had already accumulated.
    pub fn begin_undo_group(&mut self) {
        let owner = self.current_owner;
        self.close_foreign_group(owner);
        if self.depth_for(owner) == 0 && self.group_start.is_none() {
            self.group_start = Some((owner, self.snapshot()));
            self.group_dirty = false;
        }
        *self.group_depth.entry(owner).or_insert(0) += 1;
    }

    /// Ends [`Self::current_owner`]'s innermost open group —
    /// [`quadraui_text::Effect::UndoGroupEnd`]. Commits the group once
    /// every matching `begin_undo_group` for this owner has ended. A
    /// no-op for an owner with no group open.
    pub fn end_undo_group(&mut self) {
        let owner = self.current_owner;
        let Some(depth) = self.group_depth.get_mut(&owner) else {
            return;
        };
        *depth = depth.saturating_sub(1);
        if *depth == 0 {
            self.commit_group();
        }
    }

    /// Commits the currently open group, if [`Self::group_dirty`] says it
    /// actually changed anything — an O(1) check, replacing a before/after
    /// [`Snapshot`] content comparison that used to cost O(document size)
    /// on every single call, including the common case of a key that opens
    /// and closes an empty group around a pure cursor motion.
    fn commit_group(&mut self) {
        let Some((_, before)) = self.group_start.take() else {
            return;
        };
        let dirty = std::mem::take(&mut self.group_dirty);
        // Taken (and the trust flag reset) unconditionally, mirroring
        // `group_dirty` right above: a group that opened and closed
        // without `dirty` ever going `true` must not leave anything
        // behind for the *next* group to inherit either.
        #[cfg(feature = "syntax")]
        let group_edits = std::mem::take(&mut self.pending_group_syntax_edits);
        #[cfg(feature = "syntax")]
        let group_edits_trustworthy =
            std::mem::replace(&mut self.pending_group_syntax_edits_trustworthy, true);
        if dirty {
            #[cfg(feature = "syntax")]
            {
                self.live_syntax_edits = group_edits_trustworthy.then_some(group_edits);
            }
            let after = self.snapshot();
            self.undo.commit(before, after);
        }
    }

    /// Undoes one step (or one whole group). `false` if there's nothing to
    /// undo, or [`Self::current_owner`] still has a [`Self::begin_undo_group`]
    /// open — a *different* owner's open group does not block this: it is
    /// force-committed first (see [`Self::close_foreign_group`]), so its
    /// progress so far becomes the very step this call may then undo.
    pub fn undo(&mut self) -> bool {
        let owner = self.current_owner;
        if self.depth_for(owner) > 0 {
            return false;
        }
        self.close_foreign_group(owner);
        match self.undo.undo(self.snapshot()) {
            Some(prior) => {
                self.restore(prior, SyntaxRestoreDirection::Undo);
                true
            }
            None => false,
        }
    }

    /// Redoes one step. `false` if there's nothing to redo, or
    /// [`Self::current_owner`] still has a [`Self::begin_undo_group`] open
    /// — see [`Self::undo`] for why a *different* owner's open group
    /// doesn't block this either.
    pub fn redo(&mut self) -> bool {
        let owner = self.current_owner;
        if self.depth_for(owner) > 0 {
            return false;
        }
        self.close_foreign_group(owner);
        match self.undo.redo(self.snapshot()) {
            Some(next) => {
                self.restore(next, SyntaxRestoreDirection::Redo);
                true
            }
            None => false,
        }
    }

    /// Whether [`Self::undo`] has a step to take once any open
    /// [`Self::begin_undo_group`] closes: the committed history isn't
    /// empty, or an open group has already changed the document (closing
    /// it commits that change as a step). For the group's own owner,
    /// `undo` still refuses until the group closes; for a *different*
    /// owner, it force-commits the group and succeeds right away.
    pub fn can_undo(&self) -> bool {
        self.undo.can_undo() || (self.group_start.is_some() && self.group_dirty)
    }

    /// [`Self::can_undo`]'s counterpart. Unlike it, this can go stale
    /// while a [`Self::begin_undo_group`] is open: if the group has
    /// already edited the text, closing it records a new undo step, which
    /// discards the redo history this reports on.
    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// How many consecutive [`Self::redo`] steps an [`UndoKind::Linear`]
    /// history holds: `0` right after a fresh commit, one more after
    /// every [`Self::undo`], one fewer after every [`Self::redo`]. A
    /// caller comparing two readings taken around some other code learns
    /// exactly how far, and which way, that code moved the history.
    /// `None` on [`UndoKind::Tree`], whose position
    /// [`Self::undo_tree_current_id`] names exactly instead.
    pub fn linear_redo_depth(&self) -> Option<usize> {
        self.undo.linear_redo_depth()
    }

    /// Drops all undo history. Subsequent edits can still be undone, but
    /// never back past this point.
    pub fn clear_undo_history(&mut self) {
        self.undo.clear();
        self.group_start = None;
        self.group_depth.clear();
        #[cfg(feature = "syntax")]
        {
            self.pending_group_syntax_edits.clear();
            self.pending_group_syntax_edits_trustworthy = true;
        }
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
    /// [`UndoKind::Linear`], an unknown `id`, or a still-open undo group
    /// of [`Self::current_owner`]'s own — see [`Self::undo`] for why a
    /// *different* owner's open group doesn't block this either.
    pub fn undo_tree_jump_to(&mut self, id: usize) -> bool {
        let owner = self.current_owner;
        if self.depth_for(owner) > 0 {
            return false;
        }
        self.close_foreign_group(owner);
        match self.undo.tree_jump_to(id) {
            Some(state) => {
                // A tree jump can cross several edges at once (or move
                // sideways to an abandoned sibling branch); no single
                // edit list describes that whole move, so this always
                // takes `Self::restore`'s diff-based fallback rather than
                // the single-edge `Undo`/`Redo` paths `Self::undo`/
                // `Self::redo` use.
                self.restore(state, SyntaxRestoreDirection::Unknown);
                true
            }
            None => false,
        }
    }
}

/// Which direction [`Document::restore`] is crossing the undo history in
/// — read only by the `#[cfg(feature = "syntax")]` half of it, to know
/// whether an attached `Syntax` can be caught up with the exact recorded
/// `InputEdit`s of a single edge ([`Document::undo`]/[`Document::redo`])
/// or must fall back to diffing the whole text
/// ([`Document::undo_tree_jump_to`], which can cross several edges at
/// once with no single edit list describing the whole jump).
#[derive(Clone, Copy)]
enum SyntaxRestoreDirection {
    /// Feed [`Document::live_syntax_edits`] — the edits that produced
    /// the *current*, about-to-be-left state — inverted, in reverse
    /// order.
    Undo,
    /// Feed the restored [`Snapshot`]'s own `syntax_edits` — the edits
    /// that produced *it* — forward, in order.
    Redo,
    /// No single edit list describes this transition: diff instead.
    Unknown,
}

/// Feeds `edits` to `syntax`'s tree — one cheap `Tree::edit` call each,
/// no text touched — then one incremental reparse read through
/// [`RopeBuffer::chunk_at_byte`]'s chunked access to `buffer` (already
/// holding the restored text by the time [`Document::restore`] calls
/// this), instead of [`Syntax::reparse_incremental_owned`] rebuilding
/// and diffing the whole document. `edits` must already be in the order
/// `Document::restore` determined for the transition (a redo's own
/// recorded edits forward, or an undo's inverted and reversed).
#[cfg(feature = "syntax")]
fn feed_syntax_edits(buffer: &RopeBuffer, syntax: &mut Syntax, edits: &[InputEdit]) {
    let new_len = buffer.len_bytes();
    let _ = syntax.reparse_with_edits_from_chunks(edits, new_len, |i| buffer.chunk_at_byte(i));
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
    fn linear_redo_depth_counts_queued_redos_and_is_none_on_a_tree() {
        let mut doc = Document::from_text("a", UndoKind::Linear);
        assert_eq!(doc.linear_redo_depth(), Some(0));
        doc.apply(Edit::insert(pos(0, 1), "b")).unwrap();
        doc.apply(Edit::insert(pos(0, 2), "c")).unwrap();
        assert!(doc.undo());
        assert_eq!(doc.linear_redo_depth(), Some(1));
        assert!(doc.undo());
        assert_eq!(doc.linear_redo_depth(), Some(2));
        assert!(doc.redo());
        assert_eq!(doc.linear_redo_depth(), Some(1));
        doc.apply(Edit::insert(pos(0, 0), "z")).unwrap();
        assert_eq!(
            doc.linear_redo_depth(),
            Some(0),
            "a fresh commit discards every queued redo"
        );

        let tree = Document::from_text("a", UndoKind::Tree);
        assert_eq!(tree.linear_redo_depth(), None);
    }

    #[test]
    fn revision_bumps_on_every_content_change_including_undo_and_redo() {
        let mut doc = Document::from_text("hello", UndoKind::Linear);
        let after_load = doc.revision();
        doc.apply(Edit::insert(pos(0, 5), " world")).unwrap();
        let after_apply = doc.revision();
        assert_ne!(
            after_apply, after_load,
            "a successful apply bumps the revision"
        );
        assert!(doc.undo());
        let after_undo = doc.revision();
        assert_ne!(
            after_undo, after_apply,
            "undo restores a different snapshot, not a replayed edit, but still bumps the revision"
        );
        assert!(doc.redo());
        let after_redo = doc.revision();
        assert_ne!(
            after_redo, after_undo,
            "redo restores a different snapshot too"
        );
    }

    #[test]
    fn last_line_edit_classifies_what_each_kind_of_edit_touched() {
        let mut doc = Document::from_text("one\ntwo\nthree", UndoKind::Linear);
        assert_eq!(doc.last_line_edit(), LineEdit::None);

        doc.apply(Edit::insert(pos(1, 3), "!")).unwrap();
        assert_eq!(doc.last_line_edit(), LineEdit::Single { line: 1 });

        doc.apply(Edit::delete(range((1, 0), (1, 1)))).unwrap();
        assert_eq!(doc.last_line_edit(), LineEdit::Single { line: 1 });

        // An inserted newline adds a line -- not a single-line touch.
        doc.apply(Edit::insert(pos(0, 3), "\nnew")).unwrap();
        assert_eq!(doc.last_line_edit(), LineEdit::Bulk);

        // A delete spanning more than one line removes one -- also not
        // single-line, even though it's one `Edit`.
        doc.apply(Edit::insert(pos(0, 0), "x\ny\n")).unwrap();
        doc.apply(Edit::delete(range((0, 0), (1, 1)))).unwrap();
        assert_eq!(doc.last_line_edit(), LineEdit::Bulk);

        // Undo/redo restore a whole snapshot, not a replayed `Edit`.
        assert!(doc.undo());
        assert_eq!(doc.last_line_edit(), LineEdit::Bulk);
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
    fn can_undo_counts_an_open_group_only_once_it_has_changed_the_text() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        doc.begin_undo_group();
        assert!(!doc.can_undo(), "an empty open group commits nothing");
        doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
        assert!(doc.can_undo());
        assert!(!doc.undo(), "the group's own owner must close it first");
        doc.end_undo_group();
        assert!(doc.undo());
        assert_eq!(doc.text(), "");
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
    fn a_group_whose_edits_cancel_out_still_commits_a_step() {
        // `commit_group` now commits on whether an edit was *applied*, not
        // on comparing the group's before/after content: catching this
        // exact cancellation would mean comparing the whole buffer on
        // every group, including the empty ones a pure motion opens and
        // closes on every key. A group that calls `apply` at all is
        // committed, even when, as here, its net effect on the text is
        // nothing.
        let mut doc = Document::from_text("abc", UndoKind::Linear);
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "x")).unwrap();
        doc.apply(Edit::delete(range((0, 0), (0, 1)))).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "abc");
        assert!(doc.can_undo());
    }

    #[test]
    fn a_group_with_no_apply_call_records_no_undo_step() {
        // The common case `a_group_whose_edits_cancel_out_still_commits_a_step`
        // is the exception to: a group opened and closed around a pure
        // motion, with no `apply` call at all, still commits nothing.
        let mut doc = Document::from_text("abc", UndoKind::Linear);
        doc.begin_undo_group();
        doc.end_undo_group();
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

    /// `undo()`/`restore()` must give back the line endings too, not an
    /// LF-normalised approximation of a CRLF file.
    #[test]
    fn undo_round_trips_crlf_line_endings_exactly() {
        let mut doc = Document::from_text("a\r\nb\r\nc", UndoKind::Linear);
        doc.apply(Edit::insert(pos(1, 0), "X\n")).unwrap();
        assert_eq!(doc.to_text_with_endings(), "a\r\nX\r\nb\r\nc");
        assert!(doc.undo());
        assert_eq!(
            doc.to_text_with_endings(),
            "a\r\nb\r\nc",
            "undo must restore the exact CRLF content, not an LF-normalised approximation"
        );
        assert!(doc.redo());
        assert_eq!(doc.to_text_with_endings(), "a\r\nX\r\nb\r\nc");
    }

    #[test]
    fn max_line_chars_invalidates_on_edit_and_on_undo() {
        let mut doc = Document::from_text("short\nlongest line", UndoKind::Linear);
        assert_eq!(doc.max_line_chars(), 12);
        doc.apply(Edit::insert(pos(0, 5), " now even longer"))
            .unwrap();
        assert_eq!(doc.max_line_chars(), 21, "the cache must not go stale");
        assert!(doc.undo());
        assert_eq!(
            doc.max_line_chars(),
            12,
            "undo must invalidate the cache too, not just a fresh apply"
        );
    }

    #[test]
    fn max_line_chars_stays_correct_through_single_line_edits_that_grow_or_shrink_it() {
        let mut doc = Document::from_text("short\nlongest line\nmid", UndoKind::Linear);
        assert_eq!(doc.max_line_chars(), 12); // "longest line"

        // Growing a line that isn't the longest leaves the max untouched.
        doc.apply(Edit::insert(pos(0, 5), "er")).unwrap(); // "shorter"
        assert_eq!(doc.max_line_chars(), 12);

        // Growing the already-longest line raises the cached max in place.
        doc.apply(Edit::insert(pos(1, 12), "!!")).unwrap(); // "longest line!!"
        assert_eq!(doc.max_line_chars(), 14);

        // Shrinking a line that was never the max leaves it unaffected.
        doc.apply(Edit::delete(Range::new(pos(2, 0), pos(2, 3))))
            .unwrap(); // "mid" -> ""
        assert_eq!(doc.max_line_chars(), 14);

        // Shrinking the line that *was* the max forces the next read to
        // find the new true max, rather than serving the stale value or
        // the shrunk line's own new (smaller) length.
        doc.apply(Edit::delete(Range::new(pos(1, 0), pos(1, 14))))
            .unwrap(); // "longest line!!" -> ""
        assert_eq!(doc.max_line_chars(), 7); // "shorter"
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

    #[test]
    fn set_history_limit_caps_how_far_undo_can_go_back() {
        let mut doc = Document::from_text("", UndoKind::Linear);
        assert_eq!(doc.history_limit(), None, "unbounded by default");
        doc.set_history_limit(Some(2));
        assert_eq!(doc.history_limit(), Some(2));
        for ch in ["a", "b", "c"] {
            doc.apply(Edit::insert(pos(0, doc.line(0).unwrap().len()), ch))
                .unwrap();
        }
        assert_eq!(doc.text(), "abc");
        assert!(doc.undo());
        assert_eq!(doc.text(), "ab");
        assert!(doc.undo());
        assert_eq!(doc.text(), "a");
        assert!(
            !doc.undo(),
            "the oldest step (inserting \"a\") must have been dropped by the cap"
        );
    }

    /// An edit from a *different* owner than whoever has the currently
    /// open explicit group must close that group as its own step instead
    /// of joining it, and `undo()` from that different owner must not be
    /// blocked by the open group either — `crate::view::Editor` tags each
    /// view's own edits with [`Document::set_edit_owner`]; this exercises
    /// the same mechanism directly at the `Document` level.
    #[test]
    fn an_edit_from_a_different_owner_closes_the_open_group() {
        let mut doc = Document::from_text("hi", UndoKind::Linear);

        doc.set_edit_owner(Some(1));
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "a")).unwrap();
        doc.apply(Edit::insert(pos(0, 1), "b")).unwrap();
        assert_eq!(doc.text(), "abhi");

        // Owner 1's group is still open; owner 2 is a different view
        // making its own edit.
        doc.set_edit_owner(Some(2));
        doc.apply(Edit::delete(range((0, 2), (0, 3)))).unwrap(); // delete 'h'
        assert_eq!(doc.text(), "abi");

        // The bug: undo from owner 2 must succeed right now, not be
        // blocked by owner 1's still-open group.
        assert!(doc.undo());
        assert_eq!(
            doc.text(),
            "abhi",
            "the first undo must revert only owner 2's delete"
        );
        assert!(doc.undo());
        assert_eq!(
            doc.text(),
            "hi",
            "the second undo must revert owner 1's whole typed session, \
             proving it was split into its own step rather than merged \
             with owner 2's edit"
        );

        // Owner 1 resumes and ends its group: nothing changed since the
        // interruption, so this records no further step.
        doc.set_edit_owner(Some(1));
        doc.end_undo_group();
        assert!(!doc.can_undo());
    }

    /// A host driving the same owner id a `crate::view::Editor` just left
    /// an explicit group open for (`Self::current_owner` never moved away
    /// from it, since [`Document::set_edit_owner`] is `pub(crate)`-only)
    /// must not have its own [`Document::begin_undo_group`]/`apply`/
    /// `end_undo_group` call silently fold into that still-open group —
    /// without [`Document::close_pending_undo_group`], undoing once the
    /// burst eventually closes discards the host's edit *and* everything
    /// the still-open group had already accumulated, in one step. This is
    /// the exact repro reported against a host find-and-replace: type
    /// "foo", replace with "qux" through a path that never closes the
    /// pending burst, then undo once — expected to restore "foo", not wipe
    /// the buffer.
    #[test]
    fn a_host_begin_undo_group_without_closing_pending_first_merges_into_it() {
        let mut doc = Document::from_text("", UndoKind::Linear);

        // A keymap-driven typing burst, still open — e.g. the user hasn't
        // paused long enough for VS Code's own burst boundary yet.
        doc.set_edit_owner(Some(1));
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
        assert_eq!(doc.text(), "foo");

        // The host (no `Editor`/`View` of its own) calls `Document`
        // directly, with `current_owner` still stuck at `Some(1)` from
        // the burst above: its own nested begin/end only narrows the
        // burst's depth back to where it was, rather than closing it.
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 3), "qux")).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "fooqux");

        // The burst's own eventual close (e.g. `Ctrl+Z` itself ending the
        // burst right before undoing, through `crate::view::Editor::
        // close_undo_burst`) now commits "foo"+"qux" as one merged step,
        // since the host's edit never split it.
        doc.end_undo_group();

        // Reproduces the reported corruption: one `undo()` wipes the
        // whole buffer instead of only reverting the host's own "qux".
        assert!(doc.undo());
        assert_eq!(
            doc.text(),
            "",
            "demonstrates the bug: the host's edit merged into the \
             still-open burst, so undoing it discards \"foo\" too"
        );
    }

    /// [`Document::close_pending_undo_group`] called first fixes the
    /// scenario above: the host's edit becomes its own step, and the
    /// burst it interrupted is preserved as a separate, earlier step.
    #[test]
    fn close_pending_undo_group_lets_a_host_edit_stay_its_own_step() {
        let mut doc = Document::from_text("", UndoKind::Linear);

        doc.set_edit_owner(Some(1));
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 0), "foo")).unwrap();
        assert_eq!(doc.text(), "foo");

        doc.close_pending_undo_group();
        doc.begin_undo_group();
        doc.apply(Edit::insert(pos(0, 3), "qux")).unwrap();
        doc.end_undo_group();
        assert_eq!(doc.text(), "fooqux");

        assert!(doc.undo());
        assert_eq!(
            doc.text(),
            "foo",
            "the host's own \"qux\" must undo on its own, leaving the \
             interrupted burst's \"foo\" untouched"
        );
        assert!(doc.undo());
        assert_eq!(doc.text(), "", "the burst undoes as its own step too");
    }

    /// Load/save fidelity: line endings, final newline and encoding survive
    /// a `from_bytes` → edit → `to_bytes` round trip.
    mod file_round_trip {
        use super::*;
        use proptest::prelude::*;

        #[test]
        fn crlf_file_saves_as_crlf() {
            let doc = Document::from_bytes(b"a\r\nb\r\n", UndoKind::Linear).unwrap();
            assert_eq!(doc.text(), "a\nb\n");
            assert_eq!(doc.line_count(), 3);
            assert_eq!(doc.line(0).as_deref(), Some("a"));
            assert_eq!(doc.to_bytes(), b"a\r\nb\r\n");
            assert_eq!(doc.line_ending(), LineEndingSummary::Crlf);
            assert!(doc.has_final_newline());
        }

        #[test]
        fn no_final_newline_is_preserved() {
            let doc = Document::from_bytes(b"a\r\nb", UndoKind::Linear).unwrap();
            assert!(!doc.has_final_newline());
            assert_eq!(doc.to_bytes(), b"a\r\nb");
            assert!(!Document::from_text("", UndoKind::Linear).has_final_newline());
        }

        #[test]
        fn bom_is_preserved_and_kept_out_of_the_text() {
            let doc = Document::from_bytes(b"\xEF\xBB\xBFhi\n", UndoKind::Linear).unwrap();
            assert_eq!(doc.encoding(), Encoding::Utf8Bom);
            assert_eq!(doc.text(), "hi\n");
            assert_eq!(doc.to_bytes(), b"\xEF\xBB\xBFhi\n");
        }

        #[test]
        fn binary_and_invalid_utf8_are_refused() {
            assert_eq!(
                Document::from_bytes(b"a\0b", UndoKind::Linear).err(),
                Some(DecodeError::NulByte)
            );
            assert_eq!(
                Document::from_bytes(&[0x80, 0x81], UndoKind::Linear).err(),
                Some(DecodeError::InvalidUtf8)
            );
        }

        #[test]
        fn from_text_keeps_endings_too() {
            let doc = Document::from_text("a\r\nb\rc\nd", UndoKind::Linear);
            assert_eq!(doc.text(), "a\nb\nc\nd");
            assert_eq!(doc.to_text_with_endings(), "a\r\nb\rc\nd");
            assert_eq!(doc.line_ending(), LineEndingSummary::Mixed);
        }

        #[test]
        fn typed_newline_gets_the_documents_ending() {
            let mut doc = Document::from_bytes(b"ab\r\ncd\r\n", UndoKind::Linear).unwrap();
            doc.apply(Edit::insert(pos(0, 1), "\n")).unwrap();
            assert_eq!(doc.to_bytes(), b"a\r\nb\r\ncd\r\n");
        }

        #[test]
        fn pasted_crlf_and_cr_are_normalised_with_positions_agreeing() {
            let mut doc = Document::from_text("xy", UndoKind::Linear);
            let id = doc.insert_mark(range((0, 1), (0, 2)), None);
            doc.apply(Edit::insert(pos(0, 1), "1\r\n2\r3")).unwrap();
            assert_eq!(doc.text(), "x1\n2\n3y");
            assert_eq!(doc.to_text_with_endings(), "x1\r\n2\r3y");
            assert_eq!(doc.mark(id).unwrap().range, range((2, 1), (2, 2)));
            assert_eq!(
                doc.take_pending_edits(),
                vec![Edit::insert(pos(0, 1), "1\n2\n3")]
            );
        }

        #[test]
        fn joining_lines_keeps_the_lower_lines_terminator() {
            let mut doc = Document::from_bytes(b"a\nb\r\nc\rd", UndoKind::Linear).unwrap();
            // `J` on line 0: delete the break between "a" and "b".
            doc.apply(Edit::delete(range((0, 1), (1, 0)))).unwrap();
            assert_eq!(doc.to_bytes(), b"ab\r\nc\rd");
            // `dd` on line 1 ("c").
            doc.apply(Edit::delete(range((1, 0), (2, 0)))).unwrap();
            assert_eq!(doc.to_bytes(), b"ab\r\nd");
        }

        #[test]
        fn convert_line_endings_is_one_undo_step() {
            let mut doc = Document::from_bytes(b"a\r\nb\nc", UndoKind::Linear).unwrap();
            doc.convert_line_endings(LineEnding::Lf);
            assert_eq!(doc.to_bytes(), b"a\nb\nc");
            assert_eq!(doc.line_ending(), LineEndingSummary::Lf);
            assert_eq!(doc.default_line_ending(), LineEnding::Lf);
            assert!(doc.undo());
            assert_eq!(doc.to_bytes(), b"a\r\nb\nc");
            doc.convert_line_endings(LineEnding::Crlf);
            doc.convert_line_endings(LineEnding::Crlf);
            assert!(doc.undo());
            assert!(!doc.undo(), "a no-op conversion records no step");
        }

        #[test]
        fn set_encoding_drops_a_bom_on_save() {
            let mut doc = Document::from_bytes(b"\xEF\xBB\xBFhi", UndoKind::Linear).unwrap();
            doc.set_encoding(Encoding::Utf8);
            assert_eq!(doc.to_bytes(), b"hi");
        }

        #[test]
        fn utf16_file_round_trips_through_a_document() {
            let mut bytes = vec![0xFF, 0xFE];
            for unit in "h\u{e9}\r\nx".encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            let doc = Document::from_bytes(&bytes, UndoKind::Linear).unwrap();
            assert_eq!(doc.text(), "h\u{e9}\nx");
            assert_eq!(doc.to_bytes(), bytes);
        }

        fn line_content() -> impl Strategy<Value = String> {
            proptest::collection::vec(
                prop_oneof![
                    Just('a'),
                    Just('z'),
                    Just(' '),
                    Just('\t'),
                    Just('\u{e9}'),
                    Just('\u{4e2d}'),
                    Just('\u{1F600}'),
                ],
                0..6,
            )
            .prop_map(|chars| chars.into_iter().collect())
        }

        fn ending() -> impl Strategy<Value = &'static str> {
            prop_oneof![Just("\n"), Just("\r\n"), Just("\r")]
        }

        /// `(lines, terminators, bom)`: one terminator per line, or one
        /// fewer for a file with no final newline. Excludes the one shape
        /// whose bytes don't say what it is: a lone `"\r"` followed by an
        /// empty `"\n"`-terminated line reads back as a single `"\r\n"`.
        fn file() -> impl Strategy<Value = (Vec<String>, Vec<&'static str>, bool)> {
            (1usize..8, any::<bool>(), any::<bool>())
                .prop_flat_map(|(n, bom, final_nl)| {
                    let breaks = if final_nl { n } else { n - 1 };
                    (
                        proptest::collection::vec(line_content(), n),
                        proptest::collection::vec(ending(), breaks),
                        Just(bom),
                    )
                })
                .prop_filter("lone CR then an empty LF line", |(lines, ends, _)| {
                    !(0..ends.len().saturating_sub(1))
                        .any(|i| ends[i] == "\r" && lines[i + 1].is_empty() && ends[i + 1] == "\n")
                })
        }

        /// The file's bytes: optional UTF-8 BOM, then each line followed by
        /// its terminator, if it has one.
        fn assemble(lines: &[String], ends: &[&str], bom: bool) -> Vec<u8> {
            let mut out = if bom {
                b"\xEF\xBB\xBF".to_vec()
            } else {
                Vec::new()
            };
            for (i, line) in lines.iter().enumerate() {
                out.extend_from_slice(line.as_bytes());
                if let Some(end) = ends.get(i) {
                    out.extend_from_slice(end.as_bytes());
                }
            }
            out
        }

        proptest! {
            /// Load then save with no edits is byte-identical, whatever mix
            /// of terminators, BOM and final newline the file has.
            #[test]
            fn load_then_save_is_byte_identical((lines, ends, bom) in file()) {
                let bytes = assemble(&lines, &ends, bom);
                let doc = Document::from_bytes(&bytes, UndoKind::Linear).unwrap();
                prop_assert_eq!(doc.to_bytes(), bytes);
            }

            /// Editing one line of a mixed file changes only that line's
            /// bytes: every other line and every terminator stays put.
            #[test]
            fn editing_one_line_changes_only_that_lines_bytes(
                (lines, ends, bom) in file(),
                pick in any::<proptest::sample::Index>(),
                delete_first in any::<bool>(),
            ) {
                let bytes = assemble(&lines, &ends, bom);
                let mut doc = Document::from_bytes(&bytes, UndoKind::Linear).unwrap();
                let target = pick.index(lines.len());
                let mut expected_lines = lines.clone();
                if delete_first && !lines[target].is_empty() {
                    doc.apply(Edit::delete(range((target, 0), (target, 1)))).unwrap();
                    expected_lines[target] = lines[target].chars().skip(1).collect();
                } else {
                    doc.apply(Edit::insert(pos(target, 0), "Q\u{e9}")).unwrap();
                    expected_lines[target] = format!("Q\u{e9}{}", lines[target]);
                }
                let expected = assemble(&expected_lines, &ends, bom);
                prop_assert_eq!(doc.to_bytes(), expected);
                prop_assert!(doc.undo());
                prop_assert_eq!(doc.to_bytes(), bytes);
            }
        }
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

        #[test]
        fn undo_redo_round_trip_keeps_the_syntax_tree_in_sync() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            doc.apply(Edit::insert(pos(0, 0), "struct Foo;\n")).unwrap();
            let after_insert = doc.syntax().unwrap().extract_highlights(&doc.text());

            assert!(doc.undo());
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            assert_eq!(doc.text(), "fn main() {}");

            assert!(doc.redo());
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            assert_eq!(doc.text(), "struct Foo;\nfn main() {}");
            assert_eq!(
                doc.syntax().unwrap().extract_highlights(&doc.text()),
                after_insert,
                "redo must restore the same highlight set the original edit produced"
            );
        }

        /// A whole grouped undo step (several [`Document::apply`] calls
        /// between [`Document::begin_undo_group`]/[`Document::end_undo_group`])
        /// must undo/redo as cleanly as the single-edit case above — each
        /// edit's own recorded `InputEdit` replayed through
        /// `Syntax::reparse_with_edits_from_chunks`, not a diff of the
        /// whole text.
        #[test]
        fn grouped_undo_redo_keeps_the_syntax_tree_in_sync() {
            let mut doc = Document::from_text("fn main() {\n}\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));

            doc.begin_undo_group();
            doc.apply(Edit::insert(pos(1, 0), "    let x = 1;\n"))
                .unwrap();
            doc.apply(Edit::insert(pos(2, 0), "    let y = 2;\n"))
                .unwrap();
            doc.apply(Edit::delete(range((1, 10), (1, 11)))).unwrap(); // "=" -> ""
            doc.apply(Edit::insert(pos(1, 10), "z")).unwrap();
            doc.end_undo_group();
            let after = doc.text();
            let after_highlights = doc.syntax().unwrap().extract_highlights(&doc.text());

            assert!(doc.undo());
            assert_eq!(doc.text(), "fn main() {\n}\n");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            let mut fresh_seed = Syntax::new_for_language(SyntaxLanguage::Rust);
            assert_eq!(
                doc.syntax().unwrap().extract_highlights(&doc.text()),
                fresh_seed.parse("fn main() {\n}\n")
            );

            assert!(doc.redo());
            assert_eq!(doc.text(), after);
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
            assert_eq!(
                doc.syntax().unwrap().extract_highlights(&doc.text()),
                after_highlights,
                "redo must restore the same highlight set the grouped edit originally produced"
            );
        }

        /// Reattaching a fresh `Syntax` mid-history (after `detach_syntax`,
        /// or just a second `attach_syntax` call) must not let the next
        /// undo replay `InputEdit`s recorded against a tree this one never
        /// saw — `Document::attach_syntax` resets the edit log, so this
        /// falls back to `Syntax::reparse_incremental_owned`'s diff
        /// instead, and still lands on the right text.
        #[test]
        fn reattaching_syntax_mid_history_falls_back_correctly_on_the_next_undo() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            doc.apply(Edit::insert(pos(0, 0), "struct Foo;\n")).unwrap();

            let detached = doc.detach_syntax();
            assert!(detached.is_some());
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));

            assert!(doc.undo());
            assert_eq!(doc.text(), "fn main() {}");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
        }

        /// Steps committed with no `Syntax` attached at all must not leave
        /// behind a trusted-but-empty edit log: `Document::apply` has
        /// nothing to push into `pending_group_syntax_edits` for them, so
        /// it must mark the step untrustworthy itself, the same way a
        /// failed/full reparse does. Otherwise `commit_group` stores
        /// `Some(vec![])`, which `restore` treats exactly like "nothing
        /// changed" and skips re-syncing the tree once a `Syntax` is
        /// attached later — leaving it stuck on stale text through every
        /// undo and redo across that point in history.
        #[test]
        fn undoing_past_edits_made_before_syntax_was_attached_stays_in_sync() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Linear);
            doc.apply(Edit::insert(pos(0, 0), "struct Foo;\n")).unwrap();
            doc.apply(Edit::insert(pos(0, 0), "struct Bar;\n")).unwrap();

            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));

            assert!(doc.undo());
            assert_eq!(doc.text(), "struct Foo;\nfn main() {}");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));

            assert!(doc.undo());
            assert_eq!(doc.text(), "fn main() {}");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));

            assert!(doc.redo());
            assert_eq!(doc.text(), "struct Foo;\nfn main() {}");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));

            assert!(doc.redo());
            assert_eq!(doc.text(), "struct Bar;\nstruct Foo;\nfn main() {}");
            assert_eq!(doc.syntax().unwrap().text(), Some(doc.text().as_str()));
        }

        #[test]
        fn attach_syntax_skips_a_document_past_the_size_limit() {
            // One line long enough on its own to push the document's text
            // past `Document::SYNTAX_MAX_BYTES`, so `attach_syntax` leaves
            // it as plain text rather than running a first full parse.
            let huge = "x".repeat(Document::SYNTAX_MAX_BYTES + 1);
            let mut doc = Document::from_text(&huge, UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            assert!(
                doc.syntax().is_none(),
                "a document past the size limit must not get an attached Syntax"
            );
        }

        #[test]
        fn attach_syntax_parses_a_document_under_the_size_limit() {
            let mut doc = Document::from_text("fn main() {}", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            assert!(doc.syntax().is_some());
        }

        /// Once the first parse is done, undoing a single edit on a
        /// 100k-line file must cost nowhere near what
        /// `Syntax::reparse_incremental_owned`'s full-text diff and
        /// rebuild would. `Document::restore` instead replays the
        /// edit's own recorded `InputEdit` through
        /// `Syntax::reparse_with_edits_from_chunks`, reading the
        /// restored text through `RopeBuffer::chunk_at_byte` rather than
        /// assembling and diffing it first. A debug build on a loaded CI
        /// runner can't promise a release-build bound this tight, so
        /// this keeps a generous debug ceiling too; the release run is
        /// the one the tight bound is actually about.
        #[test]
        fn undo_on_a_100k_line_file_is_fast_after_the_first_parse() {
            const LINES: usize = 100_000;
            // Nested functions with real bodies (~20 lines each), not one
            // top-level item per line: a real 100k-line Rust file is a
            // few thousand top-level items at most, never one per source
            // line, and tree-sitter's own incremental reparse/diff cost
            // scales with top-level sibling count, not file size.
            let mut text = String::with_capacity(LINES * 24);
            let mut remaining = LINES;
            let mut fn_i = 0usize;
            while remaining > 2 {
                let body = 20.min(remaining - 2);
                text.push_str(&format!("fn f{fn_i}() {{\n"));
                for j in 0..body {
                    text.push_str(&format!("    let v{j} = {j};\n"));
                }
                text.push_str("}\n");
                remaining -= body + 2;
                fn_i += 1;
            }

            let mut doc = Document::from_text(&text, UndoKind::Linear);
            // This test is about the exact-edit-log undo fast path, not
            // about `Syntax`'s own parse budget (covered on its own in
            // `quadraui-syntax/tests/incremental.rs`'s `budget` module): a
            // debug build is slow enough that the default budget can
            // leave even this file's very first parse incomplete, and
            // nothing drives it to completion here (no `EditorWidget` —
            // see `Syntax::continue_parse`'s own doc for what that needs).
            // Without a finished tree to diff against, every edit falls
            // back to the slow whole-document path this test exists to
            // rule out.
            let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
            syntax.set_parse_budget(None);
            doc.attach_syntax(syntax);

            let mid_line = text[..text.len() / 2].matches('\n').count();
            doc.apply(Edit::insert(pos(mid_line, 0), "    // x\n"))
                .unwrap();

            const BOUND_MS: f64 = if cfg!(debug_assertions) { 300.0 } else { 8.0 };
            let start = std::time::Instant::now();
            assert!(doc.undo());
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(doc.text(), text);
            assert!(
                elapsed_ms < BOUND_MS,
                "undo on a 100k-line file took {elapsed_ms:.3}ms, over the {BOUND_MS}ms bound"
            );
        }
    }

    /// `Document::reindent_lines` — the buffer-only half of `EditorWidget`'s
    /// `=`. Each test reindents a badly-indented fixture once, confirms the
    /// result, then reindents it a second time to confirm that pass is a
    /// no-op — the "idempotent" half of the issue's own acceptance bar.
    mod reindent {
        use super::*;

        fn settings(shiftwidth: usize) -> crate::indent::IndentSettings {
            crate::indent::IndentSettings {
                shiftwidth,
                tabstop: shiftwidth,
                expandtab: true,
            }
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn rust_nested_blocks() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text(
                "fn main() {\nlet x = 1;\n  if x == 1 {\nprintln!(\"{}\", x);\n}\n}\n",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(4)));
            assert_eq!(
                doc.text(),
                "fn main() {\n    let x = 1;\n    if x == 1 {\n        println!(\"{}\", x);\n    }\n}\n"
            );
            assert!(!doc.reindent_lines(0, last, &settings(4)));
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn javascript_object_literal() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc =
                Document::from_text("const o = {\nfoo: 1,\n  bar: 2,\n};\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::JavaScript));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(doc.text(), "const o = {\n  foo: 1,\n  bar: 2,\n};\n");
            assert!(!doc.reindent_lines(0, last, &settings(2)));
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn c_nested_braces() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text(
                "int main() {\nif (x) {\nreturn 1;\n  }\n}\n",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::C));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(4)));
            assert_eq!(
                doc.text(),
                "int main() {\n    if (x) {\n        return 1;\n    }\n}\n"
            );
            assert!(!doc.reindent_lines(0, last, &settings(4)));
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn json_object_and_array() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text(
                "{\n\"a\": [\n1,\n  2\n  ],\n\"b\": 2\n}\n",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Json));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(
                doc.text(),
                "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": 2\n}\n"
            );
            assert!(!doc.reindent_lines(0, last, &settings(2)));
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn html_nested_elements() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text("<div>\n<p>\nhi\n</p>\n</div>\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Html));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(doc.text(), "<div>\n  <p>\n    hi\n  </p>\n</div>\n");
            assert!(!doc.reindent_lines(0, last, &settings(2)));
        }

        #[test]
        fn plain_text_with_no_syntax_attached_uses_the_bracket_fallback() {
            let mut doc = Document::from_text("{\nfoo\nbar\n}\n", UndoKind::Linear);
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(doc.text(), "{\n  foo\n  bar\n}\n");
            assert!(!doc.reindent_lines(0, last, &settings(2)));
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn python_keeps_its_own_line_depths() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text("if x:\n\tpass\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Python));
            assert!(doc.reindent_lines(0, 1, &settings(4)));
            // Still one level deep — only the character expressing it
            // changed (a tab became 4 spaces).
            assert_eq!(doc.text(), "if x:\n    pass\n");
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn yaml_keeps_its_own_line_depths() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc = Document::from_text("a:\n\tb: 1\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Yaml));
            assert!(doc.reindent_lines(0, 1, &settings(2)));
            assert_eq!(doc.text(), "a:\n  b: 1\n");
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn markdown_fenced_code_block_is_left_untouched_by_the_bracket_fallback() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            // Markdown has no `indent_node_kinds` table, so `indent_depths`
            // returns `None` and this falls all the way through to the
            // bracket-depth fallback — which must not reflow the fence's
            // own contents just because it contains brackets.
            let mut doc = Document::from_text(
                "# Title\n\n```\nlet x = { y };\n  let z = 1;\n```\n",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Markdown));
            let last = doc.line_count() - 1;
            let before = doc.text();
            assert!(!doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(doc.text(), before, "fenced code content stays verbatim");
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn bash_heredoc_body_is_left_untouched_by_the_bracket_fallback() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            // Bash has no `indent_node_kinds` table either, so this also
            // exercises the bracket fallback with an opaque mask.
            let mut doc = Document::from_text(
                "cat <<EOF\n  line {one}\n  line two\nEOF\necho done\n",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Bash));
            let last = doc.line_count() - 1;
            let before = doc.text();
            assert!(!doc.reindent_lines(0, last, &settings(2)));
            assert_eq!(doc.text(), before, "heredoc body stays verbatim");
        }

        #[cfg(feature = "syntax")]
        #[test]
        fn reindenting_a_whole_range_is_one_undo_step() {
            use quadraui_syntax::{Syntax, SyntaxLanguage};
            let mut doc =
                Document::from_text("fn f() {\nlet x = 1;\nlet y = 2;\n}\n", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            let last = doc.line_count() - 1;
            assert!(doc.reindent_lines(0, last, &settings(4)));
            assert_eq!(doc.text(), "fn f() {\n    let x = 1;\n    let y = 2;\n}\n");
            assert!(doc.undo());
            assert_eq!(doc.text(), "fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
        }
    }
}
