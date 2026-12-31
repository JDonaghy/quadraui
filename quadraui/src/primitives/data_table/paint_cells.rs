//! Cell-grid rasteriser for [`crate::DataTable`].
//!
//! Renders column headers with sort indicators, then body rows with
//! per-cell text aligned within resolved column bounds. Selected row
//! uses `theme.selection_bg`. Focused table highlights the selected
//! row more prominently.
//!
//! `table.bordered` draws a rounded frame around `area` and insets all
//! content by 1 cell, matching the inset `DataTable::layout` reserves.

use ratatui::layout::Rect;

use crate::cell_surface::{solid_style, CellStyle, CellSurface};
use crate::primitives::cell_grid::paint_cells::paint_edit_cell;
use crate::primitives::data_table::{
    Column, ColumnAlign, ColumnMeasure, DataRow, DataTable, DataTableGlyphs, DataTableLayout,
    DataTablePaintState, ResolvedColumn, SortDirection,
};
use crate::primitives::row_stack::stack_rows_from;
use crate::style::Style;
use crate::theme::Theme;
use crate::tui::align_offset;
use crate::types::Color;

/// A header cell's own measured width, in display cells: `title`'s
/// character count, plus a space and `detail`'s when the column carries
/// one — the same text [`draw_header`] paints, so a `Content` column
/// sizes to exactly what its header shows.
fn header_cell_width(col: &Column) -> f32 {
    let title_w = col.title.chars().count() as f32;
    match &col.detail {
        Some(detail) => title_w + 1.0 + detail.chars().count() as f32,
        None => title_w,
    }
}

/// Resolve the cell-grid layout [`draw_data_table_inner`] paints `table`
/// at, without touching a buffer.
///
/// This is the **single** definition of TUI DataTable geometry: both the
/// paint and [`DataTable`]'s `Primitive::layout` on a cell grid go
/// through it, so the layout a hit-test runs against is bit-for-bit the
/// layout that was painted.
pub(crate) fn cell_data_table_layout(area: Rect, table: &DataTable) -> DataTableLayout {
    let mut layout = table.layout(
        area.width as f32,
        area.height as f32,
        1.0,
        1.0,
        1.0,
        |col| ColumnMeasure::new(header_cell_width(col)),
    );

    // TUI is cell-granular: every column paints at a *rounded* offset,
    // not the raw fractional `h_scroll`. `hit_test` / `column_hit` do no
    // rounding of their own — they trust `DataTableLayout::h_scroll` to
    // already equal what was painted — so this must be rounded here, once,
    // before the layout is handed back to callers for hit-testing.
    layout.h_scroll = table.h_scroll.round();
    layout
}

/// Draw a `DataTable` into `area`. `hovered_idx` carries per-frame
/// hover state so the rasteriser can tint the hovered row. Returns
/// the layout used for painting so callers can hit-test at the same
/// coordinates.
#[cfg(test)]
fn paint_hovered(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    hovered_idx: Option<usize>,
) -> DataTableLayout {
    paint_with_glyphs(surface, area, table, theme, hovered_idx, None, false)
}

/// [`paint_hovered`] with an optional app-supplied [`DataTableGlyphs`]
/// override for the column-header sort-direction indicators;
/// `nerd_fonts_enabled` picks each override [`Icon`][crate::Icon]'s
/// `glyph` vs. `fallback` form (see
/// [`crate::Backend::nerd_fonts_enabled`]).
///
/// `glyphs: None`, and any direction the override leaves `None`, keeps
/// TUI's own plain Unicode `▲`/`▼` — not the GUI backends' codicon
/// defaults (`crate::codicon::SORT_ASCENDING`/`SORT_DESCENDING`).
#[cfg(test)]
fn paint_with_glyphs(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    hovered_idx: Option<usize>,
    glyphs: Option<&DataTableGlyphs>,
    nerd_fonts_enabled: bool,
) -> DataTableLayout {
    let state = DataTablePaintState::default().with_hovered_idx(hovered_idx);
    draw_data_table_inner(
        surface,
        area,
        table,
        theme,
        &Style::default(),
        &state,
        glyphs,
        nerd_fonts_enabled,
    )
}

/// [`paint_hovered`], plus a pixel-precise scroll position via
/// [`DataTablePaintState::scroll_px`] instead of only
/// [`DataTable::scroll_offset`]'s whole-row value.
///
/// TUI is a cell grid: `scroll_px` wins over `scroll_offset` (see
/// [`DataTable::effective_scroll_offset`]) but is quantised to a whole
/// row — the sub-row remainder is computed and then simply never read,
/// so TUI never paints a partial row. `state.scroll_px: None` (the
/// default a `state` built with [`DataTablePaintState::default`]
/// carries) resolves to exactly the pre-existing whole-row behaviour.
#[cfg(test)]
fn paint_with_state(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    state: &DataTablePaintState,
) -> DataTableLayout {
    draw_data_table_inner(
        surface,
        area,
        table,
        theme,
        &Style::default(),
        state,
        None,
        false,
    )
}

/// Shared paint context for [`draw_header`], [`draw_row`] and
/// [`draw_cell`]; columns clip against `area`.
#[derive(Clone, Copy)]
pub(crate) struct RowPaintCtx<'a> {
    pub table: &'a DataTable,
    pub layout: &'a DataTableLayout,
    pub theme: &'a Theme,
    pub style: &'a Style,
    pub area: Rect,
}

impl RowPaintCtx<'_> {
    /// 1-cell inset on every edge when bordered (matches `layout.inset_*`).
    fn ox(&self) -> u16 {
        u16::from(self.table.bordered)
    }

    /// Interior x bounds (right exclusive) all content clips to.
    fn bounds(&self) -> (i32, i32) {
        let ox = self.ox() as i32;
        let x = self.area.x as i32;
        (x + ox, x + self.area.width as i32 - ox)
    }

    /// Column screen x + cell-rounded width after the rounded `h_scroll`
    /// `layout_primitive` carries, or `None` when clipped fully outside
    /// [`Self::bounds`] or rounded to zero width.
    ///
    /// Both edges are rounded and the width derived from them, so adjacent
    /// fractional columns tile the grid exactly: column N's right-edge
    /// separator cell is never column N+1's first cell.
    fn column(&self, rc: &ResolvedColumn) -> Option<(i32, u16)> {
        let (x0, x1) = self.bounds();
        let left = rc.x.round();
        let right = (rc.x + rc.width).round();
        let x = x0 + left as i32 - self.layout.h_scroll as i32;
        let w = (right - left).max(0.0) as u16;
        (x + w as i32 > x0 && x < x1 && w != 0).then_some((x, w))
    }
}

/// Width a cell may paint into: one less than the column, reserving the
/// right-edge separator cell every column but the last one carries.
fn usable_width(ctx: &RowPaintCtx<'_>, col_idx: usize, col_w: u16) -> u16 {
    col_w.saturating_sub(u16::from(col_idx + 1 < ctx.table.columns.len()))
}

/// [`usable_width`] inset on both sides by [`DataTable::padding_cells`] —
/// the left offset a cell's content starts at (added to `col_x`), and the
/// narrowed width budget it aligns and ellipsis-truncates within.
fn padded_usable(ctx: &RowPaintCtx<'_>, col_idx: usize, col_w: u16) -> (i32, u16) {
    let pad = ctx.table.padding_cells();
    let usable = usable_width(ctx, col_idx, col_w).saturating_sub(2 * pad);
    (pad as i32, usable)
}

/// Fill a full-width band at `y` with `(fg, bg)`, then walk every
/// visible column, handing its index and screen bounds to `cell`. With
/// `separators`, each column but the last also gets its right-edge
/// divider glyph first — the header and body rows want it, the footer
/// does not. The shared skeleton of all three bands.
fn draw_band(
    surface: &mut dyn CellSurface,
    ctx: &RowPaintCtx<'_>,
    y: u16,
    (fg, bg): (Color, Color),
    separators: bool,
    mut cell: impl FnMut(&mut dyn CellSurface, usize, i32, u16),
) {
    let (area, ox) = (ctx.area, ctx.ox());
    let (x0, x1) = ctx.bounds();
    let sep_fg = ctx.theme.separator;
    for x in ox..area.width.saturating_sub(ox) {
        surface.put_char(area.x + x, y, ' ', solid_style(fg, bg));
    }
    for (col_idx, rc) in ctx.layout.columns.iter().enumerate() {
        let Some((col_x, col_w)) = ctx.column(rc) else {
            continue;
        };
        let sep_cx = col_x + col_w as i32 - 1;
        if separators && col_idx + 1 < ctx.table.columns.len() && sep_cx >= x0 && sep_cx < x1 {
            surface.put_char(sep_cx as u16, y, '│', solid_style(sep_fg, bg));
        }
        cell(surface, col_idx, col_x, col_w);
    }
}

/// Paint `chars` left to right from `x` at `y` over `bg`, each with its
/// own foreground, skipping cells left of `clip.0` and stopping at
/// `clip.1`. Shared by the header titles, a header's muted `detail` and
/// the footer spans.
fn draw_chars(
    surface: &mut dyn CellSurface,
    x: i32,
    y: u16,
    clip: (i32, i32),
    bg: Color,
    bold: bool,
    chars: impl Iterator<Item = (char, Color)>,
) {
    for (i, (ch, fg)) in chars.enumerate() {
        let cx = x + i as i32;
        if cx >= clip.1 {
            break;
        }
        if cx >= clip.0 {
            let style = CellStyle {
                bold,
                ..solid_style(fg, bg)
            };
            surface.put_char(cx as u16, y, ch, style);
        }
    }
}

