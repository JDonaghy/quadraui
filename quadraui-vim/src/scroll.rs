//! Scroll and screen-position motions: `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/
//! `Ctrl-E`/`Ctrl-Y`, `H`/`M`/`L`, `zt`/`zz`/`zb` (plus their
//! first-non-blank `z<CR>`/`z.`/`z-` forms), and the horizontal-scroll
//! `zh`/`zl`/`zH`/`zL`/`zs`/`ze`. Ported from vimcode's
//! `Engine::scroll_and_move_by`/`page_down`/`page_up`/
//! `scroll_viewport_with_cursor`/`scroll_cursor_top`/`_center`/`_bottom`/
//! `screen_top_target`/`screen_bottom_target`/`middle_visible_line`/
//! `scroll_left_by`/`scroll_right_by`/`scroll_left_half_screen`/
//! `scroll_right_half_screen`/`clamp_cursor_to_horizontal_viewport`
//! (`src/core/engine/motions.rs`, `src/core/engine/accessors.rs`,
//! `src/core/engine/keys.rs`'s own `z` dispatch), re-expressed as pure
//! functions over [`HostContext::viewport_rows`]/[`HostContext::window_width`]
//! and [`HostContext::resolve_fold_query`] instead of vimcode's own
//! `View::scroll_top`/`View::scroll_left` fields and `View::folds` list —
//! [`crate::VimEngine`] keeps the persistent `scroll_top`/`scroll_left`
//! state itself and calls these to move it.
//!
//! Every vertical function here is stateless and fold-aware: a closed fold
//! occupies exactly one screen row regardless of how many buffer lines it
//! spans, so "the window's last row" is a buffer line only
//! [`next_visible_line`] can find — plain `scroll_top + viewport - 1`
//! arithmetic under-counts by however many lines are folded away. The
//! horizontal functions have no fold analogue: a column position is never
//! hidden the way a line can be.

use quadraui_text::{Pos, TextBuffer};

use crate::engine::HostContext;

/// The fold (if any, as its buffer line span) containing `line` — `None`
/// when [`HostContext::resolve_fold_query`] reports no fold hook, or
/// `line` isn't inside one.
pub(crate) fn fold_span(ctx: &HostContext, line: usize) -> Option<(usize, usize)> {
    let range = ctx.resolve_fold_query(Pos::new(line, 0))?;
    Some((range.start.line, range.end.line))
}

/// Widens `start..=end` to cover any fold its boundary lines are inside —
/// `:h fold-behavior`'s "most commands ... behave as if the fold is one
/// line": a linewise operator doubled on a folded line (`dd`, `yy`) takes
/// the fold's whole hidden span, not just the one line its header
/// occupies on screen.
pub(crate) fn fold_widen(ctx: &HostContext, start: usize, end: usize) -> (usize, usize) {
    let start = fold_span(ctx, start).map_or(start, |(span_start, _)| span_start);
    let end = fold_span(ctx, end).map_or(end, |(_, span_end)| span_end);
    (start, end)
}

/// The viewport height, never `0` (a `0`-row viewport can't show anything,
/// but every formula here divides or indexes by it).
pub(crate) fn viewport_lines(ctx: &HostContext) -> usize {
    ctx.viewport_rows.max(1)
}

/// `count` visible rows forward from `from`, skipping a closed fold's
/// hidden body as the one row its header occupies. Clamped to `max_line`.
pub(crate) fn next_visible_line<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    from: usize,
    count: usize,
) -> usize {
    let max_line = buf.line_count().saturating_sub(1);
    let mut line = from.min(max_line);
    for _ in 0..count {
        if line >= max_line {
            return max_line;
        }
        let next = match fold_span(ctx, line) {
            // Already sitting on this fold's one visible row (its
            // header) — its whole body is hidden, so one more visible
            // row leaves the fold entirely rather than landing inside it.
            // When the fold runs all the way to the buffer's last line,
            // there is no visible row below it at all, so this (and any
            // remaining) step stays put, same as real Vim's `j`.
            Some((_, end)) if end >= max_line => return line,
            Some((_, end)) => end + 1,
            None => line + 1,
        };
        line = next;
        // Landing inside a (different) closed fold from outside it: snap
        // back to its header, the one row that fold is visible on.
        if let Some((start, end)) = fold_span(ctx, line) {
            if line > start && line <= end {
                line = start;
            }
        }
        line = line.min(max_line);
    }
    line
}

