//! Fold regions on a [`View`]: manual (`zf`/`zc`/`zo`/`za`-style) and
//! indent-derived, ported from vimcode's `core/view.rs` `View` fold fields
//! and `core/engine/motions.rs`'s `detect_fold_range`.
//!
//! A fold hides a run of lines under one header line. `View::folds`
//! holds the *closed* regions (what's actually hidden right now);
//! `View::fold_defs` holds every region ever defined, open or closed, so
//! reopening one (`zo`) and later reclosing it (`zc`) recloses the exact
//! same span instead of forcing a fresh detection. Ephemeral like
//! vimcode's: neither list is part of a document's own state, so it isn't
//! persisted or shared across [`View`]s on the same document.

use quadraui_text::{Edit, FoldAction, Pos, Range};

use crate::document::marks::shift_pos_for_edit;
use crate::document::Document;

use super::View;

/// A closed fold region. Lines `start+1 ..= end` are hidden; `start` is
/// the visible header line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldRegion {
    /// Fold header line (always visible).
    pub start: usize,
    /// Last hidden line (inclusive). Always `> start`.
    pub end: usize,
}

impl View {
    /// Returns `true` if `line` is hidden inside a fold body (not the
    /// header).
    pub fn is_line_hidden(&self, line: usize) -> bool {
        self.folds.iter().any(|f| line > f.start && line <= f.end)
    }

    /// The closed fold whose header is `line`, if any.
    pub fn fold_at(&self, line: usize) -> Option<&FoldRegion> {
        self.folds.iter().find(|f| f.start == line)
    }

    /// Records `start..=end` in the fold hierarchy without changing
    /// whether anything is currently closed. A no-op if the exact region
    /// is already defined; overlapping/nested regions are otherwise
    /// allowed (folds nest).
    pub fn define_fold(&mut self, start: usize, end: usize) {
        if end <= start {
            return;
        }
        if self
            .fold_defs
            .iter()
            .any(|f| f.start == start && f.end == end)
        {
            return;
        }
        let pos = self.fold_defs.partition_point(|f| f.start < start);
        self.fold_defs.insert(pos, FoldRegion { start, end });
    }

    /// The innermost defined fold (open or closed) containing `line` —
    /// the region `zc`/`za` would close when the cursor sits anywhere
    /// inside it. `None` if no fold is defined there at all.
    pub fn enclosing_fold_def(&self, line: usize) -> Option<&FoldRegion> {
        self.fold_defs
            .iter()
            .filter(|f| f.start <= line && line <= f.end)
            .min_by_key(|f| f.end - f.start)
    }

    /// The outermost *closed* fold containing `line`, if any — mirrors
    /// Vim's `foldclosed()` (which reports the outermost, not a nested
    /// one). A linewise command that touches a closed fold's header
    /// extends its range to the whole fold this way.
    pub fn enclosing_closed_fold(&self, line: usize) -> Option<&FoldRegion> {
        self.folds
            .iter()
            .filter(|f| f.start <= line && line <= f.end)
            .max_by_key(|f| f.end - f.start)
    }

    /// Closes a fold spanning `start..=end`, keeping `Self::folds`
    /// sorted by `start`. Also records the region in
    /// `Self::fold_defs` so a later `zo` then `zc` recloses exactly
    /// this region.
    ///
    /// Deliberately does **not** drop an existing closed fold that's
    /// fully contained in the new one: closing a *nested* fold's parent
    /// must not silently reopen the child. [`Self::is_line_hidden`] only
    /// needs *any* closed entry to match, and
    /// [`Self::next_visible_line`]/[`Self::prev_visible_line`] take the
    /// outermost (widest) match rather than the first one found, so
    /// keeping both entries closed at once is safe — losing the inner
    /// entry when the outer one closes is the bug class this guards
    /// against (two folds can go out of sync about what's actually
    /// hidden).
    pub fn close_fold(&mut self, start: usize, end: usize) {
        if end <= start {
            return;
        }
        self.define_fold(start, end);
        if self.folds.iter().any(|f| f.start == start && f.end == end) {
            return;
        }
        let pos = self.folds.partition_point(|f| f.start < start);
        self.folds.insert(pos, FoldRegion { start, end });
    }

    /// Opens (removes) the fold whose header is `start`. The definition
    /// is kept in `Self::fold_defs` — only its closed/open display
    /// state changes.
    pub fn open_fold(&mut self, start: usize) {
        self.folds.retain(|f| f.start != start);
    }

    /// Removes all folds in this view. Definitions are kept; opening
    /// every fold does not forget them.
    pub fn open_all_folds(&mut self) {
        self.folds.clear();
    }

    /// Closes every defined fold, at every nesting level — Vim's `zM`.
    /// `Self::fold_defs` is kept sorted by `start` the same way
    /// `Self::folds` is (both go through `Self::define_fold`'s own
    /// insertion point), so cloning it wholesale keeps that invariant.
    pub fn close_all_folds(&mut self) {
        self.folds = self.fold_defs.clone();
    }

    /// Removes every fold in this view, permanently (both closed state
    /// and every definition) — Vim's `zE`.
    pub fn delete_all_folds(&mut self) {
        self.folds.clear();
        self.fold_defs.clear();
    }

    /// Opens every closed fold hiding `line`, outermost first, until it
    /// isn't hidden anymore — a jump, mark or search landing inside a
    /// closed fold makes it visible immediately rather than leaving the
    /// cursor on a line the view isn't drawing. A no-op when `line` isn't
    /// hidden to begin with, including when `line` is a closed fold's own
    /// (always-visible) header: [`Self::is_line_hidden`] gates the loop
    /// rather than [`Self::enclosing_closed_fold`] alone, which also
    /// matches a fold's header line on purpose (other callers need that
    /// to extend a linewise command over the whole fold) and would open
    /// it right back up again here.
    pub fn reveal_line(&mut self, line: usize) {
        while self.is_line_hidden(line) {
            let Some(closed) = self.enclosing_closed_fold(line).copied() else {
                break;
            };
            self.open_fold(closed.start);
        }
    }