/// Header row: background fill, title + sort glyph per column,
/// separators.
pub(crate) fn draw_header(
    surface: &mut dyn CellSurface,
    header_y: u16,
    ctx: &RowPaintCtx<'_>,
    glyphs: Option<&DataTableGlyphs>,
    nerd_fonts_enabled: bool,
) {
    let table = ctx.table;
    let fg = ctx.theme.foreground;
    let muted_fg = ctx.theme.muted_fg;
    let bg = ctx.theme.tab_bar_bg;
    let (x0, x1) = ctx.bounds();
    let sort = table.sort.map(|(si, dir)| {
        let (icon, plain) = match dir {
            SortDirection::Ascending => (glyphs.and_then(|g| g.sort_ascending_glyph()), "▲"),
            SortDirection::Descending => (glyphs.and_then(|g| g.sort_descending_glyph()), "▼"),
        };
        (
            si,
            icon.map_or(plain, |icon| icon.resolve(nerd_fonts_enabled)),
        )
    });
    let paint = |surface: &mut dyn CellSurface, col_idx: usize, col_x: i32, col_w: u16| {
        let Some(col) = table.columns.get(col_idx) else {
            return;
        };
        // `style.text_transform` applied to the already-resolved title,
        // before the sort glyph (not app text) is appended — the same
        // already-resolved-text transform the pixel-backend header
        // painter applies.
        let title = ctx.style.text_transform.apply(&col.title);
        let title = match sort {
            Some((si, glyph)) if si == col_idx => format!("{} {glyph}", title),
            _ => title.into_owned(),
        };
        let (pad, usable_w) = padded_usable(ctx, col_idx, col_w);
        let title_len = title.chars().count() as u16;
        // A `detail` shrinks (and, once empty, drops) before `title` ever
        // does — the muted part gives way first when the column is too
        // narrow for both.
        let detail = col
            .detail
            .as_deref()
            .map(|d| ctx.style.text_transform.apply(d));
        let (detail, gap_len) = match detail {
            Some(detail) => {
                let budget = usable_w.saturating_sub(title_len + 1);
                let detail_len = detail.chars().count() as u16;
                if detail_len <= budget {
                    (Some(detail.into_owned()), 1u16)
                } else if budget == 0 {
                    (None, 0u16)
                } else {
                    let truncated: String = detail.chars().take(budget as usize).collect();
                    (Some(truncated), 1u16)
                }
            }
            None => (None, 0u16),
        };
        let detail_len = detail.as_deref().map_or(0, |d| d.chars().count()) as u16;
        let total_len = title_len + gap_len + detail_len;
        let start = pad + align_offset(col.align, total_len, usable_w) as i32;
        let clip = (x0, x1.min(col_x + pad + usable_w as i32));
        let chars = title.chars().map(|ch| (ch, fg));
        draw_chars(surface, col_x + start, header_y, clip, bg, true, chars);
        if let Some(detail) = detail {
            let detail_x = col_x + start + title_len as i32 + gap_len as i32;
            let chars = detail.chars().map(|ch| (ch, muted_fg));
            draw_chars(surface, detail_x, header_y, clip, bg, false, chars);
        }
    };
    draw_band(surface, ctx, header_y, (fg, bg), true, paint);
}

/// Given a column index + visible (clipped) cell rect, paint it and
/// return `true`, or decline (`false`) to fall through to [`draw_cell`].
/// The hook owns the whole visible column, separator cell included: the
/// separator paints before the hook runs, so a hook that fills its rect
/// erases it. The default [`draw_cell`] reserves it via [`usable_width`].
pub(crate) type CellPaintHook<'a> = dyn FnMut(&mut dyn CellSurface, usize, Rect) -> bool + 'a;

/// Default body-cell text painter — ellipsis-truncated by display
/// width, muted or per-span coloured — [`draw_row`]'s `cell_hook`
/// stands in for.
pub(crate) fn draw_cell(
    surface: &mut dyn CellSurface,
    ctx: &RowPaintCtx<'_>,
    row: &DataRow,
    col_idx: usize,
    (col_x_raw, col_w): (i32, u16),
    y: u16,
    colors: RowColors,
) {
    let RowColors {
        fg: row_fg,
        bg: row_bg,
        highlighted,
    } = colors;
    let styled = match row.cells.get(col_idx) {
        Some(c) if !c.spans.is_empty() => c,
        _ => return,
    };
    let (inner_x0, inner_x1) = ctx.bounds();
    // A cell whose spans all share one `bg` tints its whole column width
    // (padding included, separator excluded); mixed `bg`s tint only their
    // own glyphs. A selected or hovered row keeps its own `row_bg`.
    let uniform_bg = (!highlighted)
        .then(|| styled.spans[0].bg)
        .flatten()
        .filter(|bg| styled.spans.iter().all(|s| s.bg == Some(*bg)));
    if let Some(bg) = uniform_bg {
        let fill_x1 = (col_x_raw + usable_width(ctx, col_idx, col_w) as i32).min(inner_x1);
        for cx in col_x_raw.max(inner_x0)..fill_x1 {
            surface.put_char(cx as u16, y, ' ', solid_style(row_fg, bg));
        }
    }
    // `style.text_transform` mapped over each span's own text, leaving
    // every span's colour untouched — the same per-span mapping the
    // pixel-backend cell painter applies.
    let styled = ctx.style.text_transform.apply_to_styled_text(styled);
    let styled = &*styled;
    let full_text: String = styled.spans.iter().map(|s| s.text.as_str()).collect();
    if full_text.is_empty() {
        return;
    }
    let table = ctx.table;

    let align = column_align(table, col_idx);
    let (pad, usable_w) = padded_usable(ctx, col_idx, col_w);

    // `displayed_len` is the run's cell width, which diverges from
    // `visible_chars` whenever a wide glyph is in play — so it, not the
    // char count, is what `align_offset` positions by.
    let (visible_chars, needs_ellipsis, displayed_len) =
        crate::text_util::fit_chars_to_cells(&full_text, usable_w);
    let start = pad + align_offset(align, displayed_len, usable_w) as i32;

    let is_muted = row.decoration == crate::types::Decoration::Muted;
    let mut chars_emitted = 0u16;
    let mut width_used = 0u16;
    'cell: for span in &styled.spans {
        let span_fg = if is_muted {
            ctx.theme.muted_fg
        } else {
            span.fg.unwrap_or(row_fg)
        };
        let span_bg = match span.bg {
            Some(bg) if !highlighted => bg,
            _ => row_bg,
        };
        for ch in span.text.chars() {
            if chars_emitted == visible_chars {
                if needs_ellipsis {
                    let cx = col_x_raw + start + width_used as i32;
                    if cx >= inner_x0 && cx < inner_x1 {
                        surface.put_char(cx as u16, y, '…', solid_style(span_fg, span_bg));
                    }
                }
                break 'cell;
            }
            let cx = col_x_raw + start + width_used as i32;
            if cx >= inner_x1 {
                break 'cell;
            }
            let w = crate::text_util::char_cell_width(ch);
            if cx >= inner_x0 {
                if w == 2 && cx + 1 < inner_x1 {
                    surface.put_wide(cx as u16, y, ch, solid_style(span_fg, span_bg));
                } else {
                    surface.put_char(cx as u16, y, ch, solid_style(span_fg, span_bg));
                }
            }
            width_used += w;
            chars_emitted += 1;
        }
    }
}

/// A body row's resolved colours: `highlighted` is set on a selected or
/// hovered row, whose `bg` then wins over any cell span's own `bg`.
#[derive(Clone, Copy)]
pub(crate) struct RowColors {
    pub fg: Color,
    pub bg: Color,
    pub highlighted: bool,
}

/// Selected/hovered/zebra-striped [`RowColors`] for body row
/// `abs_idx` — shared by [`draw_row`] and `tree_table`'s per-row tree-cell
/// hook (`draw_tree_table_row`) so both resolve the exact same colors
/// instead of each re-deriving this precedence.
///
/// Zebra stripe on the absolute row index (not the visible on-screen
/// position), so a given row's shading survives scrolling, the same
/// convention Finder/Explorer use. Selection and hover both take
/// priority over the stripe — it only shows through on an otherwise
/// plain row. A terminal quantised to `ColorDepth::Ansi16` rounds
/// `theme.row_alt_bg` back to the background's own nearest ANSI colour
/// (see `tui::color::quantize`), which is how a low-colour terminal
/// drops the stripe for free.
pub(crate) fn resolve_row_colors(
    ctx: &RowPaintCtx<'_>,
    abs_idx: usize,
    hovered_idx: Option<usize>,
    striped: bool,
) -> RowColors {
    let theme = ctx.theme;
    let is_selected = ctx.table.is_row_selected(abs_idx);
    let is_hovered = hovered_idx == Some(abs_idx) && !is_selected;
    let row_fg = theme.foreground;
    let row_bg = if is_selected {
        theme.selection_bg
    } else if is_hovered {
        theme.tab_bar_bg
    } else if striped && abs_idx % 2 == 1 {
        theme.row_alt_bg(theme.background)
    } else {
        theme.background
    };
    RowColors {
        fg: row_fg,
        bg: row_bg,
        highlighted: is_selected || is_hovered,
    }
}

/// Paint one body row: selection/hover/zebra-stripe background, every
/// column's cell (via `cell_hook` when present, else [`draw_cell`]),
/// then the column-divider separators.
pub(crate) fn draw_row(
    surface: &mut dyn CellSurface,
    y: u16,
    ctx: &RowPaintCtx<'_>,
    abs_idx: usize,
    hovered_idx: Option<usize>,
    striped: bool,
    mut cell_hook: Option<&mut CellPaintHook<'_>>,
) {
    let table = ctx.table;
    let row = &table.rows[abs_idx];
    let colors = resolve_row_colors(ctx, abs_idx, hovered_idx, striped);

    let (x0, x1) = ctx.bounds();
    let paint = |surface: &mut dyn CellSurface, col_idx: usize, col_x: i32, col_w: u16| {
        if let Some(hook) = cell_hook.as_mut() {
            let vx0 = col_x.max(x0);
            let vx1 = (col_x + col_w as i32).min(x1);
            let cell_rect = Rect::new(vx0 as u16, y, (vx1 - vx0).max(0) as u16, 1);
            if hook(surface, col_idx, cell_rect) {
                return;
            }
        }
        draw_cell(surface, ctx, row, col_idx, (col_x, col_w), y, colors);
    };
    draw_band(surface, ctx, y, (colors.fg, colors.bg), true, paint);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_data_table_inner(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    style: &Style,
    state: &DataTablePaintState,
    glyphs: Option<&DataTableGlyphs>,
    nerd_fonts_enabled: bool,
) -> DataTableLayout {
    let layout = cell_data_table_layout(area, table);
    draw_data_table_body(
        surface,
        area,
        table,
        theme,
        style,
        state,
        glyphs,
        nerd_fonts_enabled,
        layout,
        |surface, y, ctx, idx, hovered, striped| {
            draw_row(surface, y, ctx, idx, hovered, striped, None)
        },
    )
}

/// [`draw_data_table_inner`], with `editing`'s `(row, col)` cell painting
/// its edit buffer and caret — through
/// [`crate::primitives::cell_grid::paint_cells::paint_edit_cell`], the
/// same overlay [`crate::CellGrid::editing`] paints over its own cursor
/// cell — in place of its plain text. Every other row and column paints
/// exactly as [`draw_data_table_inner`] would.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_data_table_inner_editing(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    style: &Style,
    state: &DataTablePaintState,
    nerd_fonts_enabled: bool,
    editing: (usize, usize, &crate::primitives::cell_grid::CellEditState),
) -> DataTableLayout {
    let (edit_row, edit_col, edit) = editing;
    let layout = cell_data_table_layout(area, table);
    draw_data_table_body(
        surface,
        area,
        table,
        theme,
        style,
        state,
        None,
        nerd_fonts_enabled,
        layout,
        |surface, y, ctx, idx, hovered, striped| {
            if idx != edit_row {
                draw_row(surface, y, ctx, idx, hovered, striped, None);
                return;
            }
            let mut hook = |surface: &mut dyn CellSurface, col_idx: usize, _rect: Rect| -> bool {
                if col_idx != edit_col {
                    return false;
                }
                let Some(rc) = ctx.layout.columns.get(col_idx) else {
                    return false;
                };
                let Some((col_x, col_w)) = ctx.column(rc) else {
                    return false;
                };
                let (pad, usable) = padded_usable(ctx, col_idx, col_w);
                let cx = (col_x + pad).max(0) as u16;
                paint_edit_cell(
                    surface,
                    y,
                    cx,
                    usable,
                    &edit.text,
                    edit.placeholder.as_deref().unwrap_or(""),
                    edit.cursor,
                    edit.selection_anchor,
                    theme.foreground,
                    theme.muted_fg,
                    theme.selection_bg,
                );
                true
            };
            draw_row(surface, y, ctx, idx, hovered, striped, Some(&mut hook));
        },
    )
}