/// `count` visible rows backward from `from`, skipping a closed fold's
/// hidden body — landing on its header line rather than inside it.
pub(crate) fn prev_visible_line(ctx: &HostContext, from: usize, count: usize) -> usize {
    let mut line = from;
    for _ in 0..count {
        if line == 0 {
            return 0;
        }
        line = match fold_span(ctx, line) {
            // Already sitting on this fold's one visible row — one more
            // visible row leaves it entirely, landing just above it.
            Some((start, _)) => start.saturating_sub(1),
            None => line - 1,
        };
        if let Some((start, end)) = fold_span(ctx, line) {
            if line > start && line <= end {
                line = start;
            }
        }
    }
    line
}

/// Vim's `'scroll'` option as `Ctrl-D`/`Ctrl-U` use it: half the window
/// height, rounded down, never `0`.
pub(crate) fn half_window(ctx: &HostContext) -> usize {
    (viewport_lines(ctx) / 2).max(1)
}

/// `Ctrl-D`/`Ctrl-U`: the new `(scroll_top, cursor_line)` after scrolling
/// `delta` visible rows (positive = down) and moving the cursor by the
/// same rows — vimcode's `scroll_and_move_by`.
pub(crate) fn scroll_and_move_by<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
    cursor_line: usize,
    delta: isize,
) -> (usize, usize) {
    let count = delta.unsigned_abs();
    if delta >= 0 {
        (
            next_visible_line(buf, ctx, scroll_top, count),
            next_visible_line(buf, ctx, cursor_line, count),
        )
    } else {
        (
            prev_visible_line(ctx, scroll_top, count),
            prev_visible_line(ctx, cursor_line, count),
        )
    }
}

/// `Ctrl-F`: the new `(scroll_top, cursor_line)` for a full page forward,
/// keeping a 2-row overlap with the previous page and landing the cursor
/// on the new top row. Once the last buffer line is already visible, Vim
/// stops stepping and shows just that last line.
pub(crate) fn page_down<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
) -> (usize, usize) {
    let viewport = viewport_lines(ctx);
    let max_line = buf.line_count().saturating_sub(1);
    if (scroll_top + viewport).saturating_sub(1) >= max_line {
        return (max_line, max_line);
    }
    let overlap = 2usize.min(viewport.saturating_sub(1));
    let step = viewport.saturating_sub(overlap);
    let new_top = next_visible_line(buf, ctx, scroll_top, step);
    (new_top, new_top)
}

/// `Ctrl-B`: the new `(scroll_top, cursor_line)` for a full page backward,
/// mirroring [`page_down`]. Already at the top of the buffer is a true
/// no-op (`None`). The cursor lands on the last row of the new window.
pub(crate) fn page_up<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
) -> Option<(usize, usize)> {
    if scroll_top == 0 {
        return None;
    }
    let viewport = viewport_lines(ctx);
    let max_line = buf.line_count().saturating_sub(1);
    let overlap = 2usize.min(viewport.saturating_sub(1));
    let step = viewport.saturating_sub(overlap);
    let new_top = prev_visible_line(ctx, scroll_top, step);
    let bottom = next_visible_line(buf, ctx, new_top, viewport.saturating_sub(1));
    Some((new_top, bottom.min(max_line).max(new_top)))
}

/// `Ctrl-E`/`Ctrl-Y`: the new `(scroll_top, cursor_line)` for scrolling
/// `count` visible rows (positive = down, `Ctrl-E`) while keeping the
/// cursor visible — it only moves if the scroll pushed it out of the
/// window, and then only as far as the window's near edge.
pub(crate) fn scroll_viewport_with_cursor<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
    cursor_line: usize,
    delta: isize,
    count: usize,
) -> (usize, usize) {
    let max_line = buf.line_count().saturating_sub(1);
    let new_top = if delta >= 0 {
        next_visible_line(buf, ctx, scroll_top, count)
    } else {
        prev_visible_line(ctx, scroll_top, count)
    };
    let viewport = viewport_lines(ctx);
    let cursor_line = if cursor_line < new_top {
        new_top.min(max_line)
    } else if cursor_line >= new_top + viewport {
        next_visible_line(buf, ctx, new_top, viewport.saturating_sub(1)).min(max_line)
    } else {
        cursor_line
    };
    (new_top, cursor_line)
}

