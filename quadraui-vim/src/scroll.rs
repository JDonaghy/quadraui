//! Scroll and screen-position motions: `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/
//! `Ctrl-E`/`Ctrl-Y`, `H`/`M`/`L`, and `zt`/`zz`/`zb` (plus their
//! first-non-blank `z<CR>`/`z.`/`z-` forms). Ported from vimcode's
//! `Engine::scroll_and_move_by`/`page_down`/`page_up`/
//! `scroll_viewport_with_cursor`/`scroll_cursor_top`/`_center`/`_bottom`/
//! `screen_top_target`/`screen_bottom_target`/`middle_visible_line`
//! (`src/core/engine/motions.rs`, `src/core/engine/accessors.rs`),
//! re-expressed as pure functions over [`HostContext::viewport_rows`] and
//! [`HostContext::resolve_fold_query`] instead of vimcode's own
//! `View::scroll_top` field and `View::folds` list — [`crate::VimEngine`]
//! keeps the persistent `scroll_top` state itself and calls these to move
//! it.
//!
//! Every function here is stateless and fold-aware: a closed fold occupies
//! exactly one screen row regardless of how many buffer lines it spans, so
//! "the window's last row" is a buffer line only [`next_visible_line`] can
//! find — plain `scroll_top + viewport - 1` arithmetic under-counts by
//! however many lines are folded away.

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
}