/// [`draw_data_table_inner`]'s header/body/scrollbar/footer skeleton,
/// generalised over how a body row paints: `body_row(surface, y, ctx, abs_idx,
/// hovered_idx, striped)` stands in for [`draw_row`]'s own default call,
/// so a `TreeTable` can paint column 0 as a tree cell while reusing
/// every other line of this function unchanged — header, scrollbars,
/// footer and the rest of the body row included. Takes `layout` already
/// resolved (rather than computing it from `table`) so a caller that also
/// needs the layout for its own purposes (a `TreeTable`'s chevron
/// bounds) never resolves it twice.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_data_table_body(
    surface: &mut dyn CellSurface,
    area: Rect,
    table: &DataTable,
    theme: &Theme,
    style: &Style,
    state: &DataTablePaintState,
    glyphs: Option<&DataTableGlyphs>,
    nerd_fonts_enabled: bool,
    layout: DataTableLayout,
    mut body_row: impl FnMut(&mut dyn CellSurface, u16, &RowPaintCtx<'_>, usize, Option<usize>, bool),
) -> DataTableLayout {
    if area.width == 0 || area.height == 0 {
        return layout;
    }

    let ctx = RowPaintCtx {
        table,
        layout: &layout,
        theme,
        style,
        area,
    };
    let (ox, oy) = (ctx.ox(), ctx.ox());
    let (inner_x0, inner_x1) = ctx.bounds();
    if table.bordered {
        draw_data_table_border(surface, area, theme);
    }
    let glyphs = glyphs.or(table.glyphs.as_ref());

    // ── Header row ────────────────────────────────────────────────────
    draw_header(surface, area.y + oy, &ctx, glyphs, nerd_fonts_enabled);

    // ── Body rows ─────────────────────────────────────────────────────
    // `scroll_px` wins over `scroll_offset` when set, quantised to a
    // whole row — TUI never reads the sub-row remainder, so the
    // `scroll_sub_px` [`stack_rows_from`] shifts the first row by is
    // always `0.0` here and every row lands on a whole cell.
    let scroll_offset = table.effective_scroll_offset(layout.row_height, state.scroll_px);
    let visible = layout
        .visible_rows
        .min(table.rows.len().saturating_sub(scroll_offset));
    let body_y = (area.y + oy + 1) as f32;
    let (hovered, striped) = (state.hovered_idx, state.striped || table.striped);
    for r in stack_rows_from(scroll_offset, 0.0, visible, 0.0, body_y, 0.0, |_| (1.0, ())) {
        body_row(surface, r.bounds.y as u16, &ctx, r.idx, hovered, striped);
    }

    // ── Scrollbar ──────────────────────────────────────────────────────
    let footer_h = layout.footer_height.round() as u16;
    if let Some(local) = layout.v_scrollbar_track {
        let sb_track = crate::event::Rect::new(
            area.x as f32 + local.x,
            area.y as f32 + local.y,
            local.width,
            local.height,
        );
        // `scroll_px: None`: `scroll_offset` is already quantised to a
        // whole row, and the thumb must not reintroduce a fractional part.
        let sb = crate::primitives::row_stack::vscrollbar_thumb(
            table.id,
            sb_track,
            scroll_offset,
            None,
            table.rows.len(),
            1.0,
            layout.visible_rows as f32,
        );
        crate::primitives::scrollbar::cell_paint::paint(
            &crate::primitives::scrollbar::ScrollbarLayout::resolve(&sb, sb.track),
            surface,
            theme,
            theme.background,
        );
    }

    // ── Horizontal scrollbar ─────────────────────────────────────────
    if layout.h_scrollbar_height > 0.0 && layout.content_width > 0.0 {
        let hsb_y = (area.y + area.height)
            .saturating_sub(oy + footer_h + layout.h_scrollbar_height.round() as u16);
        let visible_w = (area.width as f32 - 2.0 * ox as f32 - layout.scrollbar_width).max(1.0);
        let hsb_track = crate::event::Rect::new((area.x + ox) as f32, hsb_y as f32, visible_w, 1.0);
        let hsb = crate::primitives::scrollbar::Scrollbar::horizontal(
            table.id,
            hsb_track,
            table.h_scroll,
            layout.content_width,
            visible_w,
            1.0,
        );
        crate::primitives::scrollbar::cell_paint::paint(
            &crate::primitives::scrollbar::ScrollbarLayout::resolve(&hsb, hsb.track),
            surface,
            theme,
            theme.background,
        );
    }

    // ── Footer (pinned summary row) ────────────────────────────────────
    let Some(footer) = table.footer.as_ref().filter(|_| footer_h > 0) else {
        return layout;
    };
    // Content always sits on the viewport's bottom-most row; the divider
    // gets the row directly above it. Both rows are reserved via
    // `footer_height == row_height * 2.0` (see `DataTable::layout`), so
    // neither is ever painted over by a body row.
    let footer_y = (area.y + area.height).saturating_sub(1).saturating_sub(oy);
    let bg = theme.tab_bar_bg;
    let fg = theme.foreground;

    // Divider rule directly above the footer row, never on the top border.
    if footer_y > area.y + oy {
        let sep_fg = theme.separator;
        for x in ox..area.width.saturating_sub(ox) {
            surface.put_char(area.x + x, footer_y - 1, '─', solid_style(sep_fg, bg));
        }
    }

    let paint = |surface: &mut dyn CellSurface, col_idx: usize, col_x: i32, col_w: u16| {
        let Some(styled) = footer.cells.get(col_idx).filter(|c| !c.spans.is_empty()) else {
            return;
        };
        let chars: Vec<_> = styled
            .spans
            .iter()
            .flat_map(|span| {
                let span_fg = span.fg.unwrap_or(fg);
                span.text.chars().map(move |ch| (ch, span_fg))
            })
            .collect();
        let align = column_align(table, col_idx);
        let pad = ctx.table.padding_cells() as i32;
        let usable_w = col_w.saturating_sub(2 * ctx.table.padding_cells());
        let start = pad + align_offset(align, chars.len() as u16, usable_w) as i32;
        let (clip, chars) = ((inner_x0, inner_x1), chars.into_iter());
        draw_chars(surface, col_x + start, footer_y, clip, bg, true, chars);
    };
    draw_band(surface, &ctx, footer_y, (fg, bg), false, paint);

    layout
}

/// Paint a rounded `╭─╮ │ ╰─╯` frame around `area` in `border_fg` and fill
/// the interior with `(fg, bg)`, so a focus ring painted over the same
/// `area` only recolours the frame glyphs, never the content inside it.
fn draw_data_table_border(surface: &mut dyn CellSurface, area: Rect, theme: &Theme) {
    let border_fg = theme.border_fg;
    let fg = theme.foreground;
    let bg = theme.background;
    let (w, h) = (area.width, area.height);
    for row in 0..h {
        let (l, mid, r) = match row {
            0 => ('╭', '─', '╮'),
            _ if row + 1 == h => ('╰', '─', '╯'),
            _ => ('│', ' ', '│'),
        };
        for col in 0..w {
            let edge = col == 0 || col + 1 == w;
            let ch = match col {
                0 => l,
                c if c + 1 == w => r,
                _ => mid,
            };
            let cfg = if edge || mid == '─' { border_fg } else { fg };
            surface.put_char(area.x + col, area.y + row, ch, solid_style(cfg, bg));
        }
    }
}