/// `zt`/`z<CR>`: the new `scroll_top` landing the cursor's line at the top
/// of the window.
pub(crate) fn scroll_cursor_top(cursor_line: usize) -> usize {
    cursor_line
}

/// `zz`/`z.`: the new `scroll_top` centering the cursor's line in the
/// window.
pub(crate) fn scroll_cursor_center(ctx: &HostContext, cursor_line: usize) -> usize {
    let half = viewport_lines(ctx).saturating_sub(1) / 2;
    prev_visible_line(ctx, cursor_line, half)
}

/// `zb`/`z-`: the new `scroll_top` landing the cursor's line at the bottom
/// of the window.
pub(crate) fn scroll_cursor_bottom(ctx: &HostContext, cursor_line: usize) -> usize {
    cursor_line.saturating_sub(viewport_lines(ctx).saturating_sub(1))
}

/// `H`'s target: the `count`th visible row from the top of the window —
/// vimcode's `screen_top_target` (with `'scrolloff'` fixed at `0`, this
/// crate's current `HostContext` has none yet).
pub(crate) fn screen_top_target<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
    count: usize,
) -> usize {
    let viewport = viewport_lines(ctx);
    let max_line = buf.line_count().saturating_sub(1);
    let rows = count.saturating_sub(1).min(viewport.saturating_sub(1));
    next_visible_line(buf, ctx, scroll_top, rows).min(max_line)
}

/// `L`'s target: the `count`th visible row from the bottom of the window —
/// the mirror of [`screen_top_target`].
pub(crate) fn screen_bottom_target<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
    count: usize,
) -> usize {
    let viewport = viewport_lines(ctx);
    let max_line = buf.line_count().saturating_sub(1);
    let window_bottom = next_visible_line(buf, ctx, scroll_top, viewport.saturating_sub(1));
    let offset = count.saturating_sub(1);
    prev_visible_line(ctx, window_bottom, offset)
        .max(scroll_top)
        .min(max_line)
}

/// `M`'s target: the middle of the lines actually visible, which for a
/// buffer shorter than the window is fewer than [`viewport_lines`].
pub(crate) fn middle_visible_line<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
) -> usize {
    let viewport = viewport_lines(ctx);
    let last_visible = next_visible_line(buf, ctx, scroll_top, viewport.saturating_sub(1));
    let visible_count = last_visible.saturating_sub(scroll_top) + 1;
    scroll_top + (visible_count - 1) / 2
}

/// Keeps `scroll_top` showing `cursor_line`, scrolling as little as
/// possible — real Vim's redraw-before-every-command `update_topline()`.
/// Called once after every key a host drives through this crate, so a
/// plain cursor motion (`j`, `G`, …) that walks the cursor out of the
/// current window scrolls exactly the way Vim's own redraw would, without
/// every individual motion needing to know about scrolling itself.
/// Clamped so `scroll_top` never shows blank space past the last line.
pub(crate) fn clamp_scroll_top<B: TextBuffer + ?Sized>(
    buf: &B,
    ctx: &HostContext,
    scroll_top: usize,
    cursor_line: usize,
) -> usize {
    let viewport = viewport_lines(ctx);
    let max_line = buf.line_count().saturating_sub(1);
    let mut top = scroll_top.min(max_line);
    if cursor_line < top {
        top = cursor_line;
    } else {
        let bottom = next_visible_line(buf, ctx, top, viewport.saturating_sub(1));
        if cursor_line > bottom {
            top = cursor_line.saturating_sub(viewport.saturating_sub(1));
        }
    }
    let max_top = max_line.saturating_sub(viewport.saturating_sub(1));
    top.min(max_top)
}