    /// Moves every cursor on a line a closed fold now hides onto that
    /// fold's header, at its first non-blank column, as Vim and VS Code
    /// both do when a fold closes over the cursor. Without it the next
    /// key's reveal (`crate::Editor`'s per-key `reveal_line`) would open
    /// the fold straight back up.
    pub(crate) fn lift_cursors_out_of_closed_folds(&mut self, doc: &Document) {
        if !self
            .selections
            .iter()
            .any(|s| self.is_line_hidden(s.head.line))
        {
            return;
        }
        let folds = self.folds.clone();
        let header_of = |line: usize| {
            folds
                .iter()
                .filter(|f| line > f.start && line <= f.end)
                .map(|f| f.start)
                .min()
        };
        self.selections.map(|s| match header_of(s.head.line) {
            Some(header) => {
                let col = doc
                    .line(header)
                    .map_or(0, |t| t.chars().take_while(|c| c.is_whitespace()).count());
                quadraui_text::Selection::new(Pos::new(header, col), Pos::new(header, col))
            }
            None => s,
        });
    }

    /// Carries out one `Effect::Fold` — the write side of this module's
    /// own read-only hooks (`Self::enclosing_closed_fold`/
    /// `Self::enclosing_fold_def`/…), reached through `quadraui_vim`'s
    /// and `quadraui-edit`'s respective engines by way of
    /// [`crate::keymap::Keymap::sync_folds`]'s snapshot.
    pub fn apply_fold_action(&mut self, action: FoldAction) {
        match action {
            FoldAction::Open { range, recursive } => {
                self.open_fold(range.start.line);
                if recursive {
                    self.open_folds_in_range(range.start.line, range.end.line);
                }
            }
            FoldAction::Close { range } => {
                self.close_fold(range.start.line, range.end.line);
            }
            FoldAction::Delete { range, recursive } => {
                if recursive {
                    self.delete_folds_in_range(range.start.line, range.end.line);
                } else {
                    self.delete_fold_at(range.start.line);
                }
            }
            FoldAction::OpenAll => self.open_all_folds(),
            FoldAction::CloseAll => self.close_all_folds(),
            FoldAction::DeleteAll => self.delete_all_folds(),
            // Forward-compat with a future `FoldAction` variant this
            // module doesn't know yet — `#[non_exhaustive]` requires this
            // arm even though every variant above is covered today.
            _ => {}
        }
    }

    /// Toggles the fold at `line`, like Vim's `za`: if `line` is inside a
    /// closed fold (its header or any hidden line), opens the outermost
    /// one — the fold actually drawn there; otherwise closes the
    /// innermost defined fold containing it, or — when nothing is defined
    /// there yet — closes whatever range [`Document::fold_range_at`]
    /// detects there (the attached `Syntax`'s tree, or
    /// [`detect_indent_fold_range`] with none attached). Returns `true` if
    /// the view's fold state changed.
    pub fn toggle_fold(&mut self, doc: &Document, line: usize) -> bool {
        if let Some(closed) = self.enclosing_closed_fold(line).copied() {
            self.open_fold(closed.start);
            return true;
        }
        if let Some(def) = self.enclosing_fold_def(line).copied() {
            self.close_fold(def.start, def.end);
            return true;
        }
        if let Some((start, end)) = doc.fold_range_at(line) {
            self.close_fold(start, end);
            return true;
        }
        false
    }

    /// The gutter fold marker `line` should carry, by the same precedence
    /// [`Self::toggle_fold`] resolves a click there with: a closed fold
    /// headed exactly at `line` reads `Some(true)`; one that's open but
    /// foldable (a definition headed there, or — with none defined yet —
    /// whatever [`Document::fold_range_at`] would detect) reads
    /// `Some(false)`; `None` when `line` isn't a fold header at all.
    /// Read-only: unlike `toggle_fold` this never defines or closes
    /// anything. A frame painting many rows asks [`Self::fold_markers`]
    /// instead, which answers the same question for a batch of lines.
    pub fn fold_marker_at(&self, doc: &Document, line: usize) -> Option<bool> {
        self.fold_markers(doc, &[line]).pop().flatten()
    }

    /// [`Self::fold_marker_at`] for every line in `lines`, in the same
    /// order — what a frame's gutter asks once for all of its visible
    /// rows. A run of consecutive lines is read through one sequential
    /// rope iterator ([`LineShapeCursor`]): the indent check for one row
    /// ("is the next non-blank line indented deeper?") reads the line
    /// below it, which is usually the next row's own line, so a batch of
    /// consecutive rows costs one rope descent plus amortised `O(1)` per
    /// row. The "is this a header at all" question never asks where a
    /// block ends, so no line's answer depends on its block's length.
    pub fn fold_markers(&self, doc: &Document, lines: &[usize]) -> Vec<Option<bool>> {
        let total = doc.line_count();
        let mut cursor = LineShapeCursor::new(doc);
        let mut shape = |idx: usize| cursor.get(idx);
        lines
            .iter()
            .map(|&line| {
                if self.fold_at(line).is_some() {
                    return Some(true);
                }
                if let Some(def) = self.enclosing_fold_def(line) {
                    return (def.start == line).then_some(false);
                }
                let header = doc.syntax_is_fold_header(line)
                    || indent_fold_header_exists_with(total, line, &mut shape);
                header.then_some(false)
            })
            .collect()
    }

    /// Re-maps every closed fold and fold definition by `edit`, so a
    /// region's bounds stay over the same lines of text rather than
    /// drifting onto whatever an insert or delete elsewhere shifted into
    /// their place. [`crate::view::Editor::edit_document`] calls this for
    /// every view on the document an edit lands in, including the view
    /// that made it. A region the edit deletes in its entirety — header
    /// and body together — is dropped instead of left open with nothing
    /// left inside it; see [`shift_fold_region_for_edit`] for the exact
    /// boundary this draws.
    pub(crate) fn shift_folds_for_edit(&mut self, edit: &Edit) {
        self.folds = self
            .folds
            .drain(..)
            .filter_map(|f| shift_fold_region_for_edit(f, edit))
            .collect();
        self.fold_defs = self
            .fold_defs
            .drain(..)
            .filter_map(|f| shift_fold_region_for_edit(f, edit))
            .collect();
    }