/// Column `col_idx`'s alignment, `Left` when the column is missing.
fn column_align(table: &DataTable, col_idx: usize) -> ColumnAlign {
    table
        .columns
        .get(col_idx)
        .map_or(ColumnAlign::Left, |c| c.align)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::data_table::{
        Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DataTableHit, SortDirection,
    };
    use crate::tui::ratatui_color;
    use crate::types::{Decoration, StyledText, WidgetId};
    use ratatui::buffer::Buffer;

    /// Char-cell index of `needle`'s first occurrence in `line` — unlike
    /// `str::find`, which returns a *byte* offset and desyncs from the
    /// screen column as soon as a row contains a multi-byte glyph.
    fn find_char_pos(line: &str, needle: &str) -> Option<usize> {
        let chars: Vec<char> = line.chars().collect();
        let needle: Vec<char> = needle.chars().collect();
        if needle.is_empty() || chars.len() < needle.len() {
            return None;
        }
        chars
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
    }

    fn make_table() -> DataTable {
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("test"),
            columns: vec![
                Column {
                    detail: None,
                    title: "Name".into(),
                    width: ColumnWidth::Flex(2.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Status".into(),
                    width: ColumnWidth::Flex(1.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Age".into(),
                    width: ColumnWidth::FixedCells(5.0),
                    align: ColumnAlign::Right,
                },
            ],
            rows: vec![
                DataRow {
                    cells: vec![
                        StyledText::plain("pod-abc"),
                        StyledText::plain("Running"),
                        StyledText::plain("3d"),
                    ],
                    decoration: Decoration::Normal,
                },
                DataRow {
                    cells: vec![
                        StyledText::plain("pod-xyz"),
                        StyledText::plain("Pending"),
                        StyledText::plain("1h"),
                    ],
                    decoration: Decoration::Normal,
                },
            ],
            selected_idx: Some(0),
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: Some((0, SortDirection::Ascending)),
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    #[test]
    fn header_paints_column_titles() {
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Header row at y=0 should contain "Name" somewhere
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            header.contains("Name"),
            "header should contain 'Name', got: {header}"
        );
        assert!(
            header.contains("Status"),
            "header should contain 'Status', got: {header}"
        );
        assert!(
            header.contains("Age"),
            "header should contain 'Age', got: {header}"
        );
        assert!(
            header.contains("▲"),
            "sorted column should show ▲, got: {header}"
        );
    }

    /// A column's `detail` paints right after its `title`, space-separated,
    /// in the theme's `muted_fg` and never bold — unlike the title, which
    /// stays bold in the plain foreground.
    #[test]
    fn header_detail_paints_after_the_title_in_muted_non_bold() {
        use ratatui::style::Modifier;

        let mut table = make_table();
        table.columns[1].detail = Some("enum".to_string());
        let theme = Theme::default();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &theme,
            None,
        );

        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            header.contains("Status enum"),
            "header should show the title and its detail, space-separated: {header:?}"
        );

        let title_x = find_char_pos(&header, "Status").expect("title paints");
        let detail_x = find_char_pos(&header, "enum").expect("detail paints");

        assert!(
            buf[(title_x as u16, 0)].modifier.contains(Modifier::BOLD),
            "the title stays bold"
        );
        assert!(
            !buf[(detail_x as u16, 0)].modifier.contains(Modifier::BOLD),
            "the detail must not paint bold like the title"
        );
        assert_eq!(
            buf[(detail_x as u16, 0)].fg,
            ratatui_color(theme.muted_fg),
            "the detail must paint in the theme's muted foreground"
        );
        assert_ne!(
            buf[(title_x as u16, 0)].fg,
            buf[(detail_x as u16, 0)].fg,
            "the title and the detail must not share the same foreground"
        );
    }

    /// When a column is too narrow for both, `detail` is truncated (and,
    /// once there is no room left for any of it, dropped) before `title`
    /// ever loses a character.
    #[test]
    fn header_detail_shrinks_before_the_title_in_a_narrow_column() {
        let mut table = make_table();
        table.columns = vec![Column {
            detail: Some("INTEGER".to_string()),
            title: "id".to_string(),
            width: ColumnWidth::FixedCells(3.0),
            align: ColumnAlign::Left,
        }];
        table.rows = vec![];
        table.sort = None;
        let theme = Theme::default();
        // Exactly the declared column width (3 cells), so `DataTable::layout`'s
        // last-column fill (which would otherwise stretch this sole column
        // out to the viewport width) is a no-op.
        let area = Rect::new(0, 0, 3, 2);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &theme,
            None,
        );

        let header: String = (0..3)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            header.contains("id"),
            "the title must paint in full even once its detail has nowhere to go: {header:?}"
        );
        assert!(
            !header.contains("INTEGER"),
            "the detail must give way before the title loses a character: {header:?}"
        );
    }

    /// `cell_padding_x` shifts both the header title and a left-aligned
    /// body cell right by exactly that many terminal cells, without
    /// moving where the next column's separator/content starts.
    #[test]
    fn cell_padding_x_shifts_header_and_body_text_right_by_whole_cells() {
        let area = Rect::new(0, 0, 40, 10);

        let unpadded = make_table();
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &unpadded,
            &Theme::default(),
            None,
        );
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let name_at = header.find("Name").expect("unpadded header has Name");
        let row: String = (0..40)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let pod_at = row.find("pod-abc").expect("unpadded row has pod-abc");

        let mut padded = make_table();
        padded.cell_padding_x = Some(2.0);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &padded,
            &Theme::default(),
            None,
        );
        let padded_header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert_eq!(
            padded_header.find("Name"),
            Some(name_at + 2),
            "a 2-cell padding shifts the header title right by 2 cells: {padded_header}"
        );
        let padded_row: String = (0..40)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert_eq!(
            padded_row.find("pod-abc"),
            Some(pod_at + 2),
            "a 2-cell padding shifts a body cell right by 2 cells: {padded_row}"
        );
    }

    /// An app-supplied [`DataTableGlyphs`] override replaces the
    /// sort-direction indicator appended to the sorted column's header;
    /// with no override, [`paint_with_glyphs`] (what
    /// [`paint_hovered`] always calls) appends the same `▲`/`▼` as
    /// today's default.
    #[test]
    fn data_table_glyphs_override_swaps_sort_arrow_default_keeps_arrow() {
        let area = Rect::new(0, 0, 40, 10);

        // Default (no override): ascending sort shows '▲'.
        let table = make_table();
        let mut buf = Buffer::empty(area);
        paint_with_glyphs(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
            None,
            false,
        );
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            header.contains('▲'),
            "expected default '▲' sort glyph, got: {header}"
        );

        // Override: the app's own ascending glyph replaces '▲', and '▲'
        // no longer appears in the header.
        let glyphs = DataTableGlyphs::new().with_sort_ascending_glyph("^");
        let mut buf = Buffer::empty(area);
        paint_with_glyphs(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
            Some(&glyphs),
            false,
        );
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            !header.contains('▲'),
            "default '▲' sort glyph leaked through override, got: {header}"
        );
        assert!(
            header.contains('^'),
            "expected overridden '^' sort glyph, got: {header}"
        );

        // Descending sort with no override still shows the default '▼'.
        let mut desc_table = make_table();
        desc_table.sort = Some((0, SortDirection::Descending));
        let mut buf = Buffer::empty(area);
        paint_with_glyphs(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &desc_table,
            &Theme::default(),
            None,
            None,
            false,
        );
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            header.contains('▼'),
            "expected default '▼' sort glyph, got: {header}"
        );

        // Override: the app's own descending glyph replaces '▼', and '▼'
        // no longer appears in the header.
        let desc_glyphs = DataTableGlyphs::new().with_sort_descending_glyph("v");
        let mut buf = Buffer::empty(area);
        paint_with_glyphs(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &desc_table,
            &Theme::default(),
            None,
            Some(&desc_glyphs),
            false,
        );
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            !header.contains('▼'),
            "default '▼' sort glyph leaked through override, got: {header}"
        );
        assert!(
            header.contains('v'),
            "expected overridden 'v' sort glyph, got: {header}"
        );
    }

    #[test]
    fn body_paints_row_content() {
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Row 0 at y=1 should contain "pod-abc"
        let row0: String = (0..40)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            row0.contains("pod-abc"),
            "row 0 should contain 'pod-abc', got: {row0}"
        );
        assert!(
            row0.contains("Running"),
            "row 0 should contain 'Running', got: {row0}"
        );
    }

    #[test]
    fn body_rows_draw_column_separator_at_same_x_as_header() {
        // Column separator is drawn in body rows at the same position as
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let find_seps =
            |y: u16| -> Vec<u16> { (0..40).filter(|&x| buf[(x, y)].symbol() == "│").collect() };

        let header_seps = find_seps(0);
        assert_eq!(
            header_seps.len(),
            table.columns.len() - 1,
            "header should have one separator per internal column boundary, got {header_seps:?}"
        );

        // `make_table()` has 2 rows, painted at y=1 and y=2.
        for row_y in [1u16, 2u16] {
            let body_seps = find_seps(row_y);
            assert_eq!(
                body_seps, header_seps,
                "body row {row_y} separators should sit at the same x as the header's"
            );
        }
    }

    /// Twelve equal flex columns in 140 cells each resolve to a fractional
    /// 11.67-cell width. Every pair of adjacent columns still gets its own
    /// separator, in the header and in a body row whose cells all overflow
    /// (so no separator can survive by sitting over blank padding).
    #[test]
    fn fractional_column_widths_keep_every_separator() {
        let n = 12;
        let mut table = make_table();
        table.sort = None;
        table.columns = (0..n)
            .map(|i| Column {
                detail: None,
                title: format!("column_{i}"),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            })
            .collect();
        table.rows = vec![DataRow {
            cells: (0..n)
                .map(|i| StyledText::plain(format!("{i}").repeat(30)))
                .collect(),
            decoration: Decoration::Normal,
        }];
        table.selected_idx = None;
        let width = 140u16;
        let area = Rect::new(0, 0, width, 5);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );
        assert!(
            layout.columns.iter().any(|c| c.width.fract() != 0.0),
            "fixture must resolve fractional column widths: {:?}",
            layout.columns
        );

        for y in [0u16, 1] {
            let line: String = (0..width)
                .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect();
            let seps = line.chars().filter(|&c| c == '│').count();
            assert_eq!(
                seps,
                n - 1,
                "row {y} must paint a separator between every adjacent column pair: {line:?}"
            );
        }
    }

    #[test]
    fn body_cell_exactly_filling_column_still_gets_a_separator() {
        // Acceptance: a cell whose text exactly fills its column must
        // still be separated from its neighbour — no zero-gap abutment.
        let mut table = make_table();
        // Column 0 ("Name") is Flex(2.0) of a 40-wide, 3-Flex-weight-unit
        // area minus the 5-wide fixed "Age" column: (40-5)*2/3 ≈ 23.33 →
        // resolves to 23 cells wide, of which 22 are usable (one cell is
        // reserved for the separator, same as the header). Fill exactly
        // that usable width.
        table.rows[0].cells[0] = StyledText::plain("x".repeat(22));
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let sep_x = (layout.columns[0].x.round() as i32 + layout.columns[0].width.round() as i32
            - 1) as u16;
        let ch = buf[(sep_x, 1)].symbol().to_string();
        assert_eq!(
            ch, "│",
            "an exactly-filling cell must not paint over the separator column"
        );
    }

    #[test]
    fn body_cell_wider_than_column_is_clipped_and_does_not_bleed_into_neighbour() {
        // An over-long column cell is clipped to its own boundary, not to
        let table = DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("clip-test"),
            columns: vec![
                Column {
                    detail: None,
                    title: "A".into(),
                    width: ColumnWidth::Flex(1.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "B".into(),
                    width: ColumnWidth::Flex(1.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "C".into(),
                    width: ColumnWidth::Flex(1.0),
                    align: ColumnAlign::Left,
                },
            ],
            rows: vec![DataRow {
                cells: vec![
                    StyledText::plain("A"),
                    StyledText::plain("this-value-is-far-wider-than-its-resolved-column-share"),
                    StyledText::plain("C"),
                ],
                decoration: Decoration::Normal,
            }],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        };
        let area = Rect::new(0, 0, 30, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let row: Vec<char> = (0..30)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let row_str: String = row.iter().collect();

        let c_col = &layout.columns[2];
        let c_start = c_col.x.round() as usize;

        // Column C's own value paints intact at its own column start...
        assert_eq!(row[c_start], 'C', "row: {row_str:?}");
        // ...and every other cell inside C's column is untouched
        // background, never a stray character bled over from B.
        for (x, &ch) in row.iter().enumerate().skip(c_start + 1) {
            assert_eq!(
                ch, ' ',
                "cell at x={x} inside column C should be blank, not corrupted by B's overflow \
                 (row: {row_str:?})"
            );
        }

        // The overflowing B cell shows an ellipsis rather than a hard cut.
        let b_col = &layout.columns[1];
        let b_range = (b_col.x.round() as usize)..c_start;
        assert!(
            b_range.clone().any(|x| row[x] == '…'),
            "over-long body cell should end in an ellipsis, not a hard cut: {row_str:?}"
        );
    }

    #[test]
    fn body_cell_with_wide_glyphs_truncates_by_display_width_not_char_count() {
        // A 6-column-wide cell holding 6 CJK chars (12 display columns)
        // must truncate to fit the column's *display* width, not its char
        // count — a char-count budget would paint all 6 chars (12 cells)
        // across the neighbour column with no ellipsis at all.
        let table = DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("wide-glyph-test"),
            columns: vec![
                Column {
                    detail: None,
                    title: "A".into(),
                    width: ColumnWidth::FixedCells(6.0),
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "B".into(),
                    width: ColumnWidth::FixedCells(4.0),
                    align: ColumnAlign::Left,
                },
            ],
            rows: vec![DataRow {
                cells: vec![StyledText::plain("日本語日本語"), StyledText::plain("tail")],
                decoration: Decoration::Normal,
            }],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        };
        let area = Rect::new(0, 0, 10, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let row: Vec<char> = (0..10)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let row_str: String = row.iter().collect();

        let b_col = &layout.columns[1];
        let b_start = b_col.x.round() as usize;
        assert!(b_start > 0, "column B must not start at x=0: {row_str:?}");

        // Column A's cell (reserving one cell for the separator) never
        // overflows into column B's start — only an ellipsis (or blank
        // padding) appears in the cell right before B, never a CJK glyph
        // that would occupy two columns and collide with its neighbour.
        assert_ne!(
            row[b_start - 1],
            '語',
            "a wide glyph must not be painted into the separator cell: {row_str:?}"
        );
        assert!(
            (0..b_start).any(|x| row[x] == '…'),
            "over-wide CJK cell should end in an ellipsis: {row_str:?}"
        );
        // Column B's own content paints intact, undisturbed by A's overflow.
        assert_eq!(row[b_start], 't', "row: {row_str:?}");

        // The three assertions above hold under a char-count budget too
        // (it also stops at the separator and also ends in '…' at this
        // column width), so they alone don't pin the display-width fix.
        // What distinguishes the two: a char-count budget treats each of
        // the 2-cell-wide glyphs as 1 cell and packs four of them — 日,
        // 本, 語, 日 — into columns 0..4 before the ellipsis, so column 2
        // holds '語'. A display-width budget fits only two whole glyphs
        // (日, 本 — 4 cells) before the ellipsis, leaving each glyph's
        // second cell as the wide-char continuation marker that
        // `put_wide` writes, so column 2 holds '本' and column 1 is
        // the empty continuation of column 0's glyph.
        assert_eq!(
            row[2], '本',
            "a display-width budget fits only 2 whole glyphs before the ellipsis, \
             not 4 char-counted ones: {row_str:?}"
        );
        assert_eq!(
            buf[(1, 1)].symbol(),
            "",
            "column 1 must be the wide-char continuation cell of column 0's glyph, \
             not a second glyph painted one-char-per-cell"
        );
    }

    #[test]
    fn paint_click_round_trip_header() {
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Find "Status" in the header row
        let header: String = (0..40)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let status_pos = header.find("Status").expect("Status should be in header");
        // Click in the middle of "Status" (not at the left edge where the
        // divider grab zone would match).
        let hit = layout.hit_test(status_pos as f32 + 3.0, 0.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Header { col: 1 });
    }

    /// LESSONS.md non-zero-origin regression guard:
    /// `layout_primitive` never reads `area.x`/`area.y` (see its doc
    /// comment) — it, and therefore `hit_test`, is table-**local**, unlike
    /// most of this batch's other layout fns which bake the origin in.
    /// Painting still happens at the absolute `area.x`/`area.y` (mirrors
    /// `tui/activity_bar.rs`'s relative-hit-regions / absolute-paint split),
    /// so this scans the buffer at the shifted absolute position but keeps
    /// the resulting index — and the `hit_test` call — table-local.
    #[test]
    fn paint_click_round_trip_header_at_nonzero_origin() {
        let table = make_table();
        let area = Rect::new(7, 13, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let header: String = (area.x..area.x + 40)
            .map(|x| buf[(x, area.y)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let status_pos = header.find("Status").expect("Status should be in header");
        let hit = layout.hit_test(status_pos as f32 + 3.0, 0.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Header { col: 1 });
    }

    #[test]
    fn paint_click_round_trip_row() {
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Find "pod-xyz" in row 1 (y=2)
        let row1: String = (0..40)
            .map(|x| buf[(x, 2)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let pod_pos = row1.find("pod-xyz").expect("pod-xyz should be in row 1");
        let hit = layout.hit_test(pod_pos as f32, 2.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Row { idx: 1 });
    }

    /// Non-zero-origin sibling of `paint_click_round_trip_row` — see
    /// `paint_click_round_trip_header_at_nonzero_origin`.
    #[test]
    fn paint_click_round_trip_row_at_nonzero_origin() {
        let table = make_table();
        let area = Rect::new(7, 13, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Row 1 paints on the *absolute* screen row `area.y + 2`.
        let row1: String = (area.x..area.x + 40)
            .map(|x| buf[(x, area.y + 2)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let pod_pos = row1.find("pod-xyz").expect("pod-xyz should be in row 1");
        let hit = layout.hit_test(pod_pos as f32, 2.5, 0, table.rows.len());
        assert_eq!(hit, DataTableHit::Row { idx: 1 });
    }

    /// Direct "bounds do not move" guard, mirroring
    /// `tui/activity_bar.rs`'s `hit_regions_do_not_move_when_the_bar_does`:
    /// the resolved column bounds must be byte-for-byte identical no matter
    /// where `area` sits on screen, since `layout_primitive` is table-local
    /// by construction.
    #[test]
    fn column_bounds_do_not_move_when_the_table_does() {
        let table = make_table();
        let cols_at = |origin_x: u16, origin_y: u16| {
            let area = Rect::new(origin_x, origin_y, 40, 10);
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );
            layout
                .columns
                .iter()
                .map(|c| (c.x, c.width))
                .collect::<Vec<_>>()
        };

        let at_zero = cols_at(0, 0);
        assert!(!at_zero.is_empty(), "sanity: some columns were resolved");
        assert_eq!(
            cols_at(7, 13),
            at_zero,
            "column bounds must be table-local, independent of area.x/area.y"
        );
    }

    /// A table with many more rows than fit the viewport, for footer
    /// pinning + scroll tests.
    fn make_scrolling_table(nrows: usize) -> DataTable {
        let mut table = make_table();
        table.rows = (0..nrows)
            .map(|r| DataRow {
                cells: vec![
                    StyledText::plain(format!("pod-{r}")),
                    StyledText::plain("Running"),
                    StyledText::plain(format!("{r}d")),
                ],
                decoration: Decoration::Normal,
            })
            .collect();
        table
    }

    #[test]
    fn footer_row_renders_pinned_regardless_of_scroll_offset() {
        let mut table = make_scrolling_table(50);
        table.footer = Some(DataRow {
            cells: vec![
                StyledText::plain("TOTAL"),
                StyledText::plain(""),
                StyledText::plain("50d"),
            ],
            decoration: Decoration::Normal,
        });
        let area = Rect::new(0, 0, 40, 10);

        for scroll_offset in [0, 5, 30] {
            table.scroll_offset = scroll_offset;
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );
            assert!(layout.footer_height > 0.0);

            // Footer text is always painted on the last row of the
            // viewport, no matter how far the body has scrolled.
            let last_row: String = (0..40)
                .map(|x| {
                    buf[(x, area.height - 1)]
                        .symbol()
                        .chars()
                        .next()
                        .unwrap_or(' ')
                })
                .collect();
            assert!(
                last_row.contains("TOTAL"),
                "footer should stay pinned at scroll_offset={scroll_offset}, got: {last_row}"
            );
        }
    }

    /// `state.striped: true` tints every other non-selected body row
    /// with `theme.row_alt_bg(theme.background)`; the selected row keeps
    /// `theme.selection_bg` regardless of its parity, and `striped:
    /// false` (the default) paints every row with the plain background.
    #[test]
    fn striped_tints_alternate_rows_selection_wins_over_stripe() {
        let mut table = make_scrolling_table(6);
        table.selected_idx = Some(1); // odd row — would be striped if not selected
        let area = Rect::new(0, 0, 40, 10);
        let theme = Theme::default();

        let mut unstriped = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut unstriped),
            area,
            &table,
            &theme,
            None,
        );

        let mut striped_buf = Buffer::empty(area);
        let state = DataTablePaintState::default().with_striped(true);
        paint_with_state(
            &mut crate::tui::BufferCellSurface::new(&mut striped_buf),
            area,
            &table,
            &theme,
            &state,
        );

        let body_bg = ratatui_color(theme.background);
        let alt_bg = ratatui_color(theme.row_alt_bg(theme.background));
        let sel_bg = ratatui_color(theme.selection_bg);
        assert_ne!(
            alt_bg, body_bg,
            "fixture theme must make the stripe visible"
        );

        // Row 0 (even, not selected): plain background without striping,
        // tinted with it.
        assert_eq!(unstriped[(0, 1)].bg, body_bg);
        assert_eq!(striped_buf[(0, 1)].bg, body_bg);

        // Row 1 (odd, selected): selection colour either way — the
        // stripe never overrides the selected row.
        assert_eq!(unstriped[(0, 2)].bg, sel_bg);
        assert_eq!(striped_buf[(0, 2)].bg, sel_bg);

        // Row 2 (even, not selected): unaffected by striping.
        assert_eq!(striped_buf[(0, 3)].bg, body_bg);

        // Row 3 (odd, not selected): only tinted when striped.
        assert_eq!(unstriped[(0, 4)].bg, body_bg);
        assert_eq!(striped_buf[(0, 4)].bg, alt_bg);
    }

    /// A row whose cells all carry `bg: Some(c)` paints `c` across every
    /// column's full width (padding included) while the `│` separators
    /// keep the row's own background; the selected row paints the
    /// selection colour instead of `c`.
    #[test]
    fn tui_uniform_span_bg_fills_each_column_selection_wins() {
        use crate::types::{Color, StyledSpan};
        let tint = Color::rgb(0x20, 0x80, 0x20);
        let mut table = make_table();
        table.cell_padding_x = Some(1.0);
        for row in &mut table.rows {
            for cell in &mut row.cells {
                for span in &mut cell.spans {
                    span.bg = Some(tint);
                }
            }
        }
        let area = Rect::new(0, 0, 40, 10);
        let theme = Theme::default();
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &theme,
            None,
        );
        let tint_bg = ratatui_color(tint);
        let body_bg = ratatui_color(theme.background);
        let sel_bg = ratatui_color(theme.selection_bg);

        // Row 1 (unselected, y = 2): tinted everywhere but the separators.
        let mut separators = 0;
        for x in 0..area.width {
            let cell = &buf[(x, 2)];
            if cell.symbol() == "│" {
                separators += 1;
                assert_eq!(cell.bg, body_bg, "separator at x={x} must keep row bg");
            } else {
                assert_eq!(cell.bg, tint_bg, "x={x} must carry the span bg");
            }
        }
        assert_eq!(separators, 2, "both column separators must still paint");

        // Row 0 (selected, y = 1): selection wins over the span bg.
        for x in 0..area.width {
            assert_eq!(buf[(x, 1)].bg, sel_bg, "selected row x={x}");
        }

        // Mixed `bg`s: only each span's own glyphs are tinted.
        let mut table = make_table();
        table.selected_idx = None;
        table.rows[1].cells[0] = StyledText {
            spans: vec![
                StyledSpan {
                    bg: Some(tint),
                    ..StyledSpan::plain("ab")
                },
                StyledSpan::plain("cd"),
            ],
        };
        let mut buf = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &theme,
            None,
        );
        let line: String = (0..area.width).map(|x| buf[(x, 2)].symbol()).collect();
        let a = find_char_pos(&line, "abcd").expect("mixed cell text painted") as u16;
        assert_eq!(buf[(a, 2)].bg, tint_bg);
        assert_eq!(buf[(a + 1, 2)].bg, tint_bg);
        assert_eq!(buf[(a + 2, 2)].bg, body_bg);
        assert_eq!(buf[(a + 4, 2)].bg, body_bg, "padding past the text stays");
    }

    /// `theme.row_alt_bg`'s tint is faint enough that a terminal
    /// quantised to [`crate::backend::ColorDepth::Ansi16`] rounds it
    /// back to the same ANSI colour as the plain background, so the
    /// stripe disappears on a low-colour terminal instead of being
    /// substituted with something misleading.
    #[test]
    fn striped_row_colour_drops_on_ansi16_terminals() {
        use crate::backend::ColorDepth;
        use crate::tui::color::quantize;

        let theme = Theme::default();
        let body_bg = ratatui_color(theme.background);
        let alt_bg = ratatui_color(theme.row_alt_bg(theme.background));
        assert_ne!(
            alt_bg, body_bg,
            "fixture theme must make the stripe visible at full colour depth"
        );
        assert_eq!(
            quantize(alt_bg, ColorDepth::Ansi16),
            quantize(body_bg, ColorDepth::Ansi16),
            "an Ansi16 terminal must quantise the stripe back to the row's \
             own background, dropping it rather than showing a wrong colour"
        );
    }

    /// `scroll_px` wins over `scroll_offset`, but on
    /// TUI's cell grid (`row_height == 1.0`) it quantises to the same
    /// whole row a GUI backend's sub-row remainder would float between
    /// — the "TUI quantises scroll_px to whole rows" half of the
    /// issue's acceptance criterion.
    #[test]
    fn scroll_px_quantises_to_a_whole_row_on_tui() {
        let table = make_scrolling_table(50);
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let state = DataTablePaintState::default().with_scroll_px(Some(10.7)); // 10.7 cells deep → row 10, floored
        paint_with_state(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            &state,
        );

        let first_body_row: String = (0..40)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            first_body_row.contains("pod-10"),
            "scroll_px=10.7 should quantise to row 10 at the top of the body, got: {first_body_row}"
        );

        // A whole-row scroll_offset of 10 paints byte-for-byte the same
        // first body row — scroll_px degrades to the pre-existing
        // row-quantised behaviour, it does not add a new visual.
        let mut via_offset = make_scrolling_table(50);
        via_offset.scroll_offset = 10;
        let mut buf2 = Buffer::empty(area);
        paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf2),
            area,
            &via_offset,
            &Theme::default(),
            None,
        );
        let first_body_row_via_offset: String = (0..40)
            .map(|x| buf2[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert_eq!(first_body_row, first_body_row_via_offset);
    }

    #[test]
    fn footer_cell_aligns_under_its_column() {
        // Right-aligned "Age" column → its footer total should sit at
        // the same right edge as a normal right-aligned body cell.
        let mut table = make_table();
        table.footer = Some(DataRow {
            cells: vec![
                StyledText::plain(""),
                StyledText::plain(""),
                StyledText::plain("4d"),
            ],
            decoration: Decoration::Normal,
        });
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );
        let footer_y = area.height - 1;

        let footer_line: String = (0..40)
            .map(|x| buf[(x, footer_y)].symbol().chars().next().unwrap_or(' '))
            .collect();
        let body_line: String = (0..40)
            .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
            .collect();
        // Char-cell position, not byte offset: `str::find` returns a byte
        // index, and body rows now paint a `'│'` separator which is 3 bytes
        // but exactly 1 cell — a byte-offset comparison would fail even
        // though the two cells line up.
        let footer_pos = find_char_pos(&footer_line, "4d").expect("footer total painted");
        let body_pos = find_char_pos(&body_line, "3d").expect("body cell painted");
        assert_eq!(
            footer_pos, body_pos,
            "footer's Age total should align at the same x as a body row's Age cell"
        );

        // And it should land inside the Age column's resolved bounds.
        let age_col = &layout.columns[2];
        assert!(footer_pos as f32 >= age_col.x && (footer_pos as f32) < age_col.x + age_col.width);
    }

    #[test]
    fn footer_click_is_footer_hit_not_row() {
        let mut table = make_scrolling_table(50);
        table.footer = Some(DataRow {
            cells: vec![StyledText::plain("TOTAL")],
            decoration: Decoration::Normal,
        });
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        let hit = layout.hit_test(
            2.0,
            (area.height - 1) as f32 + 0.5,
            table.scroll_offset,
            table.rows.len(),
        );
        assert_eq!(hit, DataTableHit::Footer);
    }

    #[test]
    fn none_footer_body_unaffected() {
        // With `footer: None`, the last paintable row is still a body row,
        // not blank footer space.
        let table = make_scrolling_table(3);
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );
        assert_eq!(layout.footer_height, 0.0);
        let row2: String = (0..40)
            .map(|x| buf[(x, 3)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            row2.contains("pod-2"),
            "row 2 should paint normally, got: {row2}"
        );
    }

    /// A table laid out wider than its viewport, so `h_scroll` is
    /// genuinely drivable: 4 × `Fixed(12.0)` columns (48 content cells)
    /// inside a 24-cell viewport.
    fn make_h_scrolling_table() -> DataTable {
        let titles = ["Alpha", "Bravo", "Charlie", "Delta"];
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("hscroll"),
            columns: titles
                .iter()
                .map(|t| Column {
                    detail: None,
                    title: (*t).into(),
                    width: ColumnWidth::FixedCells(12.0),
                    align: ColumnAlign::Left,
                })
                .collect(),
            rows: vec![DataRow {
                cells: vec![
                    StyledText::plain("a-one"),
                    StyledText::plain("b-two"),
                    StyledText::plain("c-three"),
                    StyledText::plain("d-four"),
                ],
                decoration: Decoration::Normal,
            }],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: Some(48.0),
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    /// Whatever header title the rasteriser paints at a given screen cell,
    /// hit-testing that cell must name the same column — at every scroll
    /// offset, including one large enough to push the first column fully
    /// off-screen.
    #[test]
    fn h_scrolled_header_click_resolves_to_the_painted_column() {
        let area = Rect::new(0, 0, 24, 6);
        // 0 → nothing scrolled; 14 → "Alpha" partially off; 30 → "Alpha"
        // and "Bravo" both fully off-screen.
        for h_scroll in [0.0_f32, 6.0, 14.0, 30.0] {
            let mut table = make_h_scrolling_table();
            table.h_scroll = h_scroll;
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );

            let header: String = (0..area.width)
                .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
                .collect();

            let mut checked = 0;
            for (col_idx, col) in table.columns.iter().enumerate() {
                let Some(pos) = find_char_pos(&header, &col.title) else {
                    continue; // title scrolled off (or clipped) — nothing to click
                };
                checked += 1;
                // Click the last painted char of the title: still inside
                // the column, and for a fully-visible title far enough
                // from the left edge that the previous column's divider
                // grab zone can't claim it.
                let x = pos + col.title.chars().count() - 1;
                assert_eq!(
                    layout.hit_test(x as f32 + 0.5, 0.5, 0, table.rows.len()),
                    DataTableHit::Header { col: col_idx },
                    "h_scroll={h_scroll}: cell {x} paints '{}' but hit-tests elsewhere\n\
                     header: {header:?}",
                    col.title
                );
            }
            assert!(
                checked > 0,
                "h_scroll={h_scroll} painted no fully-visible header title — the assertion \
                 loop above would be vacuous\nheader: {header:?}"
            );
        }
    }

    #[test]
    fn h_scrolled_body_cell_click_resolves_to_the_painted_column() {
        let area = Rect::new(0, 0, 24, 6);
        for h_scroll in [0.0_f32, 6.0, 14.0, 30.0] {
            let mut table = make_h_scrolling_table();
            table.h_scroll = h_scroll;
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );

            let row: String = (0..area.width)
                .map(|x| buf[(x, 1)].symbol().chars().next().unwrap_or(' '))
                .collect();

            let mut checked = 0;
            for (col_idx, cell) in table.rows[0].cells.iter().enumerate() {
                let text: String = cell.spans.iter().map(|s| s.text.as_str()).collect();
                let Some(pos) = find_char_pos(&row, &text) else {
                    continue;
                };
                checked += 1;
                // The body band still routes to a row...
                assert_eq!(
                    layout.hit_test(pos as f32 + 0.5, 1.5, 0, table.rows.len()),
                    DataTableHit::Row { idx: 0 },
                    "h_scroll={h_scroll}: body click should stay row 0"
                );
                // ...and `column_hit` names the cell painted there.
                assert_eq!(
                    layout.column_hit(pos as f32 + 0.5),
                    Some(col_idx),
                    "h_scroll={h_scroll}: cell {pos} paints '{text}' but column_hit disagrees\n\
                     row: {row:?}"
                );
            }
            assert!(
                checked > 0,
                "h_scroll={h_scroll} painted no fully-visible body cell — the assertion loop \
                 above would be vacuous\nrow: {row:?}"
            );
        }
    }

    // TUI pointer input is a raw integer cell index (`Point::new(event.column as f32,
    // event.row as f32)`), not cell-centre coordinates. Painting rounds fractional
    // `h_scroll` values; these tests use raw integer `x` at deliberately fractional
    // `h_scroll` values whose fractional part is `>= 0.5` to verify the layout stays
    // consistent across rounding.

    /// 4 × `Fixed(30.0)` columns (content boundaries 0/30/60/90/120) inside a
    /// 60-wide viewport.
    fn make_wide_hscroll_table() -> DataTable {
        let titles = ["Alpha", "Bravo", "Charlie", "Delta"];
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("wide-hscroll"),
            columns: titles
                .iter()
                .map(|t| Column {
                    detail: None,
                    title: (*t).into(),
                    width: ColumnWidth::FixedCells(30.0),
                    align: ColumnAlign::Left,
                })
                .collect(),
            rows: vec![DataRow {
                cells: vec![
                    StyledText::plain("a-one"),
                    StyledText::plain("b-two"),
                    StyledText::plain("c-three"),
                    StyledText::plain("d-four"),
                ],
                decoration: Decoration::Normal,
            }],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: false,
            min_total_width: Some(120.0),
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    #[test]
    fn raw_integer_click_at_fractional_h_scroll_hits_the_painted_column() {
        // At h_scroll = 15.6, h_off = round(15.6) = 16. The renderer paints column c1
        // (content [30,60)) at screen [14,44). A real click at integer screen x=14 is
        // squarely on c1 as painted, and `column_hit` (the divider-agnostic
        // "which column is painted here" query) resolves it correctly.
        let area = Rect::new(0, 0, 60, 3);
        let mut table = make_wide_hscroll_table();
        table.h_scroll = 15.6;
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        assert_eq!(
            layout.h_scroll, 16.0,
            "TUI layout must carry the rounded offset"
        );

        // Raw integer coordinate (no `+ 0.5`), exactly as `tui::events`
        // constructs a real pointer position.
        assert_eq!(
            layout.column_hit(14.0),
            Some(1),
            "integer click x=14 sits on c1's painted left edge at h_scroll=15.6"
        );

        // Adding the *un-rounded* 15.6 back would put this at content
        // x=29.6, inside c0's [0,30) — never c1's.
        assert_ne!(layout.column_hit(14.0), Some(0));

        // The header branch of `hit_test` sits at the exact same screen
        // x and agrees with `column_hit`: content x=30 is c1's own first
        // cell, one past the single cell the c0/c1 divider's grab zone
        // claims on a cell-granular backend (`content x` in `[29, 30)`,
        // screen x=13), so it resolves to c1's header — never c0's, and
        // never a divider grab that would swallow the click instead of
        // naming a column at all.
        assert_eq!(
            layout.hit_test(14.0, 0.0, 0, table.rows.len()),
            DataTableHit::Header { col: 1 },
        );
        assert_ne!(
            layout.hit_test(14.0, 0.0, 0, table.rows.len()),
            DataTableHit::Header { col: 0 },
        );
    }

    #[test]
    fn raw_integer_body_click_at_fractional_h_scroll_hits_the_painted_column() {
        // Same geometry, but a body-row click — the "cell hit" half of
        // the same repro.
        let area = Rect::new(0, 0, 60, 3);
        let mut table = make_wide_hscroll_table();
        table.h_scroll = 15.6;
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        assert_eq!(
            layout.hit_test(14.0, 1.0, 0, table.rows.len()),
            DataTableHit::Row { idx: 0 },
            "row resolution is unaffected by h_scroll rounding"
        );
        assert_eq!(layout.column_hit(14.0), Some(1));
    }

    #[test]
    fn raw_integer_header_click_at_fractional_h_scroll_resolves_to_the_painted_column() {
        // Whatever an integer pointer `x` resolves to at a fractional
        // `h_scroll`, a `Header { col }` result must name the column the
        // renderer actually paints there — never a neighbour.
        let area = Rect::new(0, 0, 60, 3);
        for h_scroll in [15.6_f32, 45.7, 75.9] {
            let mut table = make_wide_hscroll_table();
            table.h_scroll = h_scroll;
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );
            let h_off = h_scroll.round();

            for x in 0..60u16 {
                let hit = layout.hit_test(x as f32, 0.0, 0, table.rows.len());
                if let DataTableHit::Header { col } = hit {
                    // The column this integer x resolves to must be the
                    // column actually painted there — content x is
                    // `x + h_off` (the rounded offset baked into
                    // `layout.h_scroll`).
                    let content_x = x as f32 + h_off;
                    let painted = layout.columns.iter().position(|rc| {
                        content_x >= rc.x.round() && content_x < (rc.x + rc.width).round()
                    });
                    assert_eq!(
                        painted,
                        Some(col),
                        "h_scroll={h_scroll}: integer x={x} resolved to Header{{col: {col}}} \
                         but the renderer paints column {painted:?} there"
                    );
                }
            }
        }
    }

    #[test]
    fn h_scrolled_header_divider_click_resolves_to_the_painted_separator() {
        let area = Rect::new(0, 0, 24, 6);
        for h_scroll in [0.0_f32, 6.0, 14.0, 30.0] {
            let mut table = make_h_scrolling_table();
            table.h_scroll = h_scroll;
            let mut buf = Buffer::empty(area);
            let layout = paint_hovered(
                &mut crate::tui::BufferCellSurface::new(&mut buf),
                area,
                &table,
                &Theme::default(),
                None,
            );

            // The rasteriser paints '│' on the right edge cell of every
            // column but the last, i.e. one cell *before* the boundary
            // `hit_test` measures the grab zone from.
            let painted_seps: Vec<u16> = (0..area.width)
                .filter(|&x| buf[(x, 0)].symbol() == "│")
                .collect();
            assert!(
                !painted_seps.is_empty(),
                "h_scroll={h_scroll}: expected at least one painted separator"
            );
            for sep_x in painted_seps {
                let hit = layout.hit_test(sep_x as f32 + 0.5, 0.5, 0, table.rows.len());
                let DataTableHit::HeaderDivider { col } = hit else {
                    panic!(
                        "h_scroll={h_scroll}: separator painted at x={sep_x} must hit-test as a \
                         divider, got {hit:?}"
                    );
                };
                // Round-trip the column index back to the boundary it
                // owns and confirm it is the one painted here.
                let boundary = layout.columns[col].x + layout.columns[col].width;
                assert!(
                    ((boundary - h_scroll) - (sep_x as f32 + 1.0)).abs() < 0.01,
                    "h_scroll={h_scroll}: separator at x={sep_x} resolved to divider {col}, \
                     whose boundary paints at {}",
                    boundary - h_scroll
                );
            }
        }
    }

    #[test]
    fn vertical_scrollbar_track_excludes_footer_band() {
        // Regression guard: the vertical scrollbar's track must span
        // only the body band (header..footer), not header..bottom-of
        // -viewport. With area.height=10, header_height=1 and a footer
        // present (footer_height=2), the track should be exactly
        // `visible_rows` cells tall — not `area.height - 1` (9).
        let mut table = make_scrolling_table(50);
        table.show_scrollbar = true;
        table.footer = Some(DataRow {
            cells: vec![StyledText::plain("TOTAL")],
            decoration: Decoration::Normal,
        });
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );
        assert_eq!(layout.footer_height, 2.0);
        assert_eq!(layout.visible_rows, 7);

        // Scrollbar column sits at the right edge of the area.
        let sb_x = area.width - 1;
        let track_cells = (0..area.height)
            .filter(|&y| matches!(buf[(sb_x, y)].symbol(), "█" | "░"))
            .count();
        assert_eq!(
            track_cells, layout.visible_rows,
            "scrollbar track should span exactly the body band (visible_rows), \
             not bleed into the reserved footer band"
        );

        // The footer band itself (last `footer_height` rows) must be
        // free of scrollbar track/thumb glyphs.
        for y in (area.height - 2)..area.height {
            let sym = buf[(sb_x, y)].symbol();
            assert_ne!(
                sym, "█",
                "footer row {y} should not be painted over by the scrollbar thumb"
            );
            assert_ne!(
                sym, "░",
                "footer row {y} should not be painted over by the scrollbar track"
            );
        }
    }

    /// [`draw_row`]'s `cell_hook` is tried for every column before the
    /// default [`draw_cell`] text painter: declining (`false`) for a
    /// column falls through to the default, so a consumer (e.g.
    /// `TreeTable`) can override only column 0 while every other column
    /// still renders exactly as [`draw_cell`] always has.
    #[test]
    fn draw_row_hook_paints_column_0_default_paints_the_rest() {
        let table = make_table();
        let area = Rect::new(0, 0, 40, 10);
        let mut buf = Buffer::empty(area);
        let layout = cell_data_table_layout(area, &table);

        let mut hook_calls: Vec<usize> = Vec::new();
        let mut hook = |surface: &mut dyn CellSurface, col_idx: usize, cell_rect: Rect| -> bool {
            hook_calls.push(col_idx);
            for x in cell_rect.x..cell_rect.x + cell_rect.width * u16::from(col_idx == 0) {
                surface.put_char(x, cell_rect.y, '#', CellStyle::default());
            }
            col_idx == 0
        };
        let (table, layout, theme) = (&table, &layout, &Theme::default());
        let style = Style::default();
        let ctx = RowPaintCtx {
            table,
            layout,
            theme,
            style: &style,
            area,
        };
        draw_row(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            1,
            &ctx,
            0,
            None,
            false,
            Some(&mut hook),
        );

        assert_eq!(hook_calls, vec![0, 1, 2]);
        // Column 0 ("pod-abc") was painted by the hook's own '#' fill,
        // not the default text painter.
        let row: String = (0..40).map(|x| buf[(x, 1)].symbol()).collect();
        assert!(row.starts_with('#'), "column 0 not hook-painted: {row}");
        assert!(find_char_pos(&row, "pod-abc").is_none());
        // Columns 1 ("Running") and 2 ("3d") declined by the hook, so
        // they fell through to the default `draw_cell` text painter.
        assert!(find_char_pos(&row, "Running").is_some());
        assert!(find_char_pos(&row, "3d").is_some());
    }
    /// The table painter over headers with both sort glyphs, styled and
    /// wide cells, every decoration, hovered/pressed/striped rows, the
    /// border, both scrollbars and the footer, cell for cell against the
    /// golden.
    #[test]
    fn cell_paint_matches_the_golden() {
        use crate::tui::cell_surface::oracle;
        use crate::types::{Icon, StyledSpan};

        let theme = Theme::default();
        let mut table = make_table();
        table.rows.push(DataRow {
            cells: vec![
                StyledText {
                    spans: vec![
                        StyledSpan::with_fg("err", crate::Color::rgb(230, 20, 20)),
                        StyledSpan::plain("-and-a-long-tail"),
                    ],
                },
                StyledText::plain("\u{4e2d}\u{6587}\u{4e2d}\u{6587}\u{4e2d}"),
                StyledText::plain("12345678"),
            ],
            decoration: Decoration::Error,
        });
        for (i, dec) in [
            Decoration::Muted,
            Decoration::Header,
            Decoration::Warning,
            Decoration::Modified,
        ]
        .into_iter()
        .enumerate()
        {
            table.rows.push(DataRow {
                cells: vec![
                    StyledText::plain(format!("row-{i}")),
                    StyledText::plain("ok"),
                    StyledText::plain(format!("{i}m")),
                ],
                decoration: dec,
            });
        }
        let mut fancy = table.clone();
        fancy.bordered = true;
        fancy.show_scrollbar = true;
        fancy.min_total_width = Some(50.0);
        fancy.h_scroll = 4.0;
        fancy.sort = Some((2, SortDirection::Descending));
        fancy.footer = Some(DataRow {
            cells: vec![
                StyledText::plain("total"),
                StyledText::plain(""),
                StyledText::plain("9"),
            ],
            decoration: Decoration::Normal,
        });
        fancy.glyphs = Some(
            DataTableGlyphs::new()
                .with_sort_ascending_glyph(Icon::new("\u{f0de}", "^"))
                .with_sort_descending_glyph(Icon::new("\u{f0dd}", "v")),
        );
        let mut unfocused = table.clone();
        unfocused.has_focus = false;
        unfocused.selected_idx = Some(2);
        unfocused.scroll_offset = 1;
        unfocused.column_overrides = vec![Some(6.0), None, None];

        let hovered = DataTablePaintState::default()
            .with_hovered_idx(Some(1))
            .with_pressed_idx(Some(3));
        let striped = DataTablePaintState::default().with_striped(true);
        let paint = |t: &DataTable, area: Rect, st: &DataTablePaintState, nerd: bool, w, h| {
            oracle::paint(w, h, |s| {
                draw_data_table_inner(
                    s,
                    area,
                    t,
                    &theme,
                    &Style::default(),
                    st,
                    t.glyphs.as_ref(),
                    nerd,
                );
            })
        };
        let rest = DataTablePaintState::default();
        oracle::assert_golden(
            "data_table",
            &[
                (
                    "plain",
                    &paint(&table, Rect::new(0, 0, 36, 9), &rest, false, 36, 9),
                ),
                (
                    "hovered_offset",
                    &paint(&table, Rect::new(2, 1, 30, 8), &hovered, false, 33, 10),
                ),
                (
                    "striped",
                    &paint(&table, Rect::new(0, 0, 36, 9), &striped, false, 36, 9),
                ),
                (
                    "fancy_nerd",
                    &paint(&fancy, Rect::new(0, 0, 30, 8), &hovered, true, 30, 8),
                ),
                (
                    "fancy_fallback",
                    &paint(&fancy, Rect::new(0, 0, 30, 8), &rest, false, 30, 8),
                ),
                (
                    "unfocused",
                    &paint(&unfocused, Rect::new(0, 0, 20, 5), &rest, false, 20, 5),
                ),
            ],
        );
    }

    /// A file-manager-shaped table — a wide `Flex` name column followed by
    /// two short right- and left-aligned ones, the exact proportions a
    /// narrow divider grab zone needs to not eat into. Every painted
    /// header label's first cell, centre and last cell must all resolve
    /// to that label's own column — not the divider before it, and not
    /// the column before *that*.
    /// A bordered file-manager-shaped table (Name / Size / Modified).
    fn file_manager_table(widths: [ColumnWidth; 3]) -> DataTable {
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("fm"),
            columns: vec![
                Column {
                    detail: None,
                    title: "Name".into(),
                    width: widths[0],
                    align: ColumnAlign::Left,
                },
                Column {
                    detail: None,
                    title: "Size".into(),
                    width: widths[1],
                    align: ColumnAlign::Right,
                },
                Column {
                    detail: None,
                    title: "Modified".into(),
                    width: widths[2],
                    align: ColumnAlign::Left,
                },
            ],
            rows: vec![DataRow {
                cells: vec![
                    StyledText::plain("file.txt"),
                    StyledText::plain("12K"),
                    StyledText::plain("2024-01-01"),
                ],
                decoration: Decoration::Normal,
            }],
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: None,
            bordered: true,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    #[test]
    fn header_label_click_resolves_to_its_own_column_at_every_cell() {
        let table = file_manager_table([
            ColumnWidth::Flex(2.0),
            ColumnWidth::Native(6.0),
            ColumnWidth::Native(10.0),
        ]);
        let area = Rect::new(0, 0, 50, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );

        // Row 0 of the painted buffer is the border; the header sits at
        // row 1.
        let header_y = 1u16;
        let header: String = (0..area.width)
            .map(|x| buf[(x, header_y)].symbol().chars().next().unwrap_or(' '))
            .collect();

        for (col_idx, col) in table.columns.iter().enumerate() {
            let pos = find_char_pos(&header, &col.title).unwrap_or_else(|| {
                panic!(
                    "{:?} should be fully painted in header {header:?}",
                    col.title
                )
            });
            let len = col.title.chars().count();
            for x in [pos, pos + len / 2, pos + len - 1] {
                assert_eq!(
                    layout.hit_test(x as f32 + 0.5, header_y as f32 + 0.5, 0, table.rows.len()),
                    DataTableHit::Header { col: col_idx },
                    "cell {x} paints {:?} but hit-tests elsewhere\nheader: {header:?}",
                    col.title
                );
            }
        }
    }

    #[test]
    fn header_click_on_fractional_flex_columns_resolves_to_the_painted_column() {
        // Three equal `Flex` columns over a 35-cell interior resolve to
        // fractional origins (0, 11.67, 23.33); the painter rounds each
        // column's edges onto the cell grid, so every integer pointer cell
        // must hit-test to the column painted there.
        let table = file_manager_table([ColumnWidth::Flex(1.0); 3]);
        let area = Rect::new(0, 0, 37, 10);
        let mut buf = Buffer::empty(area);
        let layout = paint_hovered(
            &mut crate::tui::BufferCellSurface::new(&mut buf),
            area,
            &table,
            &Theme::default(),
            None,
        );
        assert!(
            layout.columns.iter().any(|rc| rc.x.fract() != 0.0),
            "fixture must exercise fractional column origins: {:?}",
            layout.columns
        );

        let header_y = 1u16;
        let header: String = (0..area.width)
            .map(|x| buf[(x, header_y)].symbol().chars().next().unwrap_or(' '))
            .collect();

        // Every painted label character resolves to its own column.
        for (col_idx, col) in table.columns.iter().enumerate() {
            let pos = find_char_pos(&header, &col.title).unwrap_or_else(|| {
                panic!(
                    "{:?} should be fully painted in header {header:?}",
                    col.title
                )
            });
            for x in pos..pos + col.title.chars().count() {
                assert_eq!(
                    layout.hit_test(x as f32, header_y as f32, 0, table.rows.len()),
                    DataTableHit::Header { col: col_idx },
                    "cell {x} paints {:?} but hit-tests elsewhere\nheader: {header:?}",
                    col.title
                );
            }
        }

        // Every interior header cell resolves to the column whose rounded
        // painted range holds it, or to the divider of that column when
        // it is the column's last (separator) cell.
        let inset = layout.inset_x;
        for x in inset as u16..(area.width - inset as u16) {
            let cx = layout.content_x(x as f32);
            let painted = layout
                .columns
                .iter()
                .position(|rc| cx >= rc.x.round() && cx < (rc.x + rc.width).round())
                .expect("every interior cell is painted by some column");
            let rc = &layout.columns[painted];
            let is_separator =
                painted + 1 < layout.columns.len() && cx == (rc.x + rc.width).round() - 1.0;
            let expected = if is_separator {
                DataTableHit::HeaderDivider { col: painted }
            } else {
                DataTableHit::Header { col: painted }
            };
            assert_eq!(
                layout.hit_test(x as f32, header_y as f32, 0, table.rows.len()),
                expected,
                "cell {x}\nheader: {header:?}"
            );
        }
    }
}

