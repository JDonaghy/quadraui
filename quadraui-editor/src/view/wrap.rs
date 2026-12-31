//! Soft wrap on a [`View`]: wrap-point computation, the visible-row plan a
//! render path paints from, and cursor motion/hit-testing over wrapped
//! and folded content — ported from vimcode's `compute_word_wrap_segments`
//! (`core/engine/mod.rs`) and `window_builder.rs`'s line-building pass.
//!
//! [`visible_rows`] is the seam a backend-specific render path (TUI, GTK,
//! …) consumes: it turns a [`Document`] plus a [`View`]'s fold and wrap
//! state into an ordered list of rows to paint, each either one wrap
//! segment of a visible line or one fold header — entirely backend-free,
//! so every backend builds its own paint pass on the exact same plan
//! instead of re-deriving wrap points or fold skipping itself.
//!
//! [`View::wrap_cache`] memoizes the plan [`visible_rows`] last built:
//! unchanged since then, a call just clones it; a single-line edit (the
//! overwhelming majority of real editing — a keystroke, not a multi-line
//! paste) patches only that line's own rows in place, through
//! [`Document::last_line_edit`]; anything else (a fold or wrap setting
//! change, a line added or removed, an undo/redo snapshot swap) rebuilds
//! from scratch. So a cursor move or a same-shape edit's per-call cost no
//! longer grows with the document's line count, only with how many lines
//! the viewport actually shows — see `quadraui-editor/CHANGELOG.md`.

use std::cell::RefMut;

use quadraui_text::{Pos, Selection, TextBuffer};

use crate::document::{Document, LineEdit};

use super::folds::FoldRegion;
use super::{DocumentId, View};

/// Computes wrap segment boundaries for a line, as `(start_char,
/// end_char)` pairs — purely a display-time choice, never touching what's
/// actually stored in the buffer.
///
/// `linebreak` selects which wrap behaviour to use:
/// - `false`: hard-break exactly at `viewport_cols`, splitting a word
///   mid-way if that's where the column falls.
/// - `true`: break at a word boundary (space, hyphen, or `/`) at or
///   before the column, falling back to a hard break only when no
///   boundary exists in the segment.
///
/// The same segmentation vim's screen-line motions (`gj`/`gk`/`g0`/`g$`/
/// …) step through ([`quadraui_vim::motion::wrap_segments`]), so a
/// wrapped row painted from [`visible_rows`] is exactly the screen line
/// those motions move by.
pub fn wrap_segments(line: &str, viewport_cols: usize, linebreak: bool) -> Vec<(usize, usize)> {
    quadraui_vim::motion::wrap_segments(line, viewport_cols, linebreak)
}

/// One row a render path paints: either one wrap segment `[seg_start,
/// seg_end)` (in chars) of buffer line `line`, or — when `is_fold_header`
/// — that line's header standing in for `folded_line_count` hidden lines
/// below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualRow {
    pub line: usize,
    pub seg_start: usize,
    pub seg_end: usize,
    pub is_fold_header: bool,
    pub folded_line_count: usize,
}

/// A line's segment count/length, without ever reading its text when
/// nothing needs to wrap it: `view.wrap` off (the common case, and
/// always true for a fold header, which is never wrapped) only needs
/// [`TextBuffer::line_len`] — `O(log` buffer size`)` on the
/// [`crate::document::RopeBuffer`] every [`Document`] actually uses,
/// unlike [`Document::line`], which must assemble and allocate the
/// line's whole text whenever it spans more than one of the rope's
/// internal chunks. A multi-megabyte single line only ever pays that
/// allocation while it is itself being wrapped.
fn line_segments(doc: &Document, view: &View, line: usize, wrap: bool) -> Vec<(usize, usize)> {
    if wrap {
        let text = doc.line(line).unwrap_or_default();
        wrap_segments(&text, view.viewport_cols, view.linebreak)
    } else {
        vec![(0, doc.buffer().line_len(line))]
    }
}