    /// Removes the fold whose header is `start`, permanently (both its
    /// closed state and its definition). Returns `true` if found.
    pub fn delete_fold_at(&mut self, start: usize) -> bool {
        let len = self.folds.len();
        self.folds.retain(|f| f.start != start);
        let def_len = self.fold_defs.len();
        self.fold_defs.retain(|f| f.start != start);
        len != self.folds.len() || def_len != self.fold_defs.len()
    }

    /// Removes every fold whose header falls within `start..=end`,
    /// permanently (both closed state and definition).
    pub fn delete_folds_in_range(&mut self, start: usize, end: usize) {
        self.folds.retain(|f| !(f.start >= start && f.start <= end));
        self.fold_defs
            .retain(|f| !(f.start >= start && f.start <= end));
    }

    /// Opens (removes) every fold whose header falls within
    /// `start..=end`, keeping their definitions.
    pub fn open_folds_in_range(&mut self, start: usize, end: usize) {
        self.folds.retain(|f| !(f.start >= start && f.start <= end));
    }

    /// Advances `count` visible lines forward from `from`, skipping fold
    /// bodies — the piece a `j`/`Down` motion needs to land on the next
    /// line a host actually shows, not one hidden inside a closed fold.
    /// Clamped to `max_line`.
    pub fn next_visible_line(&self, from: usize, count: usize, max_line: usize) -> usize {
        let mut line = from;
        let mut remaining = count;
        while remaining > 0 && line < max_line {
            line += 1;
            // Several closed folds can contain the same line when
            // they're nested — take the outermost (largest `end`), or a
            // nested fold's own end would land back inside its
            // still-closed parent.
            if let Some(end) = self
                .folds
                .iter()
                .filter(|f| line > f.start && line <= f.end)
                .map(|f| f.end)
                .max()
            {
                line = end + 1;
            }
            if line > max_line {
                return max_line;
            }
            remaining -= 1;
        }
        line.min(max_line)
    }

    /// Goes back `count` visible lines from `from`, skipping fold bodies.
    pub fn prev_visible_line(&self, from: usize, count: usize) -> usize {
        let mut line = from;
        let mut remaining = count;
        while remaining > 0 && line > 0 {
            line -= 1;
            // Outermost (smallest `start`) match, see `next_visible_line`.
            if let Some(start) = self
                .folds
                .iter()
                .filter(|f| line > f.start && line <= f.end)
                .map(|f| f.start)
                .min()
            {
                line = start;
            }
            remaining -= 1;
        }
        line
    }
}

/// `region`'s bounds after `edit`, treating each one as column 0 of its
/// line and re-mapping it the same way [`shift_pos_for_edit`] re-maps any
/// other position — reused rather than duplicating that insert/delete
/// line arithmetic here. A delete starting exactly on the header line
/// leaves the header in place (same convention [`shift_pos_for_edit`]
/// already gives a mark sitting at a delete's own start: nothing *before*
/// it moved, so it doesn't either), only its line's content changes —
/// still a region worth keeping open. `None` only once the edit removes
/// the whole span, header and body together, collapsing both bounds onto
/// the same line: the caller drops the region rather than keeping a fold
/// open with nothing left inside it.
fn shift_fold_region_for_edit(region: FoldRegion, edit: &Edit) -> Option<FoldRegion> {
    let start = shift_pos_for_edit(Pos::new(region.start, 0), edit).line;
    let end = shift_pos_for_edit(Pos::new(region.end, 0), edit).line;
    (start < end).then_some(FoldRegion { start, end })
}

/// A read-only snapshot of a [`View`]'s closed and defined folds, plus
/// the foldable range the document detects (`Document::fold_range_at`)
/// around the primary cursor's line, handed to a [`crate::keymap::Keymap`] through
/// [`crate::keymap::Keymap::sync_folds`] before every key. An engine only
/// reads fold state at the *start* of a keystroke dispatch: the
/// [`quadraui_text::Effect::Fold`]s it returns are what change that
/// state, carried out once the call returns. So a snapshot taken right
/// before dispatch answers every query the same way a live reference
/// would, without a self-referential `Rc<RefCell<View>>`.
///
/// [`Self::fold_def_query`] falls back to the detected range when no
/// fold is defined at the cursor, the same fallback
/// [`View::toggle_fold`] uses, so `za`/`zc`/`Ctrl+Shift+[` fold a block
/// that nothing has defined yet. That detection walks lines in
/// proportion to the block's size, so it runs only the first time a
/// fold command actually asks for it — over a [`FoldSource`] captured
/// with the snapshot — never on a key (typing, a motion) that doesn't.
#[derive(Debug, Clone, Default)]
pub struct FoldSnapshot {
    folds: Vec<FoldRegion>,
    fold_defs: Vec<FoldRegion>,
    cursor_line: usize,
    source: Option<FoldSource>,
    detected: std::cell::OnceCell<Option<FoldRegion>>,
}

impl FoldSnapshot {
    /// Captures `view`'s folds, and what detecting the range `doc` folds
    /// around `view`'s primary cursor line reads. Constant-time in the
    /// document's size: the detection itself waits for
    /// [`Self::fold_def_query`].
    pub(crate) fn capture(view: &View, doc: &Document) -> Self {
        Self {
            folds: view.folds.clone(),
            fold_defs: view.fold_defs.clone(),
            cursor_line: view.selections.primary().head.line,
            source: Some(FoldSource::capture(doc)),
            detected: std::cell::OnceCell::new(),
        }
    }

    /// The range detected around the cursor's line, computed on the
    /// first call.
    fn detected(&self) -> Option<FoldRegion> {
        *self.detected.get_or_init(|| {
            let source = self.source.as_ref()?;
            detect_enclosing_fold_range(source, self.cursor_line)
                .map(|(start, end)| FoldRegion { start, end })
        })
    }