/// Multi-select keyboard wiring over [`crate::tui::testing::TuiDriver`].
///
/// `DataTable` stays purely declarative (no selection-set field of its
/// own — see `crate::types::apply_selection_gesture`'s doc), so the app
/// owns the selected-index set, the keyboard cursor, and the gesture
/// anchor. TUI has no mouse, so unlike the click-driven
/// `crate::gtk::data_table`/`crate::win::data_table` counterparts, a
/// plain Up/Down only moves the cursor; Shift+Up/Down extends a range
/// from the anchor via [`SelectionGesture::from_modifiers`], and Space
/// toggles the cursor row without moving it.
#[cfg(test)]
mod multi_select_driver_tests {
    use crate::primitives::data_table::{Column, DataRow, DataTable};
    use crate::runner::{AppLogic, Reaction};
    use crate::tui::testing::TuiDriver;
    use crate::{
        apply_selection_gesture, Backend, DataTableEvent, Decoration, Key, Modifiers, NamedKey,
        Rect, SelectionGesture, StyledText, UiEvent, WidgetId,
    };

    const VIEWPORT_W: u16 = 40;
    const VIEWPORT_H: u16 = 10;

    fn row(label: &str) -> DataRow {
        DataRow {
            cells: vec![StyledText::plain(label.to_string())],
            decoration: Decoration::Normal,
        }
    }