/// Builds the ordered row plan for `doc` under `view`'s current fold and
/// wrap state from scratch: one entry per fold header (never wrapped —
/// its "N lines" marker stands for the whole hidden body) and one entry
/// per wrap segment of every other visible line. `row_start[line]` is
/// that line's first row's index into the returned `Vec` (or, for a line
/// hidden inside a fold's body, its header's); `row_start[line_count]` is
/// the total row count.
///
/// Walks every buffer line once, so it's `O(line count)` — the floor any
/// first build (or a build after something other than a single-line edit
/// invalidates the cache) pays; [`visible_rows`] is the caller everyone
/// outside this module goes through instead, which skips this entirely
/// on a cache hit or a single-line-edit patch.
fn build_full(doc: &Document, view: &View) -> (Vec<VisualRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let total = doc.line_count();
    let mut row_start = vec![0usize; total + 1];
    let mut line = 0;
    while line < total {
        if let Some(fold) = view.fold_at(line) {
            let len = doc.buffer().line_len(line);
            let header_slot = rows.len();
            rows.push(VisualRow {
                line,
                seg_start: 0,
                seg_end: len,
                is_fold_header: true,
                folded_line_count: fold.end - fold.start,
            });
            for slot in &mut row_start[line..=fold.end] {
                *slot = header_slot;
            }
            line = fold.end + 1;
            continue;
        }
        row_start[line] = rows.len();
        for (seg_start, seg_end) in line_segments(doc, view, line, view.wrap) {
            rows.push(VisualRow {
                line,
                seg_start,
                seg_end,
                is_fold_header: false,
                folded_line_count: 0,
            });
        }
        line += 1;
    }
    row_start[total] = rows.len();
    (rows, row_start)
}

/// [`visible_rows`]'s own memo of the plan it last built for one
/// [`View`] — see the module's own doc comment. Keyed on every input
/// [`build_full`] reads, *including* which [`Document`] it was built for
/// ([`Self::document`]), so a stale key (geometry changed, or the view
/// jumped to a different document) forces a full rebuild rather than
/// serving a plan that no longer matches. Two documents sharing a
/// revision number (both freshly opened, or both edited the same number
/// of times) would otherwise look like a cache hit on `doc_revision`
/// alone once a cross-document jump reassigns `View::document` without
/// touching this cache.
#[derive(Default)]
pub(crate) struct WrapCache {
    rows: Vec<VisualRow>,
    row_start: Vec<usize>,
    document: DocumentId,
    doc_revision: u64,
    line_count: usize,
    wrap: bool,
    linebreak: bool,
    viewport_cols: usize,
    folds: Vec<FoldRegion>,
}

impl WrapCache {
    fn geometry_matches(&self, view: &View) -> bool {
        self.document == view.document
            && self.wrap == view.wrap
            && self.linebreak == view.linebreak
            && self.viewport_cols == view.viewport_cols
            && self.folds == view.folds
    }

    /// Rewrites this cache's own copy of the plan from `rows`/`row_start`
    /// (a fresh [`build_full`] result), stamping it with `doc`/`view`'s
    /// current geometry.
    fn replace(
        &mut self,
        doc: &Document,
        view: &View,
        rows: Vec<VisualRow>,
        row_start: Vec<usize>,
    ) {
        self.rows = rows;
        self.row_start = row_start;
        self.document = view.document;
        self.doc_revision = doc.revision();
        self.line_count = doc.line_count();
        self.wrap = view.wrap;
        self.linebreak = view.linebreak;
        self.viewport_cols = view.viewport_cols;
        self.folds = view.folds.clone();
    }