    /// The outermost closed fold containing `line`, like
    /// [`View::enclosing_closed_fold`].
    pub fn fold_query(&self, line: usize) -> Option<FoldRegion> {
        self.folds
            .iter()
            .copied()
            .filter(|f| f.start <= line && line <= f.end)
            .max_by_key(|f| f.end - f.start)
    }

    /// The innermost defined fold containing `line`, like
    /// [`View::enclosing_fold_def`]. With none defined there, and `line`
    /// the cursor's line, the range the document detects around it.
    pub fn fold_def_query(&self, line: usize) -> Option<FoldRegion> {
        self.fold_defs
            .iter()
            .copied()
            .filter(|f| f.start <= line && line <= f.end)
            .min_by_key(|f| f.end - f.start)
            .or_else(|| {
                (line == self.cursor_line)
                    .then(|| self.detected())
                    .flatten()
            })
    }

    /// Every closed fold containing `line`, at every nesting level.
    pub fn fold_chain_at(&self, line: usize) -> Vec<FoldRegion> {
        self.folds
            .iter()
            .copied()
            .filter(|f| f.start <= line && line <= f.end)
            .collect()
    }

    /// The start line of the nearest defined fold beginning strictly
    /// after `line`.
    pub fn fold_next_start(&self, line: usize) -> Option<usize> {
        self.fold_defs
            .iter()
            .map(|f| f.start)
            .filter(|&s| s > line)
            .min()
    }

    /// The end line of the nearest defined fold ending strictly before
    /// `line`.
    pub fn fold_prev_end(&self, line: usize) -> Option<usize> {
        self.fold_defs
            .iter()
            .map(|f| f.end)
            .filter(|&e| e < line)
            .max()
    }
}

/// A fold region's buffer range, at column 0 on both ends (a fold always
/// spans whole lines).
fn region_to_range(region: FoldRegion) -> Range {
    Range::new(Pos::new(region.start, 0), Pos::new(region.end, 0))
}

/// The `quadraui_vim::HostHooks` a [`crate::keymap::VimKeymap`] hands its
/// engine: the fold queries come from a [`FoldSnapshot`], and every other
/// hook (`autoindent`, `abbrev_lookup`, `before_insert_char`,
/// `completion_trigger`) goes to the host's own hooks, or to the trait's
/// defaults when the host has none.
#[derive(Debug)]
pub(crate) struct FoldHooksLayer {
    pub(crate) folds: FoldSnapshot,
    pub(crate) host: Option<std::rc::Rc<dyn quadraui_vim::HostHooks>>,
}

/// `quadraui_vim::HostHooks` with every method left at the trait's
/// default, which [`FoldHooksLayer`] forwards to when the host has no
/// hooks of its own.
#[derive(Debug)]
struct DefaultHostHooks;

impl quadraui_vim::HostHooks for DefaultHostHooks {}

impl FoldHooksLayer {
    fn host(&self) -> &dyn quadraui_vim::HostHooks {
        self.host.as_deref().unwrap_or(&DefaultHostHooks)
    }
}

impl quadraui_vim::HostHooks for FoldHooksLayer {
    fn fold_query(&self, pos: Pos) -> Option<Range> {
        self.folds.fold_query(pos.line).map(region_to_range)
    }

    fn fold_def_query(&self, pos: Pos) -> Option<Range> {
        self.folds.fold_def_query(pos.line).map(region_to_range)
    }

    fn fold_chain_at(&self, pos: Pos) -> Vec<Range> {
        self.folds
            .fold_chain_at(pos.line)
            .into_iter()
            .map(region_to_range)
            .collect()
    }

    fn fold_next_start(&self, line: usize) -> Option<usize> {
        self.folds.fold_next_start(line)
    }

    fn fold_prev_end(&self, line: usize) -> Option<usize> {
        self.folds.fold_prev_end(line)
    }

    fn autoindent(&self, line: &str) -> Option<String> {
        self.host().autoindent(line)
    }

    fn abbrev_lookup(&self, word: &str) -> Option<String> {
        self.host().abbrev_lookup(word)
    }

    fn before_insert_char(
        &self,
        buf: &mut dyn quadraui_text::TextBuffer,
        pos: Pos,
        c: char,
    ) -> Option<Pos> {
        self.host().before_insert_char(buf, pos, c)
    }

    fn completion_trigger(
        &self,
        buf: &mut dyn quadraui_text::TextBuffer,
        pos: Pos,
        trigger: &str,
    ) -> Option<Pos> {
        self.host().completion_trigger(buf, pos, trigger)
    }
}

impl quadraui_edit::FoldHooks for FoldSnapshot {
    fn fold_query(&self, pos: Pos) -> Option<Range> {
        FoldSnapshot::fold_query(self, pos.line).map(region_to_range)
    }

    fn fold_def_query(&self, pos: Pos) -> Option<Range> {
        FoldSnapshot::fold_def_query(self, pos.line).map(region_to_range)
    }
}

/// The lines, and the per-header foldable range, the fold detection
/// reads: a live [`Document`], or the [`FoldSource`] a [`FoldSnapshot`]
/// keeps of one.
trait FoldLines {
    fn line(&self, index: usize) -> Option<std::borrow::Cow<'_, str>>;
    fn line_count(&self) -> usize;
    /// The foldable range headed by `line`, like
    /// `Document::fold_range_at`.
    fn fold_range_at(&self, line: usize) -> Option<(usize, usize)>;
}

impl FoldLines for Document {
    fn line(&self, index: usize) -> Option<std::borrow::Cow<'_, str>> {
        Document::line(self, index)
    }

    fn line_count(&self) -> usize {
        Document::line_count(self)
    }

    fn fold_range_at(&self, line: usize) -> Option<(usize, usize)> {
        Document::fold_range_at(self, line)
    }
}

/// A detached copy of what `Document::fold_range_at` reads: the buffer
/// (a rope clone, sharing the original's nodes) and, with the `syntax`
/// feature, a [`quadraui_syntax::FoldTree`] over the attached parse tree.
/// Both are constant-time to take, so a [`FoldSnapshot`] can keep one
/// for a detection that may never run.
#[derive(Debug, Clone)]
struct FoldSource {
    buffer: crate::document::RopeBuffer,
    #[cfg(feature = "syntax")]
    tree: Option<quadraui_syntax::FoldTree>,
}