    fn sample_table() -> DataTable {
        DataTable {
            selection_mode: Default::default(),
            selected_indices: Vec::new(),
            id: WidgetId::new("dt"),
            columns: vec![Column {
                detail: None,
                title: "Name".to_string(),
                width: Default::default(),
                align: Default::default(),
            }],
            rows: (0..5).map(|i| row(&format!("row {i}"))).collect(),
            selected_idx: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: true,
            show_scrollbar: false,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: vec![],
            footer: None,
            bordered: false,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    struct TableApp {
        table: DataTable,
        cursor: usize,
        selected: Vec<usize>,
        anchor: usize,
        events: Vec<DataTableEvent>,
    }

    impl TableApp {
        fn new() -> Self {
            Self {
                table: sample_table(),
                cursor: 0,
                selected: Vec::new(),
                anchor: 0,
                events: Vec::new(),
            }
        }
    }

    impl AppLogic for TableApp {
        type AreaId = ();

        fn render(&self, backend: &mut dyn Backend, _area: ()) {
            crate::backend::DrawsPrimitives::draw_dyn(
                backend,
                Rect::new(0.0, 0.0, VIEWPORT_W as f32, VIEWPORT_H as f32),
                &self.table,
                &(),
            );
        }

        fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
            let UiEvent::KeyPressed { key, modifiers, .. } = event else {
                return Reaction::Continue;
            };
            let last = self.table.rows.len().saturating_sub(1);
            match key {
                Key::Named(NamedKey::Down) | Key::Named(NamedKey::Up) => {
                    let delta: isize = if key == Key::Named(NamedKey::Down) {
                        1
                    } else {
                        -1
                    };
                    self.cursor = (self.cursor as isize + delta).clamp(0, last as isize) as usize;
                    if !modifiers.shift {
                        // A plain move repositions the cursor only; the
                        // selection changes explicitly via Space/Shift.
                        return Reaction::Redraw;
                    }
                    let indices = apply_selection_gesture(
                        &self.selected,
                        self.anchor,
                        self.cursor,
                        SelectionGesture::Range,
                    );
                    self.selected = indices.clone();
                    self.events.push(DataTableEvent::SelectionSet { indices });
                    Reaction::Redraw
                }
                Key::Char(' ') => {
                    let indices = apply_selection_gesture(
                        &self.selected,
                        self.anchor,
                        self.cursor,
                        SelectionGesture::Toggle,
                    );
                    self.selected = indices.clone();
                    self.anchor = self.cursor;
                    self.events.push(DataTableEvent::SelectionSet { indices });
                    Reaction::Redraw
                }
                _ => Reaction::Continue,
            }
        }
    }

    fn key_event(key: Key, modifiers: Modifiers) -> UiEvent {
        UiEvent::KeyPressed {
            key,
            modifiers,
            repeat: false,
        }
    }

    fn driver() -> TuiDriver<TableApp> {
        TuiDriver::new(TableApp::new(), VIEWPORT_W, VIEWPORT_H)
    }

    #[test]
    fn plain_arrow_moves_the_cursor_without_changing_selection() {
        let mut driver = driver();
        driver.dispatch(key_event(Key::Named(NamedKey::Down), Modifiers::default()));
        assert_eq!(driver.app().cursor, 1);
        assert_eq!(driver.app().selected, Vec::<usize>::new());
    }

    #[test]
    fn space_toggles_rows_into_a_multi_selection() {
        let mut driver = driver();
        driver.dispatch(key_event(Key::Char(' '), Modifiers::default()));
        driver.dispatch(key_event(Key::Named(NamedKey::Down), Modifiers::default()));
        driver.dispatch(key_event(Key::Named(NamedKey::Down), Modifiers::default()));
        driver.dispatch(key_event(Key::Char(' '), Modifiers::default()));
        assert_eq!(driver.app().selected, vec![0, 2]);
        // Space toggles the same row back off.
        driver.dispatch(key_event(Key::Named(NamedKey::Up), Modifiers::default()));
        driver.dispatch(key_event(Key::Named(NamedKey::Up), Modifiers::default()));
        driver.dispatch(key_event(Key::Char(' '), Modifiers::default()));
        assert_eq!(driver.app().selected, vec![2]);
        assert_eq!(
            driver.app().events.last(),
            Some(&DataTableEvent::SelectionSet { indices: vec![2] })
        );
    }

    #[test]
    fn shift_arrow_extends_a_range_from_the_anchor() {
        let mut driver = driver();
        driver.dispatch(key_event(Key::Char(' '), Modifiers::default()));
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        driver.dispatch(key_event(Key::Named(NamedKey::Down), shift));
        driver.dispatch(key_event(Key::Named(NamedKey::Down), shift));
        driver.dispatch(key_event(Key::Named(NamedKey::Down), shift));
        assert_eq!(driver.app().selected, vec![0, 1, 2, 3]);
        assert_eq!(
            driver.app().events.last(),
            Some(&DataTableEvent::SelectionSet {
                indices: vec![0, 1, 2, 3]
            })
        );
    }
}
