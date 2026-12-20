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

use quadraui_text::{Pos, Selection};

use crate::document::Document;

use super::View;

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
pub fn wrap_segments(line: &str, viewport_cols: usize, linebreak: bool) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let total = chars.len();
    if viewport_cols == 0 || total <= viewport_cols {
        return vec![(0, total)];
    }
    let mut segments = Vec::new();
    let mut pos = 0;
    while pos < total {
        let remaining = total - pos;
        if remaining <= viewport_cols {
            segments.push((pos, total));
            break;
        }
        let end = pos + viewport_cols;
        let mut break_at = end;
        if linebreak {
            for i in (pos + 1..=end).rev() {
                if chars[i - 1] == ' ' || chars[i - 1] == '-' || chars[i - 1] == '/' {
                    break_at = i;
                    break;
                }
            }
        }
        segments.push((pos, break_at));
        // Guarantees forward progress even when `linebreak` backs the
        // break point all the way up to `pos`.
        pos = break_at.max(pos + 1);
    }
    segments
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

/// Builds the ordered row plan for `doc` under `view`'s current fold and
/// wrap state, at `view`'s own last-reported [`View::viewport_size`]: one
/// entry per fold header (never wrapped — its "N lines" marker stands for
/// the whole hidden body) and one entry per wrap segment of every other
/// visible line. [`visible_rows_at`] is the same plan at a caller-given
/// width.
///
/// Walks every buffer line once, so it's `O(line count)` — fine for
/// picking a wrap point or finding a fold to skip, the same cost vimcode's
/// own fold-skip motions pay, but a render path driving a very large
/// document from this directly on every keystroke should cache it and
/// invalidate on edits/fold or wrap changes rather than rebuild it per
/// frame.
pub fn visible_rows(doc: &Document, view: &View) -> Vec<VisualRow> {
    visible_rows_at(doc, view, view.viewport_cols)
}

/// [`visible_rows`], wrapping at `cols` columns when [`View::wrap`] is on
/// rather than at `view`'s own [`View::viewport_size`] — for a caller that
/// already knows the bounds it's about to render at (the first frame, or
/// the one right after a resize, before `view`'s cached size catches up
/// through a round trip) and would otherwise wrap at a stale width.
pub fn visible_rows_at(doc: &Document, view: &View, cols: usize) -> Vec<VisualRow> {
    let mut rows = Vec::new();
    let total = doc.line_count();
    let mut line = 0;
    while line < total {
        if let Some(fold) = view.fold_at(line) {
            let len = doc.line(line).map_or(0, |l| l.chars().count());
            rows.push(VisualRow {
                line,
                seg_start: 0,
                seg_end: len,
                is_fold_header: true,
                folded_line_count: fold.end - fold.start,
            });
            line = fold.end + 1;
            continue;
        }
        let text = doc.line(line).unwrap_or_default();
        let segments = if view.wrap {
            wrap_segments(&text, cols, view.linebreak)
        } else {
            vec![(0, text.chars().count())]
        };
        for (seg_start, seg_end) in segments {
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
    rows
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

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
    }

    pub fn linebreak(&self) -> bool {
        self.linebreak
    }

    pub fn set_linebreak(&mut self, linebreak: bool) {
        self.linebreak = linebreak;
    }

    /// `doc`'s row plan under this view's current fold/wrap state, at
    /// this view's own last-reported [`Self::viewport_size`] — see
    /// [`visible_rows`].
    pub fn visible_rows(&self, doc: &Document) -> Vec<VisualRow> {
        visible_rows(doc, self)
    }

    /// `doc`'s row plan as if the viewport were `cols` columns wide,
    /// without touching [`Self::viewport_size`] — for a caller building a
    /// frame at bounds it already knows (the first frame, or the one
    /// right after a resize) that would otherwise wrap at whatever
    /// [`Self::set_viewport_size`] last reported, one frame stale.
    pub fn visible_rows_at(&self, doc: &Document, cols: usize) -> Vec<VisualRow> {
        visible_rows_at(doc, self, cols)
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
}