impl FoldSource {
    fn capture(doc: &Document) -> Self {
        Self {
            buffer: doc.buffer().clone(),
            #[cfg(feature = "syntax")]
            tree: doc.syntax().and_then(|s| s.fold_tree()),
        }
    }
}

impl FoldLines for FoldSource {
    fn line(&self, index: usize) -> Option<std::borrow::Cow<'_, str>> {
        quadraui_text::TextBuffer::line(&self.buffer, index)
    }

    fn line_count(&self) -> usize {
        quadraui_text::TextBuffer::line_count(&self.buffer)
    }

    fn fold_range_at(&self, line: usize) -> Option<(usize, usize)> {
        #[cfg(feature = "syntax")]
        if let Some(tree) = &self.tree {
            let line_len = self.line(line).map_or(0, |t| t.len());
            if let Some(range) = tree.fold_range_at(line, line_len) {
                return Some(range);
            }
        }
        indent_fold_range(self, line)
    }
}

/// The foldable range `Document::fold_range_at` detects that contains
/// `line`: the one headed by `line` itself, otherwise the nearest one
/// headed above it that reaches down to `line`. Walking up, a header can
/// only be a line indented less than every non-blank line between it and
/// `line` (anything else would have ended the block first), so only
/// those lines are asked, and the walk stops once a column-0 line has
/// been passed (or `line` itself sits at column 0).
fn detect_enclosing_fold_range(doc: &impl FoldLines, line: usize) -> Option<(usize, usize)> {
    if let Some(range) = doc.fold_range_at(line) {
        return Some(range);
    }
    let blank = |idx: usize| doc.line(idx).is_none_or(|t| t.trim().is_empty());
    let mut min_indent = if blank(line) {
        usize::MAX
    } else {
        line_indent(doc, line)
    };
    for header in (0..line).rev() {
        // Nothing is indented less than column 0, so no header remains
        // above: stopping here keeps a keystroke on an unindented line
        // from walking every line above it.
        if min_indent == 0 {
            return None;
        }
        if blank(header) {
            continue;
        }
        let indent = line_indent(doc, header);
        if indent < min_indent {
            if let Some((start, end)) = doc.fold_range_at(header) {
                if end >= line {
                    return Some((start, end));
                }
            }
            if indent == 0 {
                return None;
            }
            min_indent = indent;
        }
    }
    None
}

/// A line's indentation, counting a tab as 4 columns — the same measure
/// [`detect_indent_fold_range`] compares consecutive lines by.
fn line_indent(doc: &impl FoldLines, line: usize) -> usize {
    doc.line(line).map_or(0, |text| indent_of(&text))
}

/// [`line_indent`] of an already-read line's text.
/// Columns one tab counts for in a line's indent.
const TAB_WIDTH: usize = 4;

fn indent_of(text: &str) -> usize {
    let mut indent = 0usize;
    for ch in text.chars() {
        match ch {
            ' ' => indent += 1,
            '\t' => indent += TAB_WIDTH,
            _ => break,
        }
    }
    indent
}

/// Detects a syntax/indent-derived fold range starting at `start_line`:
/// `Some((start, end))` once at least one following line is indented
/// strictly deeper than `start_line` (blank lines are absorbed into the
/// body rather than ending it early). `None` when nothing after
/// `start_line` is more indented — the gutter's fold control and `za`'s
/// fallback (no fold explicitly defined there yet) both use this to find
/// what a bare "fold the block under the cursor" should mean.
pub fn detect_indent_fold_range(doc: &Document, start_line: usize) -> Option<(usize, usize)> {
    indent_fold_range(doc, start_line)
}

/// Cheap existence counterpart to [`detect_indent_fold_range`]: whether
/// `start_line` heads an indent-derived fold, without walking to find
/// where the block ends.
#[cfg(test)]
fn indent_fold_header_exists(doc: &impl FoldLines, start_line: usize) -> bool {
    indent_fold_header_exists_with(doc.line_count(), start_line, &mut |idx| {
        line_shape(doc, idx)
    })
}

/// [`indent_fold_header_exists`] reading each line's [`LineShape`]
/// through `shape`, so a caller checking many lines at once
/// ([`View::fold_markers`]) can memoise the reads. [`indent_fold_range`]
/// only ever extends the range while the next non-blank line stays
/// indented deeper than the header, and stops the moment one isn't — so
/// the very first non-blank line after `start_line` already answers the
/// question the whole walk would. Reads only as many lines as there are
/// leading blank ones, not the block's length.
fn indent_fold_header_exists_with(
    total: usize,
    start_line: usize,
    shape: &mut impl FnMut(usize) -> LineShape,
) -> bool {
    if start_line + 1 >= total {
        return false;
    }
    let base_indent = shape(start_line).indent;
    for idx in (start_line + 1)..total {
        let next = shape(idx);
        if next.blank {
            continue;
        }
        return next.indent > base_indent;
    }
    false
}

/// What the indent fold check needs from one line: its
/// [`line_indent`] and whether it is blank (whitespace only).
#[derive(Clone, Copy)]
struct LineShape {
    indent: usize,
    blank: bool,
}

/// One line's [`LineShape`] from a single read of its text — the
/// per-line reference [`LineShapeCursor`] is checked against.
#[cfg(test)]
fn line_shape(doc: &impl FoldLines, line: usize) -> LineShape {
    let text = doc.line(line).unwrap_or_default();
    LineShape {
        indent: indent_of(&text),
        blank: text.trim().is_empty(),
    }
}

/// [`LineShape`] of one rope line (terminator included — it is
/// whitespace, so it changes neither the indent nor blankness), read
/// char by char without assembling the line's text.
fn slice_shape(slice: ropey::RopeSlice<'_>) -> LineShape {
    let mut chars = slice.chars();
    let mut indent = 0usize;
    let mut blank = true;
    for ch in chars.by_ref() {
        match ch {
            ' ' => indent += 1,
            '\t' => indent += TAB_WIDTH,
            c => {
                blank = c.is_whitespace();
                break;
            }
        }
    }
    if blank {
        blank = chars.all(char::is_whitespace);
    }
    LineShape { indent, blank }
}

