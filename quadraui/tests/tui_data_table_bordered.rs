#![cfg(feature = "tui")]
//! `DataTable::bordered` on the TUI rasteriser: the rounded frame, the
//! 1-cell inset of the header/rows/footer/scrollbars, hit-testing that
//! matches the inset paint, and a focus ring over the same `area` that
//! never overwrites table content.

use quadraui::tui::{draw_focus_ring, ratatui_color, BufferCellSurface};
use quadraui::{
    Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DataTableHit, Decoration, SortDirection,
    StyledText, Theme, WidgetId,
};
use quadraui::{FocusIndicator, Interactive, LayoutCtx, PaintEnv, Primitive, Style};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

fn row(cells: [&str; 3]) -> DataRow {
    DataRow {
        cells: cells.iter().map(|c| StyledText::plain(*c)).collect(),
        decoration: Decoration::Normal,
    }
}

fn col(title: &str, width: ColumnWidth, align: ColumnAlign) -> Column {
    Column {
        detail: None,
        title: title.into(),
        width,
        align,
    }
}

fn make_table() -> DataTable {
    DataTable {
        selection_mode: Default::default(),
        selected_indices: Vec::new(),
        id: WidgetId::new("test"),
        columns: vec![
            col("Name", ColumnWidth::Flex(2.0), ColumnAlign::Left),
            col("Status", ColumnWidth::Flex(1.0), ColumnAlign::Left),
            col("Age", ColumnWidth::FixedCells(5.0), ColumnAlign::Right),
        ],
        rows: vec![
            row(["pod-abc", "Running", "3d"]),
            row(["pod-xyz", "Pending", "1h"]),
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
        bordered: true,
        striped: false,
        glyphs: None,
        row_height: None,
        cell_padding_x: None,
        editing: None,
    }
}

fn paint(table: &DataTable, area: Rect) -> (Buffer, quadraui::DataTableLayout) {
    let mut buf = Buffer::empty(area);
    let rect = quadraui::Rect::new(
        area.x as f32,
        area.y as f32,
        area.width as f32,
        area.height as f32,
    );
    let layout = Primitive::layout(table, &LayoutCtx::new(1.0, 1.0, false), rect);
    let theme = Theme::default();
    let style = Style::default();
    table.paint_cells(
        &layout,
        &mut BufferCellSurface::new(&mut buf),
        &PaintEnv::new(&theme, &style),
    );
    (buf, layout.layout)
}

/// The header and row 0 paint one cell inset from `area`'s top-left; the
/// corners and the left edge are border glyphs.
#[test]
fn bordered_insets_header_and_first_row_away_from_the_top_left_corner() {
    let (buf, _) = paint(&make_table(), Rect::new(0, 0, 40, 6));
    assert_eq!(buf[(0, 0)].symbol(), "╭");
    assert_eq!(buf[(39, 0)].symbol(), "╮");
    assert_eq!(buf[(0, 5)].symbol(), "╰");
    assert_eq!(buf[(39, 5)].symbol(), "╯");
    assert_eq!(buf[(0, 1)].symbol(), "│");
    assert_eq!(buf[(1, 1)].symbol(), "N");
    assert_eq!(buf[(1, 2)].symbol(), "p");
}

/// A focus ring painted over the same `area` only recolours the frame,
/// never the inset header/row content.
#[test]
fn focus_ring_over_bordered_table_never_overwrites_content() {
    let area = Rect::new(0, 0, 40, 6);
    let (mut buf, _) = paint(&make_table(), area);
    draw_focus_ring(
        &mut quadraui::tui::BufferCellSurface::new(&mut buf),
        quadraui::Rect::new(0.0, 0.0, 40.0, 6.0),
        &Theme::default(),
    );
    assert_eq!(buf[(0, 0)].symbol(), "╭");
    assert_eq!(buf[(1, 1)].symbol(), "N", "ring overwrote the header");
    assert_eq!(buf[(1, 2)].symbol(), "p", "ring overwrote row content");
}

/// Hit-testing matches the inset paint; the frame itself is never a
/// header or row.
#[test]
fn bordered_hit_test_matches_inset_paint() {
    let table = make_table();
    let (_, layout) = paint(&table, Rect::new(0, 0, 40, 6));
    let n = table.rows.len();
    assert!(matches!(
        layout.hit_test(2.0, 1.0, 0, n),
        DataTableHit::Header { col: 0 }
    ));
    assert_eq!(
        layout.hit_test(2.0, 2.0, 0, n),
        DataTableHit::Row { idx: 0 }
    );
    assert_eq!(layout.hit_test(0.0, 1.0, 0, n), DataTableHit::Empty);
    assert_eq!(layout.hit_test(2.0, 0.0, 0, n), DataTableHit::Empty);
}

/// A 1-cell-wide bordered area with a vertical scrollbar must not
/// underflow computing the scrollbar column.
#[test]
fn bordered_one_cell_wide_area_with_scrollbar_does_not_panic() {
    let mut table = make_table();
    table.rows = (0..50)
        .map(|r| row([&format!("pod-{r}"), "Running", &format!("{r}d")]))
        .collect();
    table.show_scrollbar = true;
    paint(&table, Rect::new(0, 0, 1, 10));
}

/// A 1-cell-tall bordered area with a horizontal scrollbar and footer
/// must not underflow computing either row.
#[test]
fn bordered_one_cell_tall_area_with_h_scrollbar_and_footer_does_not_panic() {
    let mut table = make_table();
    table.min_total_width = Some(500.0);
    table.footer = Some(row(["TOTAL", "", ""]));
    paint(&table, Rect::new(0, 0, 40, 1));
}

fn layout_for(
    table: &DataTable,
    area: Rect,
) -> quadraui::primitives::data_table::DataTablePrimitiveLayout {
    let rect = quadraui::Rect::new(
        area.x as f32,
        area.y as f32,
        area.width as f32,
        area.height as f32,
    );
    Primitive::layout(table, &LayoutCtx::new(1.0, 1.0, false), rect)
}

/// An unbordered table (the default) has no margin reserved for
/// `FocusIndicator::Bounds`, so `Interactive::focus_ring` narrows to the
/// selected row's own bounds instead. Drawing the ring there leaves the
/// header — including its last, trailing-blank cell — untouched; this is
/// the `PG-8` repro (quadraui-node issue): a focused, unbordered table's
/// header must not gain a `╮`/`╯` corner or lose a cell to the ring.
#[test]
fn focus_ring_over_unbordered_table_targets_the_selected_row_not_the_header() {
    let table = DataTable {
        bordered: false,
        selected_idx: Some(0),
        ..make_table()
    };
    let area = Rect::new(0, 0, 40, 6);
    let (mut buf, _) = paint(&table, area);
    let layout = layout_for(&table, area);
    let ring = table
        .focus_ring(&layout)
        .resolve(quadraui::Rect::new(0.0, 0.0, 40.0, 6.0))
        .expect("a selected row resolves to a ring rect");
    // The ring is exactly the selected row's one-cell-tall band (row 0
    // paints one cell below the header, since the table is unbordered),
    // not the table's full bounds.
    assert_eq!((ring.x, ring.y, ring.height), (0.0, 1.0, 1.0));
    draw_focus_ring(
        &mut quadraui::tui::BufferCellSurface::new(&mut buf),
        ring,
        &Theme::default(),
    );
    // The header row (row 0 of the painted buffer) is untouched — no
    // border glyph replaced its last cell.
    assert_eq!(buf[(0, 0)].symbol(), "N", "ring overwrote the header");
    for x in 0..area.width {
        assert_ne!(buf[(x, 0)].symbol(), "╮");
        assert_ne!(buf[(x, 0)].symbol(), "╯");
    }
    // The selected row (painted one cell below the header) is underlined
    // instead, keeping its own glyphs.
    assert_eq!(buf[(0, 1)].symbol(), "p");
    assert!(buf[(0, 1)].modifier.contains(Modifier::UNDERLINED));
}

/// With nothing selected, `Interactive::focus_ring` reports
/// [`FocusIndicator::Own`] — no host ring at all — rather than falling
/// back to [`FocusIndicator::Bounds`] and overwriting the header anyway.
#[test]
fn focus_ring_over_unbordered_table_with_no_selection_resolves_to_own() {
    let table = DataTable {
        bordered: false,
        selected_idx: None,
        ..make_table()
    };
    let area = Rect::new(0, 0, 40, 6);
    let layout = layout_for(&table, area);
    assert_eq!(table.focus_ring(&layout), FocusIndicator::Own);
}

/// At the minimum bordered height that fits a footer (top border +
/// divider + footer row), the footer divider leaves the top border's
/// glyphs and colours intact.
#[test]
fn bordered_footer_divider_never_overwrites_the_top_border() {
    let mut table = make_table();
    table.footer = Some(row(["TOTAL", "", ""]));
    let theme = Theme::default();
    let area = Rect::new(0, 0, 40, 3);
    let (buf, _) = paint(&table, area);
    assert_eq!(buf[(0, 0)].symbol(), "╭");
    let border = (
        ratatui_color(theme.border_fg),
        ratatui_color(theme.background),
    );
    for x in 1..area.width - 1 {
        let cell = &buf[(x, 0)];
        assert_eq!(cell.symbol(), "─", "top border lost at x={x}");
        assert_eq!((cell.fg, cell.bg), border, "top border recoloured at x={x}");
    }
}