/// `zh`: the new `scroll_left` after scrolling `count` display columns
/// left — vimcode's `scroll_left_by`. Never goes negative.
pub(crate) fn scroll_left_by(scroll_left: usize, count: usize) -> usize {
    scroll_left.saturating_sub(count)
}

/// `zl`: the new `scroll_left` after scrolling `count` display columns
/// right — vimcode's `scroll_right_by`. Unlike vertical scrolling, there is
/// no buffer-length ceiling: a line shorter than the new viewport leaves
/// trailing blank columns, same as real Vim.
pub(crate) fn scroll_right_by(scroll_left: usize, count: usize) -> usize {
    scroll_left + count
}

/// Vim's half-screen-width step for `zH`/`zL`: half [`HostContext::window_width`],
/// rounded down, never `0`.
pub(crate) fn half_window_width(ctx: &HostContext) -> usize {
    (ctx.window_width / 2).max(1)
}

/// `zH`: the new `scroll_left` after scrolling half a screen width left.
pub(crate) fn scroll_left_half_screen(ctx: &HostContext, scroll_left: usize) -> usize {
    scroll_left_by(scroll_left, half_window_width(ctx))
}

/// `zL`: the new `scroll_left` after scrolling half a screen width right.
pub(crate) fn scroll_right_half_screen(ctx: &HostContext, scroll_left: usize) -> usize {
    scroll_right_by(scroll_left, half_window_width(ctx))
}

/// `zs`: the new `scroll_left` putting the cursor's display column at the
/// window's left edge.
pub(crate) fn scroll_cursor_left_edge(cursor_display_col: usize) -> usize {
    cursor_display_col
}

/// `ze`: the new `scroll_left` putting the cursor's display column at the
/// window's right edge.
pub(crate) fn scroll_cursor_right_edge(ctx: &HostContext, cursor_display_col: usize) -> usize {
    cursor_display_col.saturating_sub(ctx.window_width.saturating_sub(1))
}