/// Memoised [`LineShape`]s for a [`View::fold_markers`] batch. Keeps
/// the shapes of one run of consecutive lines, read through a single
/// sequential rope iterator: asking for the line just past the run
/// extends it in amortised `O(1)`, asking for one inside it is a lookup,
/// and only a jump elsewhere (a row past a closed fold's hidden body)
/// restarts the iterator there with one rope descent. Lines between two
/// requested ones are never read, so a closed fold's body costs nothing
/// however long it is.
struct LineShapeCursor<'a> {
    doc: &'a Document,
    start: usize,
    shapes: Vec<LineShape>,
    iter: Option<ropey::iter::Lines<'a>>,
}

impl<'a> LineShapeCursor<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            start: 0,
            shapes: Vec::new(),
            iter: None,
        }
    }

    fn get(&mut self, idx: usize) -> LineShape {
        if let Some(shape) = idx
            .checked_sub(self.start)
            .and_then(|offset| self.shapes.get(offset))
        {
            return *shape;
        }
        if self.iter.is_none() || idx != self.start + self.shapes.len() {
            self.start = idx;
            self.shapes.clear();
            self.iter = Some(self.doc.buffer().lines_at(idx));
        }
        let shape = self.iter.as_mut().and_then(Iterator::next).map_or(
            LineShape {
                indent: 0,
                blank: true,
            },
            slice_shape,
        );
        self.shapes.push(shape);
        shape
    }
}

