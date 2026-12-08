#![cfg(feature = "tui")]
//! Black-box coverage for `CellGrid`'s portable row/column sizing, fill
//! columns and content-height measurement — the fix for quadrapost's
//! Params table (one TUI-cell-shaped `col_sizes`/`col_width` descriptor
//! collapsing to a 5px column and a 1px row on a native/pixel backend).
//! See `quadraui::CellGrid::row_height`/`col_width`/`col_sizes`' own docs
//! for the portable-vs-surface-native split these fields carry.
//!
//! `fill_columns_stretch_a_name_value_description_table_on_tui` drives the
//! real `event -> handle -> render` path through `TuiDriver`, the same
//! widget-contract engine every other `widget_contract_*.rs` test
//! exercises, so the fill-column feature is proven painting for real, not
//! just in the geometry it resolves to. The remaining tests call
//! `Primitive::layout`/`Primitive::measure` directly against two
//! `LayoutCtx`s — TUI's own whole-cell one and a synthetic pixel one —
//! since there is no pixel `PaintSurface` double this crate's `tui`-only
//! test matrix can paint into; `quadraui::primitives::cell_grid`'s own
//! `native_surface_paint_tests` module covers the pixel paint path with a
//! recording surface instead.

use quadraui::primitive::{LayoutCtx, Size, Units};
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    AppLogic, Backend, Cell, CellColumnWidth, CellGrid, FrameTree, Primitive, Reaction, Rect,
    ScreenLayout, Surface, UiEvent, WidgetId,
};

const AREA: Rect = Rect::new(0.0, 0.0, 60.0, 3.0);

/// A Name/Value/Description table, one header row and one data row — the
/// shape quadrapost's Params view renders. Column 0 is a fixed portable
/// width; columns 1 and 2 split whatever width is left over evenly.
fn params_grid() -> CellGrid {
    let mut grid = CellGrid::new(WidgetId::new("grid:params"));
    grid.row_count = 1;
    grid.col_count = 3;
    grid.row_height = Some(1.0);
    grid.col_width = Some(12.0);
    grid.col_sizes.insert(1, CellColumnWidth::Fr(1.0));
    grid.col_sizes.insert(2, CellColumnWidth::Fr(1.0));
    grid.show_row_headers = false;
    grid.show_col_headers = false;
    grid.col_labels.insert(0, "Name".to_string());
    grid.col_labels.insert(1, "Value".to_string());
    grid.col_labels.insert(2, "Description".to_string());
    grid.cells = vec![vec![
        Cell::plain("timeout_ms"),
        Cell::plain("30000"),
        Cell::plain("request timeout"),
    ]];
    grid
}

struct GridApp {
    grid: CellGrid,
}

impl AppLogic for GridApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = ScreenLayout::new();
        frame.push(Surface::Widget {
            rect: AREA,
            widget: Box::new(self.grid.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.grid.id, AREA, Box::new(self.grid.clone()));
        tree
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

#[test]
fn fill_columns_stretch_a_name_value_description_table_on_tui() {
    let driver = TuiDriver::new(
        GridApp {
            grid: params_grid(),
        },
        AREA.width as u16,
        AREA.height as u16,
    );
    assert!(driver.screen_contains("timeout_ms"), "{}", driver.screen());
    assert!(driver.screen_contains("30000"), "{}", driver.screen());
    // The description cell's full text paints unellipsised: the fill
    // columns stretched to the available width rather than collapsing to
    // their portable default (12 characters, which "request timeout" —
    // 16 characters — would not fit inside).
    assert!(
        driver.screen_contains("request timeout"),
        "description column truncated instead of stretching to the pane:\n{}",
        driver.screen()
    );
}

#[test]
fn cross_backend_parity_same_descriptor_gives_the_same_column_proportions() {
    let grid = params_grid();
    // Both rects describe the same 60-character-wide, 5-line-tall pane —
    // 60 cells on TUI, `60 * char_width` pixels on a pixel backend —
    // rather than the same literal number meaning two different widths.
    let cols_wide = 60.0;
    let lines_tall = 5.0;

    let tui_ctx = LayoutCtx::new(1.0, 1.0, false);
    assert_eq!(tui_ctx.units(), Units::Cells);
    let tui_rect = Rect::new(0.0, 0.0, cols_wide, lines_tall);
    let tui_layout = grid.layout(&tui_ctx, tui_rect);

    let pixel_ctx = LayoutCtx::new(16.0, 8.0, false);
    assert_eq!(pixel_ctx.units(), Units::Pixels);
    let pixel_rect = Rect::new(
        0.0,
        0.0,
        cols_wide * pixel_ctx.char_width,
        lines_tall * pixel_ctx.line_height,
    );
    let pixel_layout = grid.layout(&pixel_ctx, pixel_rect);

    assert_eq!(tui_layout.layout.cols.len(), 3);
    assert_eq!(pixel_layout.layout.cols.len(), 3);
    // One text line per row on every backend.
    assert_eq!(tui_layout.layout.rows[0].size, 1.0);
    assert_eq!(pixel_layout.layout.rows[0].size, 16.0);
    // Columns 1 and 2 split the leftover evenly, on either backend.
    assert_eq!(
        tui_layout.layout.cols[1].size,
        tui_layout.layout.cols[2].size
    );
    assert_eq!(
        pixel_layout.layout.cols[1].size,
        pixel_layout.layout.cols[2].size
    );
    // Same proportions on both: column 0 (fixed) vs. column 1 (fill).
    let ratio = |l: &quadraui::CellGridLayout| l.cols[0].size / l.cols[1].size;
    assert!((ratio(&tui_layout.layout) - ratio(&pixel_layout.layout)).abs() < 1e-3);
}

#[test]
fn a_fr_width_spec_fills_the_available_width_exactly() {
    let grid = params_grid();
    let rect = Rect::new(0.0, 0.0, 200.0, 50.0);
    let ctx = LayoutCtx::new(16.0, 8.0, false);
    let layout = grid.layout(&ctx, rect);
    let total: f32 = layout.layout.cols.iter().map(|c| c.size).sum();
    assert_eq!(total, rect.width, "fill columns must exactly fill the body");
}

#[test]
fn a_content_sized_one_row_grid_is_header_plus_one_row_tall() {
    let mut grid = params_grid();
    grid.show_col_headers = true;
    let ctx = LayoutCtx::new(16.0, 8.0, false);

    // `measure` reports this grid's natural height — what a host wrapping
    // it in a `size: "content"` layout slot would give it, instead of the
    // whole remaining pane.
    let natural = grid.measure(&ctx, Size::new(400.0, 2000.0));
    assert_eq!(natural.height, Some(16.0 + 16.0), "header + one row");

    // Feeding `layout` exactly that height (what the content-sized slot
    // hands it) resolves a viewport no taller than the header plus the
    // one row — so a column separator derived from `viewport_height`
    // never extends past the last row.
    let rect = Rect::new(0.0, 0.0, 300.0, natural.height.unwrap());
    let layout = grid.layout(&ctx, rect);
    assert_eq!(layout.layout.viewport_height, 32.0);
    assert_eq!(layout.layout.rows.len(), 1);
}