/// Clamps a display column onto the horizontal viewport at `scroll_left` —
/// `zh`/`zl`/`zH`/`zL`'s own cursor-follows-the-scroll adjustment, so that a
/// host's own per-key redraw doesn't immediately scroll back to the cursor
/// and undo it, the same reason [`clamp_scroll_top`] exists for the
/// vertical direction. [`HostContext::window_width`] of `0` (not yet known
/// to the host) disables this rather than clamping every column to `0`.
pub(crate) fn clamp_display_col_to_horizontal_viewport(
    ctx: &HostContext,
    scroll_left: usize,
    display_col: usize,
) -> usize {
    if ctx.window_width == 0 {
        return display_col;
    }
    let right_edge = scroll_left + ctx.window_width;
    if display_col < scroll_left {
        scroll_left
    } else if display_col >= right_edge {
        right_edge - 1
    } else {
        display_col
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::HostHooks;
    use quadraui_text::{Range, VecBuffer};

    /// A stateful [`HostHooks`] impl reporting a single, fixed fold — a
    /// view's own fold list, the kind of per-host state a bare `fn` pointer
    /// has no way to capture.
    #[derive(Debug)]
    struct FixedFold(Range);

    impl HostHooks for FixedFold {
        fn fold_query(&self, pos: Pos) -> Option<Range> {
            (pos.line >= self.0.start.line && pos.line <= self.0.end.line).then_some(self.0)
        }
    }

    fn ctx_with_rows(rows: usize) -> HostContext {
        HostContext {
            viewport_rows: rows,
            ..HostContext::default()
        }
    }

    fn ctx_with_width(width: usize) -> HostContext {
        HostContext {
            window_width: width,
            ..HostContext::default()
        }
    }

    fn buf_of(lines: usize) -> VecBuffer {
        VecBuffer::from_text(
            &(0..lines)
                .map(|n| format!("L{n}"))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    #[test]
    fn ctrl_d_scrolls_and_moves_by_half_the_window() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        let half = half_window(&ctx);
        assert_eq!(half, 11);
        let (top, cursor) = scroll_and_move_by(&buf, &ctx, 0, 0, half as isize);
        assert_eq!((top, cursor), (11, 11));
    }

    #[test]
    fn ctrl_f_keeps_a_two_line_overlap() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        let (top, cursor) = page_down(&buf, &ctx, 0);
        assert_eq!((top, cursor), (20, 20));
    }

    #[test]
    fn ctrl_b_at_the_very_top_is_a_no_op() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        assert_eq!(page_up(&buf, &ctx, 0), None);
    }

    #[test]
    fn h_m_l_read_off_the_current_scroll_top() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        assert_eq!(screen_top_target(&buf, &ctx, 8, 1), 8);
        assert_eq!(middle_visible_line(&buf, &ctx, 8), 18);
        assert_eq!(screen_bottom_target(&buf, &ctx, 8, 1), 29);
    }

    #[test]
    fn clamp_scroll_top_scrolls_minimally_into_view() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        // Cursor far below the current window: scroll just enough that it
        // becomes the new bottom row.
        assert_eq!(clamp_scroll_top(&buf, &ctx, 0, 25), 4);
        // Cursor above the window: scroll up to it exactly.
        assert_eq!(clamp_scroll_top(&buf, &ctx, 20, 5), 5);
        // Already visible: no change.
        assert_eq!(clamp_scroll_top(&buf, &ctx, 10, 15), 10);
    }

    #[test]
    fn clamp_scroll_top_never_shows_space_past_the_last_line() {
        let buf = buf_of(60);
        let ctx = ctx_with_rows(22);
        assert_eq!(clamp_scroll_top(&buf, &ctx, 0, 59), 38);
    }

    #[test]
    fn next_visible_line_does_not_move_past_a_fold_reaching_the_last_line() {
        // A 5-line buffer (lines 0-4) with a closed fold covering its
        // whole tail (1..=4): sitting on the fold's header, there is no
        // visible row below it to land on, so `j` doesn't move at all —
        // same as real Vim.
        let buf = buf_of(5);
        let fold = Range::new(Pos::new(1, 0), Pos::new(4, 0));
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedFold(fold))),
            ..ctx_with_rows(22)
        };
        assert_eq!(next_visible_line(&buf, &ctx, 1, 1), 1);
        // A count of more than one visible row also stays put.
        assert_eq!(next_visible_line(&buf, &ctx, 1, 3), 1);
        // Scroll/cursor callers through the same function see the same
        // "can't go past it" clamp rather than landing inside the fold.
        assert_eq!(scroll_and_move_by(&buf, &ctx, 1, 1, 1), (1, 1));
    }

    #[test]
    fn zh_zl_scroll_by_columns_and_never_go_negative() {
        assert_eq!(scroll_left_by(5, 1), 4);
        assert_eq!(scroll_left_by(0, 3), 0);
        assert_eq!(scroll_right_by(0, 1), 1);
        assert_eq!(scroll_right_by(10, 5), 15);
    }

    #[test]
    fn zh_zl_half_screen_steps_by_half_the_window_width() {
        let ctx = ctx_with_width(80);
        assert_eq!(scroll_left_half_screen(&ctx, 50), 10);
        assert_eq!(scroll_right_half_screen(&ctx, 0), 40);
    }

    #[test]
    fn zs_ze_put_the_cursor_at_the_window_edge() {
        let ctx = ctx_with_width(40);
        assert_eq!(scroll_cursor_left_edge(12), 12);
        assert_eq!(scroll_cursor_right_edge(&ctx, 50), 11);
    }

    #[test]
    fn horizontal_clamp_pulls_an_off_screen_column_into_view() {
        let ctx = ctx_with_width(40);
        // Left of the window: clamps to its left edge.
        assert_eq!(clamp_display_col_to_horizontal_viewport(&ctx, 10, 5), 10);
        // Right of the window: clamps to its last visible column.
        assert_eq!(clamp_display_col_to_horizontal_viewport(&ctx, 10, 60), 49);
        // Already visible: unchanged.
        assert_eq!(clamp_display_col_to_horizontal_viewport(&ctx, 10, 20), 20);
    }

    #[test]
    fn horizontal_clamp_is_a_no_op_with_an_unknown_window_width() {
        let ctx = ctx_with_width(0);
        assert_eq!(clamp_display_col_to_horizontal_viewport(&ctx, 10, 999), 999);
    }
}