/// [`detect_indent_fold_range`] over any [`FoldLines`].
fn indent_fold_range(doc: &impl FoldLines, start_line: usize) -> Option<(usize, usize)> {
    let total = doc.line_count();
    if start_line + 1 >= total {
        return None;
    }
    let base_indent = line_indent(doc, start_line);
    let mut end = start_line;
    for idx in (start_line + 1)..total {
        let text = doc.line(idx).unwrap_or_default();
        if text.trim().is_empty() {
            end = idx;
            continue;
        }
        if line_indent(doc, idx) > base_indent {
            end = idx;
        } else {
            break;
        }
    }
    if end > start_line {
        Some((start_line, end))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::keymap::{VsCodeHostContext, VsCodeKeymap};
    use crate::view::DocumentId;

    fn view() -> View {
        View::new(
            DocumentId(0),
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        )
    }

    #[test]
    fn is_line_hidden_covers_only_the_body() {
        let mut v = view();
        v.close_fold(2, 5);
        assert!(!v.is_line_hidden(2));
        assert!(v.is_line_hidden(3));
        assert!(v.is_line_hidden(4));
        assert!(v.is_line_hidden(5));
        assert!(!v.is_line_hidden(1));
        assert!(!v.is_line_hidden(6));
    }

    #[test]
    fn fold_at_only_matches_the_header() {
        let mut v = view();
        v.close_fold(2, 5);
        assert!(v.fold_at(2).is_some());
        assert!(v.fold_at(3).is_none());
        assert!(v.fold_at(1).is_none());
    }

    #[test]
    fn open_fold_keeps_the_definition_for_a_later_reclose() {
        let mut v = view();
        v.close_fold(2, 5);
        v.open_fold(2);
        assert!(v.fold_at(2).is_none());
        assert!(!v.is_line_hidden(3));

        v.close_fold(2, 5);
        assert_eq!(v.fold_at(2), Some(&FoldRegion { start: 2, end: 5 }));
    }

    #[test]
    fn open_all_folds_clears_every_closed_region() {
        let mut v = view();
        v.close_fold(0, 3);
        v.close_fold(5, 8);
        v.open_all_folds();
        assert!(v.folds.is_empty());
    }

    #[test]
    fn close_fold_keeps_folds_sorted_by_start() {
        let mut v = view();
        v.close_fold(5, 8);
        v.close_fold(1, 3);
        assert_eq!(v.folds[0].start, 1);
        assert_eq!(v.folds[1].start, 5);
    }

    #[test]
    fn delete_fold_at_removes_state_and_definition() {
        let mut v = view();
        v.close_fold(2, 5);
        v.close_fold(8, 12);
        assert!(v.delete_fold_at(2));
        assert_eq!(v.folds.len(), 1);
        assert_eq!(v.folds[0].start, 8);
        assert!(!v.delete_fold_at(99));
    }

    #[test]
    fn delete_folds_in_range_sweeps_every_header_in_the_span() {
        let mut v = view();
        v.close_fold(2, 5);
        v.close_fold(8, 12);
        v.close_fold(15, 20);
        v.delete_folds_in_range(2, 12);
        assert_eq!(v.folds.len(), 1);
        assert_eq!(v.folds[0].start, 15);
    }

    #[test]
    fn open_folds_in_range_keeps_the_definitions() {
        let mut v = view();
        v.close_fold(2, 5);
        v.close_fold(3, 4);
        v.close_fold(10, 15);
        v.open_folds_in_range(2, 5);
        assert_eq!(v.folds.len(), 1);
        assert_eq!(v.folds[0].start, 10);
        // Still defined, so reclosing finds the exact same span.
        assert!(v.enclosing_fold_def(2).is_some());
    }

    #[test]
    fn next_and_prev_visible_line_skip_a_closed_folds_body() {
        let mut v = view();
        v.close_fold(2, 5);
        assert_eq!(v.next_visible_line(1, 1, 10), 2);
        assert_eq!(v.next_visible_line(2, 1, 10), 6);
        assert_eq!(v.prev_visible_line(6, 1), 2);
    }

    /// Reopening an outer fold must not silently reopen a still-closed
    /// nested fold inside it — the gutter marker and `foldclosed()`-style
    /// query [`View::enclosing_closed_fold`] must keep agreeing about
    /// what's hidden even when two closed regions overlap. Regression
    /// guard for the vimcode fold reopen bug class this module's
    /// `close_fold` doc comment describes.
    #[test]
    fn reopening_an_outer_fold_does_not_reopen_a_still_closed_nested_fold() {
        let mut v = view();
        v.close_fold(3, 8); // inner, closed first
        v.close_fold(0, 10); // outer, wraps the inner one

        v.open_fold(0); // reopen only the outer header's own fold

        // The inner fold is still closed: its body stays hidden and its
        // header still reports as a fold header.
        assert!(v.fold_at(0).is_none());
        assert!(v.fold_at(3).is_some());
        assert!(v.is_line_hidden(5));
        assert_eq!(
            v.enclosing_closed_fold(5),
            Some(&FoldRegion { start: 3, end: 8 })
        );
    }

    #[test]
    fn toggle_fold_detects_an_indent_derived_range_when_nothing_is_defined() {
        let doc = Document::from_text(
            "fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter",
            UndoKind::Linear,
        );
        let mut v = view();
        assert!(v.toggle_fold(&doc, 0));
        assert_eq!(v.fold_at(0), Some(&FoldRegion { start: 0, end: 2 }));

        assert!(v.toggle_fold(&doc, 0));
        assert!(v.fold_at(0).is_none());
    }

    #[test]
    fn toggle_fold_on_a_hidden_line_opens_the_closed_fold_around_it() {
        let doc = Document::from_text("a\nb\nc\nd\ne\nf\ng", UndoKind::Linear);
        let mut v = view();
        v.close_fold(1, 5);
        assert!(v.toggle_fold(&doc, 3));
        assert!(v.fold_at(1).is_none());
        assert!(!v.is_line_hidden(3));
    }

    #[test]
    fn toggle_fold_inside_nested_closed_folds_opens_only_the_outermost() {
        let doc = Document::from_text("a\nb\nc\nd\ne\nf\ng\nh", UndoKind::Linear);
        let mut v = view();
        v.close_fold(2, 4);
        v.close_fold(0, 6);
        assert!(v.toggle_fold(&doc, 3));
        assert!(v.fold_at(0).is_none());
        assert_eq!(v.fold_at(2), Some(&FoldRegion { start: 2, end: 4 }));
        assert!(v.is_line_hidden(3));
    }

    #[test]
    fn fold_marker_at_reports_closed_open_and_absent() {
        let doc = Document::from_text(
            "fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter",
            UndoKind::Linear,
        );
        let mut v = view();
        // Nothing defined yet: the indent-derived range still reports as
        // an open marker without actually closing anything.
        assert_eq!(v.fold_marker_at(&doc, 0), Some(false));
        assert_eq!(v.fold_marker_at(&doc, 1), None);
        assert_eq!(v.fold_marker_at(&doc, 4), None);

        v.close_fold(0, 2);
        assert_eq!(v.fold_marker_at(&doc, 0), Some(true));

        v.open_fold(0);
        // The definition survives opening, so the header still reads as
        // foldable (open) rather than going back to "nothing here".
        assert_eq!(v.fold_marker_at(&doc, 0), Some(false));
    }

    /// The indent header check agrees with [`Document::fold_range_at`]
    /// about which lines are headers, without ever being asked where a
    /// block ends — the existence-only question [`View::fold_markers`]
    /// needs on every visible row each frame.
    #[test]
    fn indent_header_check_agrees_with_fold_range_at_about_which_lines_head_a_block() {
        let doc = Document::from_text(
            "fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter",
            UndoKind::Linear,
        );
        assert!(indent_fold_header_exists(&doc, 0));
        assert_eq!(doc.fold_range_at(0), Some((0, 2)));

        assert!(!indent_fold_header_exists(&doc, 1));
        assert_eq!(doc.fold_range_at(1), None);

        // The last line has nothing after it to be indented deeper than,
        // so it's not a header either.
        assert!(!indent_fold_header_exists(&doc, 4));
        assert_eq!(doc.fold_range_at(4), None);
    }

    #[test]
    fn fold_markers_matches_fold_marker_at_line_by_line() {
        let doc = Document::from_text(
            "fn main() {\n    if x {\n\n        a\n    }\n}\nafter\n  tail",
            UndoKind::Linear,
        );
        let mut v = view();
        v.close_fold(1, 3);
        let lines: Vec<usize> = (0..doc.line_count()).chain([1, 0]).collect();
        let batch = v.fold_markers(&doc, &lines);
        let single: Vec<_> = lines.iter().map(|&l| v.fold_marker_at(&doc, l)).collect();
        assert_eq!(batch, single);
        assert_eq!(batch[0], Some(false));
        assert_eq!(batch[1], Some(true));
        assert_eq!(batch[6], Some(false), "`after` heads the indented `tail`");
        assert_eq!(batch[7], None);
    }

    #[test]
    fn line_shape_cursor_matches_per_line_reads_in_any_order() {
        let doc = Document::from_text("a\n\t  b\n   \r\n\n    c\r\n\td\n", UndoKind::Linear);
        let mut cursor = LineShapeCursor::new(&doc);
        for idx in [0, 1, 2, 3, 4, 5, 6, 2, 5, 0, 6, 1] {
            let (got, want) = (cursor.get(idx), line_shape(&doc, idx));
            assert_eq!(
                (got.indent, got.blank),
                (want.indent, want.blank),
                "line {idx}"
            );
        }
    }

    #[test]
    fn detect_indent_fold_range_absorbs_blank_lines_into_the_body() {
        let doc = Document::from_text("if x {\n    a\n\n    b\n}\nafter", UndoKind::Linear);
        assert_eq!(detect_indent_fold_range(&doc, 0), Some((0, 3)));
        assert_eq!(detect_indent_fold_range(&doc, 4), None);
    }

    #[test]
    fn close_all_folds_closes_every_definition_at_every_nesting_level() {
        let mut v = view();
        v.close_fold(0, 6);
        v.close_fold(2, 4);
        v.open_fold(0);
        assert!(v.fold_at(0).is_none());
        assert_eq!(v.fold_at(2), Some(&FoldRegion { start: 2, end: 4 }));

        v.close_all_folds();
        assert_eq!(v.fold_at(0), Some(&FoldRegion { start: 0, end: 6 }));
        assert_eq!(v.fold_at(2), Some(&FoldRegion { start: 2, end: 4 }));
    }

    #[test]
    fn delete_all_folds_drops_every_closed_fold_and_every_definition() {
        let mut v = view();
        v.close_fold(0, 2);
        v.close_fold(4, 6);
        v.open_fold(4);

        v.delete_all_folds();
        assert!(v.fold_at(0).is_none());
        assert!(v.enclosing_fold_def(0).is_none());
        assert!(v.enclosing_fold_def(5).is_none());
    }

    #[test]
    fn reveal_line_opens_every_nested_closed_fold_hiding_it_but_leaves_a_header_alone() {
        let mut v = view();
        v.close_fold(0, 6);
        v.close_fold(2, 4);

        // The outer fold's own header: already visible, so revealing it
        // must not reopen the fold it belongs to.
        v.reveal_line(0);
        assert_eq!(v.fold_at(0), Some(&FoldRegion { start: 0, end: 6 }));

        // Line 3 is hidden by both the outer and the inner fold —
        // revealing it opens both, outermost first.
        v.reveal_line(3);
        assert!(v.fold_at(0).is_none());
        assert!(v.fold_at(2).is_none());
        assert!(!v.is_line_hidden(3));
    }

    #[test]
    fn apply_fold_action_round_trips_every_variant() {
        let mut v = view();
        v.apply_fold_action(FoldAction::Close {
            range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
        });
        assert_eq!(v.fold_at(0), Some(&FoldRegion { start: 0, end: 2 }));

        v.apply_fold_action(FoldAction::Open {
            range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
            recursive: false,
        });
        assert!(v.fold_at(0).is_none());

        v.apply_fold_action(FoldAction::Close {
            range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
        });
        v.apply_fold_action(FoldAction::Delete {
            range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
            recursive: false,
        });
        assert!(v.enclosing_fold_def(0).is_none());

        v.apply_fold_action(FoldAction::Close {
            range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
        });
        v.apply_fold_action(FoldAction::OpenAll);
        assert!(v.fold_at(0).is_none());
        assert!(v.enclosing_fold_def(0).is_some());

        v.apply_fold_action(FoldAction::CloseAll);
        assert!(v.fold_at(0).is_some());

        v.apply_fold_action(FoldAction::DeleteAll);
        assert!(v.enclosing_fold_def(0).is_none());
    }

    #[cfg(feature = "syntax")]
    mod syntax_derived_fold_ranges {
        use super::*;
        use quadraui_syntax::{Syntax, SyntaxLanguage};

        /// A block comment is indented no deeper than its own first line,
        /// so [`detect_indent_fold_range`] alone never finds it — a
        /// `Syntax`-derived range must take priority over that fallback
        /// at the same call site, not just apply when indentation finds
        /// nothing.
        #[test]
        fn toggle_fold_uses_the_syntax_derived_range_when_one_is_attached() {
            let mut doc = Document::from_text(
                "fn main() {\n    let x = 1;\n    /* multi\n    line\n    comment */\n}\nafter",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            assert_eq!(detect_indent_fold_range(&doc, 2), None);

            let mut v = view();
            assert!(v.toggle_fold(&doc, 2));
            assert_eq!(v.fold_at(2), Some(&FoldRegion { start: 2, end: 3 }));
        }

        /// The same document, with no `Syntax` attached at all, falls all
        /// the way back to [`detect_indent_fold_range`] — which can't see
        /// the block comment's own boundaries — so `za` on that line finds
        /// nothing to fold.
        #[test]
        fn toggle_fold_falls_back_to_indentation_without_an_attached_syntax() {
            let doc = Document::from_text(
                "fn main() {\n    let x = 1;\n    /* multi\n    line\n    comment */\n}\nafter",
                UndoKind::Linear,
            );
            let mut v = view();
            assert!(!v.toggle_fold(&doc, 2));
        }

        /// Two views over the same `Syntax`-attached document each keep
        /// their own closed/open state — the same independence
        /// indent-derived folds already have, now also true when the
        /// range came from the parse tree instead.
        #[test]
        fn two_views_over_one_syntax_attached_document_fold_independently() {
            let mut doc =
                Document::from_text("fn main() {\n    let x = 1;\n}\nafter", UndoKind::Linear);
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));

            let mut a = view();
            let mut b = view();
            assert!(a.toggle_fold(&doc, 0));
            assert_eq!(a.fold_at(0), Some(&FoldRegion { start: 0, end: 1 }));
            assert!(b.fold_at(0).is_none());
            assert!(!b.is_line_hidden(1));

            assert!(b.toggle_fold(&doc, 0));
            assert_eq!(b.fold_at(0), Some(&FoldRegion { start: 0, end: 1 }));

            // Reopening `a`'s fold leaves `b`'s own copy closed.
            assert!(a.toggle_fold(&doc, 0));
            assert!(a.fold_at(0).is_none());
            assert_eq!(b.fold_at(0), Some(&FoldRegion { start: 0, end: 1 }));
        }

        /// A [`FoldSnapshot`] resolves its detected range off the parse
        /// tree it captured, not just indentation: on the block comment's
        /// header it finds the range only the syntax tree knows about,
        /// even once the document it was captured from is gone.
        #[test]
        fn fold_snapshot_detects_a_syntax_derived_range_without_the_document() {
            let mut doc = Document::from_text(
                "fn main() {\n    let x = 1;\n    /* multi\n    line\n    comment */\n}\nafter",
                UndoKind::Linear,
            );
            doc.attach_syntax(Syntax::new_for_language(SyntaxLanguage::Rust));
            let mut v = view();
            v.set_selections(quadraui_text::Selections::single(
                quadraui_text::Selection::cursor(Pos::new(2, 4)),
            ));
            let snapshot = FoldSnapshot::capture(&v, &doc);
            drop(doc);
            assert_eq!(
                snapshot.fold_def_query(2),
                Some(FoldRegion { start: 2, end: 3 })
            );
        }
    }
}
