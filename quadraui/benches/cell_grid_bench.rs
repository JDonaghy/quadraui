//! criterion benches for [`quadraui::CellGrid`]'s two-axis
//! virtualisation at a 1,000,000 × 16,384 sheet scale.
//!
//! Unlike `data_table_bench.rs`/`tree_bench.rs` (whose primitives hold
//! their *full* row set on the descriptor), `CellGrid::cells` is already
//! only ever a viewport-sized window (see `src/primitives/cell_grid.rs`'s
//! module doc) — so `frame_build` here constructs a realistic
//! `WINDOW_ROWS`×`WINDOW_COLS` window, not `TOTAL_ROWS`×`TOTAL_COLS`
//! cells. The point of every bench in this file is the same: cost stays
//! pinned to the small window regardless of how large `row_count`/
//! `col_count` (the sheet totals) are, matching the issue's own
//! acceptance bar of "a 100×100 window against a 1M-row total".
//!
//! 1. **`frame_build`** — construct the declarative `CellGrid` snapshot
//!    with its `WINDOW_ROWS`×`WINDOW_COLS` window of `Cell`s. O(window),
//!    never O(total).
//! 2. **`layout`** — [`quadraui::Primitive::layout`] on a pixel
//!    [`quadraui::LayoutCtx`]. `resolve_spans`
//!    (the shared row/column stacker both axes go through) stops as
//!    soon as the viewport is full, so this stays flat regardless of
//!    `TOTAL_ROWS`/`TOTAL_COLS`.
//! 3. **`cells_requested`** — [`quadraui::CellGrid::cells_requested`],
//!    the per-frame "does the loaded window still cover the viewport"
//!    check two-axis virtualisation adds. O(visible rows + visible
//!    columns), never O(total).
//! 4. **`paint`** — [`quadraui::tui::draw_cell_grid`]. Only the resolved
//!    viewport's rows/columns are painted, so this proves the TUI
//!    rasteriser stays viewport-bound rather than becoming O(total).
//!
//! Run: `cargo bench --bench cell_grid_bench --features tui`.

use criterion::{criterion_group, criterion_main, Criterion};
use quadraui::{Cell, CellGrid, LayoutCtx, Primitive, Rect, WidgetId};
use std::hint::black_box;

const TOTAL_ROWS: usize = 1_000_000;
const TOTAL_COLS: usize = 16_384;
const WINDOW_ROWS: usize = 100;
const WINDOW_COLS: usize = 100;

fn build_grid(
    total_rows: usize,
    total_cols: usize,
    window_rows: usize,
    window_cols: usize,
) -> CellGrid {
    let cells: Vec<Vec<Cell>> = (0..window_rows)
        .map(|r| {
            (0..window_cols)
                .map(|c| Cell::plain(format!("r{r}c{c}")))
                .collect()
        })
        .collect();
    let mut grid = CellGrid::new(WidgetId::new("bench-cell-grid"));
    grid.row_count = total_rows;
    grid.col_count = total_cols;
    grid.frozen_rows = 1;
    grid.frozen_cols = 1;
    grid.row_scroll = total_rows / 2;
    grid.col_scroll = total_cols / 2;
    grid.cursor = (total_rows / 2, total_cols / 2);
    grid.cells = cells;
    // Matches `row_scroll`/`col_scroll` above (both clamped the same
    // way `CellGrid::cells_window` clamps them) so `bench_cells_requested`
    // exercises the "already covered, no request" fast path rather
    // than always falling through to the allocating `Some` branch.
    grid.loaded_row_start = 1 + total_rows / 2;
    grid.loaded_col_start = 1 + total_cols / 2;
    grid.has_focus = true;
    grid.show_scrollbar = true;
    grid
}

fn bench_frame_build(c: &mut Criterion) {
    c.bench_function("cell_grid_frame_build_100x100_window_of_1m_rows", |b| {
        b.iter(|| {
            black_box(build_grid(
                black_box(TOTAL_ROWS),
                black_box(TOTAL_COLS),
                black_box(WINDOW_ROWS),
                black_box(WINDOW_COLS),
            ))
        })
    });
}

/// A pixel-units ctx (`line_height > 1.0`), so `Primitive::layout` runs
/// the plain row/column-size arithmetic rather than the TUI cell-snapping
/// resolver even in a `tui`-enabled build.
fn pixel_ctx() -> LayoutCtx<'static> {
    LayoutCtx::new(16.0, 8.0, false)
}

/// The viewport every bench lays the grid out in: 120 columns × 50 lines
/// of `pixel_ctx` characters.
fn viewport() -> Rect {
    Rect::new(0.0, 0.0, 120.0 * 8.0, 50.0 * 16.0)
}

fn bench_layout(c: &mut Criterion) {
    let grid = build_grid(TOTAL_ROWS, TOTAL_COLS, WINDOW_ROWS, WINDOW_COLS);
    let ctx = pixel_ctx();
    let rect = viewport();
    c.bench_function("cell_grid_layout_100x100_window_of_1m_rows", |b| {
        b.iter(|| black_box(Primitive::layout(&grid, black_box(&ctx), black_box(rect))))
    });
}

fn bench_cells_requested(c: &mut Criterion) {
    let grid = build_grid(TOTAL_ROWS, TOTAL_COLS, WINDOW_ROWS, WINDOW_COLS);
    let layout = Primitive::layout(&grid, &pixel_ctx(), viewport()).layout;
    c.bench_function("cell_grid_cells_requested_100x100_window_of_1m_rows", |b| {
        b.iter(|| black_box(grid.cells_requested(black_box(&layout))))
    });
}

criterion_group!(
    core_benches,
    bench_frame_build,
    bench_layout,
    bench_cells_requested
);

#[cfg(feature = "tui")]
mod tui_bench {
    use super::*;
    use quadraui::tui::BufferCellSurface;
    use quadraui::{PaintEnv, Style, Theme};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    pub fn bench_paint(c: &mut Criterion) {
        let grid = build_grid(TOTAL_ROWS, TOTAL_COLS, WINDOW_ROWS, WINDOW_COLS);
        let theme = Theme::default();
        let style = Style::default();
        let area = Rect::new(0, 0, 120, 50);
        let rect = quadraui::Rect::new(0.0, 0.0, 120.0, 50.0);
        c.bench_function("cell_grid_paint_tui_100x100_window_of_1m_rows", |b| {
            b.iter(|| {
                let mut buf = Buffer::empty(area);
                let layout = Primitive::layout(&grid, &LayoutCtx::new(1.0, 1.0, false), rect);
                grid.paint_cells(
                    &layout,
                    &mut BufferCellSurface::new(&mut buf),
                    &PaintEnv::new(&theme, &style),
                );
                black_box(layout);
            })
        });
    }
}

#[cfg(feature = "tui")]
criterion_group!(tui_benches, tui_bench::bench_paint);

#[cfg(feature = "tui")]
criterion_main!(core_benches, tui_benches);
#[cfg(not(feature = "tui"))]
criterion_main!(core_benches);