    /// Patches `self.rows`/`row_start` in place for a [`LineEdit::Single`]
    /// touch to `line`, assuming [`Self::geometry_matches`] already held.
    /// `false` when `line` is out of this cache's own range (a stale
    /// cache that was never actually built for this document) — the
    /// caller falls back to [`build_full`] either way.
    fn patch_single_line(&mut self, doc: &Document, view: &View, line: usize) -> bool {
        if line >= self.line_count || line + 1 >= self.row_start.len() {
            return false;
        }
        let row_begin = self.row_start[line];
        let row_end = self.row_start[line + 1];
        // A line hidden inside a fold's body contributes no rows of its
        // own — its text never reaches the screen, so there is nothing
        // to recompute, only the revision to advance.
        if row_begin == row_end {
            self.doc_revision = doc.revision();
            return true;
        }
        let is_fold_header = self.rows[row_begin].is_fold_header;
        let folded_line_count = self.rows[row_begin].folded_line_count;
        // A fold header is never wrapped, same as `build_full`'s own
        // handling of one.
        let segments = line_segments(doc, view, line, view.wrap && !is_fold_header);
        if segments.len() == row_end - row_begin {
            for (row, (seg_start, seg_end)) in
                self.rows[row_begin..row_end].iter_mut().zip(segments)
            {
                row.seg_start = seg_start;
                row.seg_end = seg_end;
            }
        } else {
            let new_rows: Vec<VisualRow> = segments
                .into_iter()
                .map(|(seg_start, seg_end)| VisualRow {
                    line,
                    seg_start,
                    seg_end,
                    is_fold_header,
                    folded_line_count,
                })
                .collect();
            let delta = new_rows.len() as isize - (row_end - row_begin) as isize;
            self.rows.splice(row_begin..row_end, new_rows);
            for start in &mut self.row_start[line + 1..] {
                *start = (*start as isize + delta) as usize;
            }
        }
        self.doc_revision = doc.revision();
        true
    }

    /// [`row_index_for`] over this cache's own plan, but reading only
    /// `line`'s own rows (via [`Self::row_start`]) instead of walking
    /// from the plan's start — `O(line`'s own wrap segment count`)`, not
    /// `O(rows before` `line`)`.
    fn row_index_for_pos(&self, pos: Pos) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let line = pos.line.min(self.line_count.saturating_sub(1));
        let row_begin = self.row_start[line];
        let row_end = self
            .row_start
            .get(line + 1)
            .copied()
            .unwrap_or(self.rows.len());
        let mut best = row_begin.min(self.rows.len() - 1);
        for (i, row) in self.rows[row_begin..row_end].iter().enumerate() {
            best = row_begin + i;
            if pos.col < row.seg_end || row.is_fold_header {
                break;
            }
        }
        best
    }
}

/// Brings `view.wrap_cache` up to date with `doc`'s current content and
/// `view`'s own geometry — a cache hit, a single-line patch, or a full
/// [`build_full`] rebuild, in that order of preference, exactly as
/// [`visible_rows`] itself resolves. Every other reader of the cache
/// ([`visible_rows`], [`View::visible_row_count`],
/// [`View::visible_rows_window`], [`View::row_index_for_pos`]) goes
/// through this first, so none of them ever reads a stale plan.
fn ensure_fresh<'v>(doc: &Document, view: &'v View) -> RefMut<'v, WrapCache> {
    let mut cache = view.wrap_cache.borrow_mut();
    if cache.geometry_matches(view) {
        if cache.doc_revision == doc.revision() {
            return cache;
        }
        if doc.revision() == cache.doc_revision + 1 {
            if let LineEdit::Single { line } = doc.last_line_edit() {
                if cache.patch_single_line(doc, view, line) {
                    return cache;
                }
            }
        }
    }
    let (rows, row_start) = build_full(doc, view);
    cache.replace(doc, view, rows, row_start);
    cache
}

/// `doc`'s row plan under `view`'s current fold/wrap state — see the
/// module's own doc comment for how [`View::wrap_cache`] keeps this from
/// re-walking every line on every call. Clones the whole plan: a render
/// path that only needs one frame's worth of rows (or just the total
/// count, or just where one position falls) costs less through
/// [`View::visible_rows_window`]/[`View::visible_row_count`]/
/// [`View::row_index_for_pos`] instead, which never materialize more of
/// the plan than they return.
pub fn visible_rows(doc: &Document, view: &View) -> Vec<VisualRow> {
    ensure_fresh(doc, view).rows.clone()
}

/// The row in `rows` a position in `line` at `col` currently sits in: the
/// last row on `line` whose segment hasn't ended before `col` yet, or —
/// when `line` itself is hidden inside a fold body — the fold header row
/// standing in for it. Returns `0` if `rows` is empty or nothing on or
/// before `line` is found.
///
/// Public so a render path building a cursor or selection's `view_line`
/// from its own already-computed [`visible_rows`] plan (e.g.
/// `quadraui::app::EditorWidget::descriptor`) can resolve a buffer
/// [`crate::document::Document`] position the same way [`View::hit_test`]
/// and [`View::move_visual_line`] do, instead of recomputing the plan or
/// re-deriving this search.
pub fn row_index_for(rows: &[VisualRow], line: usize, col: usize) -> usize {
    let mut best = 0;
    for (i, row) in rows.iter().enumerate() {
        if row.line > line {
            break;
        }
        best = i;
        if row.line == line && (col < row.seg_end || row.is_fold_header) {
            break;
        }
    }
    best
}

/// `rows[idx]`'s highest column that still maps back onto `idx` itself
/// through [`row_index_for`]: `seg_end` on the last wrap segment of its
/// line (or a fold header, which never has a sibling segment), but
/// `seg_end - 1` on a *non-final* segment, since `seg_end` there is also
/// the next segment's `seg_start` and `row_index_for` would resolve it to
/// that following row instead.
fn max_col_in_row(rows: &[VisualRow], idx: usize) -> usize {
    let row = &rows[idx];
    let is_final_segment = rows.get(idx + 1).is_none_or(|next| next.line != row.line);
    if is_final_segment {
        row.seg_end
    } else {
        row.seg_end.saturating_sub(1).max(row.seg_start)
    }
}

impl View {
    pub fn wrap(&self) -> bool {
        self.wrap
    }

    /// Turns soft wrap on or off. Turning it on also resets
    /// [`Self::scroll_left`] to `0`: a wrapped line never scrolls
    /// horizontally (every column is on some visible row), so a
    /// horizontal scroll position from just before the switch would
    /// otherwise strand the viewport off to one side with nothing there
    /// to show. Turning it off leaves the scroll position alone — there
    /// is no unwrapped equivalent to reset it to.
    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        if wrap {
            self.scroll_left = 0;
        }
    }

    pub fn linebreak(&self) -> bool {
        self.linebreak
    }

    pub fn set_linebreak(&mut self, linebreak: bool) {
        self.linebreak = linebreak;
    }

    /// `doc`'s row plan under this view's current fold/wrap state — see
    /// [`visible_rows`].
    pub fn visible_rows(&self, doc: &Document) -> Vec<VisualRow> {
        visible_rows(doc, self)
    }

    /// The total number of rows [`Self::visible_rows`] would return,
    /// without cloning the plan itself — [`Self::scroll_by`]'s own
    /// clamp, and a scrollbar's "how far can this go" bound, need only
    /// the count.
    pub fn visible_row_count(&self, doc: &Document) -> usize {
        ensure_fresh(doc, self).rows.len()
    }

    /// At most `max_rows` rows of [`Self::visible_rows`]'s plan starting
    /// at `start_row` — what one frame's paint pass actually needs,
    /// without ever cloning a row this call doesn't return. Still pays
    /// whatever [`Self::wrap_cache`] itself costs to bring up to date (a
    /// clone-free cache hit, a single-line patch, or — the first call, or
    /// after a fold/wrap/viewport change — a full rebuild), same as
    /// [`Self::visible_rows`]; the saving here is the clone of every row
    /// *outside* the window, which a 100,000-line document otherwise
    /// pays on every frame for a viewport that only ever shows a few
    /// dozen.
    pub fn visible_rows_window(
        &self,
        doc: &Document,
        start_row: usize,
        max_rows: usize,
    ) -> Vec<VisualRow> {
        let cache = ensure_fresh(doc, self);
        let end = start_row.saturating_add(max_rows).min(cache.rows.len());
        let start = start_row.min(end);
        cache.rows[start..end].to_vec()
    }

    /// The row index into [`Self::visible_rows`]'s plan that `pos`
    /// resolves to — the same resolution the free function
    /// [`row_index_for`] does over an already-built plan, but without
    /// building or cloning one: cost depends only on how many wrap
    /// segments `pos.line` itself has, not on the document's line count,
    /// so [`crate::EditorHost`]-style callers resolving a cursor's row
    /// every frame (`quadraui::app::EditorWidget::scroll_to_cursor`/
    /// `descriptor`) no longer pay for the rest of the document to do it.
    pub fn row_index_for_pos(&self, doc: &Document, pos: Pos) -> usize {
        ensure_fresh(doc, self).row_index_for_pos(pos)
    }

    /// Maps a screen cell — `screen_row` rows below this view's first
    /// visible row, `screen_col` columns right of it — back to a buffer
    /// [`Pos`]. [`Self::scroll_top`] is read as an index into
    /// [`visible_rows`] (not a buffer line), so the two coincide exactly
    /// when nothing is wrapped or folded; [`Self::scroll_left`] only
    /// applies when wrap is off, since a wrapped line has nothing to
    /// scroll horizontally. `None` once `screen_row` runs past the last
    /// row.
    pub fn hit_test(&self, doc: &Document, screen_row: usize, screen_col: usize) -> Option<Pos> {
        let rows = visible_rows(doc, self);
        let row_idx = self.scroll_top.checked_add(screen_row)?;
        let row = rows.get(row_idx)?;
        let base_col = if self.wrap {
            row.seg_start
        } else {
            row.seg_start + self.scroll_left
        };
        let col = (base_col + screen_col).min(max_col_in_row(&rows, row_idx));
        Some(Pos::new(row.line, col))
    }

    /// Moves every selection by `delta` visual rows (negative = up),
    /// honouring wrap segments and fold headers the same way
    /// [`Self::hit_test`]'s row plan does — the shared basis for vim's
    /// `gj`/`gk` and VS Code's wrap-aware Up/Down (`cursorMove` with `by:
    /// "wrappedLine"`). Extends the selection (keeps its anchor) when
    /// `extend` is set, the way Shift held with either motion does;
    /// otherwise collapses to a cursor at the new position, like plain
    /// `gj`/`gk`/Up/Down.
    pub fn move_visual_line(&mut self, doc: &Document, delta: isize, extend: bool) {
        if delta == 0 {
            return;
        }
        let rows = visible_rows(doc, self);
        if rows.is_empty() {
            return;
        }
        let last = rows.len() as isize - 1;
        self.selections.map(|sel| {
            let idx = row_index_for(&rows, sel.head.line, sel.head.col);
            // Preserve the column's offset into its current segment
            // (its "virtual column"), not its absolute buffer column —
            // moving onto the continuation of a wrapped line should land
            // at the same screen column, not snap to the segment's start.
            let offset = sel.head.col.saturating_sub(rows[idx].seg_start);
            let target = (idx as isize + delta).clamp(0, last) as usize;
            let row = &rows[target];
            let col = (row.seg_start + offset).min(max_col_in_row(&rows, target));
            let head = Pos::new(row.line, col);
            if extend {
                Selection::new(sel.anchor, head)
            } else {
                Selection::cursor(head)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::UndoKind;
    use crate::keymap::{VsCodeHostContext, VsCodeKeymap};
    use crate::view::DocumentId;
    use quadraui_text::Selections;

    fn view(viewport_cols: usize) -> View {
        let mut v = View::new(
            DocumentId(0),
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        v.set_viewport_size(24, viewport_cols);
        v
    }

    #[test]
    fn wrap_segments_hard_breaks_mid_word_by_default() {
        assert_eq!(wrap_segments("helloworld", 5, false), vec![(0, 5), (5, 10)]);
    }

    #[test]
    fn wrap_segments_linebreak_backs_up_to_a_word_boundary() {
        assert_eq!(wrap_segments("hello world", 8, true), vec![(0, 6), (6, 11)]);
    }

    #[test]
    fn wrap_segments_falls_back_to_a_hard_break_with_no_boundary() {
        assert_eq!(wrap_segments("helloworld", 5, true), vec![(0, 5), (5, 10)]);
    }

    #[test]
    fn wrap_segments_is_one_piece_when_the_line_fits() {
        assert_eq!(wrap_segments("short", 80, false), vec![(0, 5)]);
        assert_eq!(wrap_segments("short", 80, true), vec![(0, 5)]);
    }

    #[test]
    fn visible_rows_is_one_row_per_line_with_wrap_off() {
        let doc = Document::from_text("one two three\nfour", UndoKind::Linear);
        let v = view(80);
        let rows = v.visible_rows(&doc);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].line, 0);
        assert_eq!(rows[1].line, 1);
    }

    #[test]
    fn visible_rows_expands_a_long_line_into_several_segments_when_wrapped() {
        let doc = Document::from_text("aaaaaaaaaabbbbbbbbbb\nshort", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        let rows = v.visible_rows(&doc);
        // Line 0 wraps into two 10-char segments, then line 1 is its own row.
        assert_eq!(rows.len(), 3);
        assert_eq!(
            (rows[0].line, rows[0].seg_start, rows[0].seg_end),
            (0, 0, 10)
        );
        assert_eq!(
            (rows[1].line, rows[1].seg_start, rows[1].seg_end),
            (0, 10, 20)
        );
        assert_eq!(rows[2].line, 1);
    }

    #[test]
    fn visible_rows_collapses_a_closed_fold_to_one_header_row() {
        let doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut v = view(80);
        v.close_fold(1, 3);
        let rows = v.visible_rows(&doc);
        let lines: Vec<usize> = rows.iter().map(|r| r.line).collect();
        assert_eq!(lines, vec![0, 1, 4]);
        assert!(rows[1].is_fold_header);
        assert_eq!(rows[1].folded_line_count, 2);
    }

    #[test]
    fn set_wrap_true_resets_scroll_left_but_set_wrap_false_leaves_it() {
        let mut v = view(10);
        v.set_scroll(0, 7);
        v.set_wrap(true);
        assert_eq!(v.scroll_left(), 0);

        v.set_scroll(0, 7);
        v.set_wrap(false);
        assert_eq!(v.scroll_left(), 7);
    }

    #[test]
    fn hit_test_maps_a_wrapped_segment_back_to_a_buffer_column() {
        let doc = Document::from_text("aaaaaaaaaabbbbbbbbbb", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        // Second screen row (the second segment), third column into it.
        assert_eq!(v.hit_test(&doc, 1, 3), Some(Pos::new(0, 13)));
        assert_eq!(v.hit_test(&doc, 0, 3), Some(Pos::new(0, 3)));
    }

    #[test]
    fn hit_test_honours_scroll_left_only_when_not_wrapped() {
        let doc = Document::from_text("abcdefghij", UndoKind::Linear);
        let mut v = view(80);
        v.set_scroll(0, 4);
        assert_eq!(v.hit_test(&doc, 0, 2), Some(Pos::new(0, 6)));
    }

    #[test]
    fn move_visual_line_steps_across_wrap_segments_before_the_next_logical_line() {
        let doc = Document::from_text("aaaaaaaaaabbbbbbbbbb\nshort", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        v.set_selections(Selections::cursor(Pos::new(0, 3)));

        v.move_visual_line(&doc, 1, false);
        assert_eq!(v.selections().primary().head, Pos::new(0, 13));

        v.move_visual_line(&doc, 1, false);
        assert_eq!(v.selections().primary().head, Pos::new(1, 3));
    }

    #[test]
    fn move_visual_line_up_from_eol_lands_on_the_shorter_earlier_segment_not_past_it() {
        // Regression: segments (0,10),(10,20); cursor at the EOL column
        // 20 (end of the second segment). `gk` must land somewhere on the
        // first segment (col < 10), not bounce back onto the second
        // segment's start column (10) and get stuck there forever.
        let doc = Document::from_text("aaaaaaaaaaaaaaaaaaaa", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        v.set_selections(Selections::cursor(Pos::new(0, 20)));

        v.move_visual_line(&doc, -1, false);
        let head = v.selections().primary().head;
        assert_eq!(head, Pos::new(0, 9));

        // From there, `gk` again is a no-op clamp (already on the first
        // row) rather than sliding back down to row 1.
        v.move_visual_line(&doc, -1, false);
        assert_eq!(v.selections().primary().head, Pos::new(0, 9));
    }

    #[test]
    fn hit_test_clicking_past_a_non_final_segments_end_stays_on_that_segment() {
        let doc = Document::from_text("aaaaaaaaaaaaaaaaaaaa", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        // Screen row 0 is segment (0,10); clicking at col 10 (one past
        // its last real char) must not resolve to col 10, which is the
        // next segment's `seg_start` and belongs to screen row 1.
        assert_eq!(v.hit_test(&doc, 0, 10), Some(Pos::new(0, 9)));
        // Screen row 1 is the final segment (10,20); clicking at its end
        // is legitimately an EOL position and stays there.
        assert_eq!(v.hit_test(&doc, 1, 10), Some(Pos::new(0, 20)));
    }

    #[test]
    fn move_visual_line_skips_a_closed_folds_body() {
        let doc = Document::from_text("one\ntwo\nthree\nfour", UndoKind::Linear);
        let mut v = view(80);
        v.close_fold(1, 2);
        v.set_selections(Selections::cursor(Pos::new(0, 0)));

        // Down from the header before the fold lands on the fold header
        // line itself (still a real, visible row)...
        v.move_visual_line(&doc, 1, false);
        assert_eq!(v.selections().primary().head.line, 1);
        // ...and one more step skips straight past the hidden body.
        v.move_visual_line(&doc, 1, false);
        assert_eq!(v.selections().primary().head.line, 3);
    }

    #[test]
    fn move_visual_line_with_extend_keeps_the_anchor() {
        let doc = Document::from_text("one\ntwo\nthree", UndoKind::Linear);
        let mut v = view(80);
        v.set_selections(Selections::cursor(Pos::new(0, 1)));

        v.move_visual_line(&doc, 1, true);
        let sel = *v.selections().primary();
        assert_eq!(sel.anchor, Pos::new(0, 1));
        assert_eq!(sel.head, Pos::new(1, 1));
    }

    #[test]
    fn visible_rows_cache_hit_returns_the_same_plan_without_an_edit() {
        let doc = Document::from_text("one\ntwo\nthree", UndoKind::Linear);
        let v = view(80);
        let first = v.visible_rows(&doc);
        // No edit landed in between: a pure re-read (the common cursor
        // move/frame-paint case) must come back identical, served from
        // `View::wrap_cache` rather than a fresh walk.
        assert_eq!(v.visible_rows(&doc), first);
    }

    #[test]
    fn visible_rows_rebuilds_after_a_cross_document_jump_even_at_the_same_revision() {
        // Two freshly-opened documents share a revision (0) and a line
        // count, but different content: a cross-document jump (vim
        // global mark, jumplist, ...) reassigns `View::document` without
        // touching `wrap_cache`, which keyed only on revision/geometry
        // before the document id was added to it — a false cache hit
        // would hand the new document the old one's plan.
        let doc1 = Document::from_text("one\ntwo", UndoKind::Linear);
        let doc2 = Document::from_text("aaaaaaaaaaaaaaaaaaaa\nbb", UndoKind::Linear);
        assert_eq!(doc1.revision(), doc2.revision());

        let mut v = view(80);
        v.document = DocumentId(1);
        let for_doc1 = v.visible_rows(&doc1);
        assert_eq!(for_doc1[0].seg_end, 3); // "one"

        // Jump to the other document, same as `Editor::handle_jump` does.
        v.document = DocumentId(2);
        let for_doc2 = v.visible_rows(&doc2);
        assert_eq!(for_doc2[0].seg_end, 20); // "aaaaaaaaaaaaaaaaaaaa", not "one"
        assert_eq!(for_doc2.len(), 2);
    }

    #[test]
    fn visible_rows_patches_an_unwrapped_single_line_edit_in_place() {
        let mut doc = Document::from_text("one\ntwo\nthree", UndoKind::Linear);
        let v = view(80);
        let _ = v.visible_rows(&doc); // populates the cache
        doc.apply(quadraui_text::Edit::insert(Pos::new(1, 3), "!!"))
            .unwrap();

        let patched = v.visible_rows(&doc);
        let fresh_view = view(80);
        let expected = fresh_view.visible_rows(&doc);
        assert_eq!(patched, expected);
        assert_eq!(patched[1].seg_end, 5); // "two!!"

        // Lines before/after the edit keep their own untouched rows.
        assert_eq!((patched[0].line, patched[0].seg_end), (0, 3));
        assert_eq!((patched[2].line, patched[2].seg_end), (2, 5));
    }

    #[test]
    fn visible_rows_patches_a_wrapped_line_whose_segment_count_changes() {
        let mut doc = Document::from_text("short\nhi\nshort2", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        let before = v.visible_rows(&doc);
        assert_eq!(before.len(), 3); // each line fits in one 10-col segment

        // Growing the middle line past the wrap width must now split it
        // into two segments, shifting every row after it.
        doc.apply(quadraui_text::Edit::insert(Pos::new(1, 2), "ello world"))
            .unwrap();
        let patched = v.visible_rows(&doc);
        let fresh_view = {
            let mut fv = view(10);
            fv.set_wrap(true);
            fv
        };
        let expected = fresh_view.visible_rows(&doc);
        assert_eq!(patched, expected);
        assert_eq!(patched.len(), 4);
        assert_eq!(patched[3].line, 2); // "short2" still the last line
    }

    #[test]
    fn visible_rows_patch_leaves_a_hidden_folded_line_edit_a_no_op() {
        let mut doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut v = view(80);
        v.close_fold(1, 3);
        let before = v.visible_rows(&doc);

        // `c` (line 2) is hidden inside the closed fold's body (header
        // `1`, hidden `2..=3`): editing it changes no row at all, just
        // the cached revision.
        doc.apply(quadraui_text::Edit::insert(Pos::new(2, 1), "!"))
            .unwrap();
        let after = v.visible_rows(&doc);
        assert_eq!(before, after);
    }

    #[test]
    fn visible_rows_falls_back_to_a_full_rebuild_for_a_multiline_edit() {
        let mut doc = Document::from_text("one\ntwo\nthree", UndoKind::Linear);
        let v = view(80);
        let _ = v.visible_rows(&doc);
        doc.apply(quadraui_text::Edit::insert(Pos::new(0, 3), "\nnew"))
            .unwrap();

        let rebuilt = v.visible_rows(&doc);
        let fresh_view = view(80);
        assert_eq!(rebuilt, fresh_view.visible_rows(&doc));
        assert_eq!(rebuilt.len(), 4);
    }

    #[test]
    fn visible_rows_rebuilds_when_the_view_s_own_geometry_changes() {
        let doc = Document::from_text("aaaaaaaaaaaaaaaaaaaa", UndoKind::Linear);
        let mut v = view(80);
        let unwrapped = v.visible_rows(&doc);
        assert_eq!(unwrapped.len(), 1);

        v.set_wrap(true);
        v.set_viewport_size(24, 10);
        let wrapped = v.visible_rows(&doc);
        assert_eq!(wrapped.len(), 2);
    }

    #[test]
    fn visible_row_count_matches_visible_rows_len() {
        let doc = Document::from_text("one\ntwo\nthree\nfour\nfive", UndoKind::Linear);
        let v = view(80);
        assert_eq!(v.visible_row_count(&doc), v.visible_rows(&doc).len());
    }

    #[test]
    fn visible_rows_window_is_a_slice_of_the_full_plan() {
        let doc = Document::from_text("one\ntwo\nthree\nfour\nfive", UndoKind::Linear);
        let v = view(80);
        let full = v.visible_rows(&doc);
        assert_eq!(v.visible_rows_window(&doc, 1, 2), full[1..3]);
        // Past the end: clamps instead of panicking.
        assert_eq!(v.visible_rows_window(&doc, 4, 10), full[4..5]);
        assert_eq!(v.visible_rows_window(&doc, 10, 10), Vec::new());
    }

    #[test]
    fn row_index_for_pos_matches_the_free_function_over_the_full_plan() {
        let doc = Document::from_text("aaaaaaaaaaaaaaaaaaaa\nshort", UndoKind::Linear);
        let mut v = view(10);
        v.set_wrap(true);
        let rows = v.visible_rows(&doc);

        for &(line, col) in &[(0, 0), (0, 9), (0, 10), (0, 19), (1, 0), (1, 5)] {
            let pos = Pos::new(line, col);
            assert_eq!(
                v.row_index_for_pos(&doc, pos),
                row_index_for(&rows, pos.line, pos.col),
                "mismatch at {pos:?}"
            );
        }
    }

    #[test]
    fn row_index_for_pos_snaps_a_hidden_line_to_its_fold_header() {
        let doc = Document::from_text("a\nb\nc\nd\ne", UndoKind::Linear);
        let mut v = view(80);
        v.close_fold(1, 3);
        let rows = v.visible_rows(&doc);

        let pos = Pos::new(2, 0); // "c", hidden inside the fold's body
        assert_eq!(
            v.row_index_for_pos(&doc, pos),
            row_index_for(&rows, pos.line, pos.col)
        );
        assert!(rows[v.row_index_for_pos(&doc, pos)].is_fold_header);
    }
}
