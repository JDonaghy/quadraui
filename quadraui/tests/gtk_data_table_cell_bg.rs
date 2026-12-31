#![cfg(feature = "gtk")]
//! A `DataTable` body cell's span `bg` on the GTK pixel painter: a cell
//! whose spans all share one `bg` tints its whole rect (padding
//! included), mixed `bg`s tint only their own glyphs, and a selected row
//! keeps its own selection colour instead of either.

use quadraui::gtk::testing::GtkDriver;
use quadraui::primitives::data_table::DataTablePrimitiveLayout;
use quadraui::{
    AppLogic, Backend, Color, Column, ColumnAlign, ColumnWidth, DataRow, DataTable,
    DrawsPrimitives, Reaction, Rect, SelectionMode, Style, StyledSpan, StyledText, UiEvent,
    WidgetId,
};
use std::cell::RefCell;
use std::rc::Rc;

const TABLE_RECT: Rect = Rect::new(0.0, 0.0, 300.0, 200.0);
/// Generous padding so a sample point can sit inside a cell's fill
/// without landing on a glyph.
const PAD: f32 = 14.0;
const TINT: Color = Color::rgb(20, 180, 20);
const TINT_A: Color = Color::rgb(220, 40, 40);
const TINT_B: Color = Color::rgb(40, 60, 220);

struct PaintApp<F> {
    paint: F,
}

impl<F: Fn(&mut dyn Backend)> AppLogic for PaintApp<F> {
    type AreaId = ();

    fn setup(&mut self, backend: &mut dyn Backend) {
        backend.set_style(Style::default());
    }

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        backend.set_style(Style::default());
        (self.paint)(backend);
    }

    fn handle(&mut self, _event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        Reaction::Continue
    }
}

fn drive<F: Fn(&mut dyn Backend)>(paint: F) -> GtkDriver<PaintApp<F>> {
    GtkDriver::new(PaintApp { paint }, 300, 200)
}

fn close(a: (u8, u8, u8), b: (u8, u8, u8)) -> bool {
    let d = |x: u8, y: u8| (x as i16 - y as i16).abs();
    d(a.0, b.0) <= 28 && d(a.1, b.1) <= 28 && d(a.2, b.2) <= 28
}

fn table(rows: Vec<DataRow>, selected_idx: Option<usize>) -> DataTable {
    DataTable {
        selection_mode: SelectionMode::Single,
        selected_indices: Vec::new(),
        id: WidgetId::new("cell-bg:table"),
        columns: vec![
            Column {
                detail: None,
                title: "Name".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            },
            Column {
                detail: None,
                title: "Value".into(),
                width: ColumnWidth::Flex(1.0),
                align: ColumnAlign::Left,
            },
        ],
        rows,
        selected_idx,
        scroll_offset: 0,
        items_window: None,
        scroll_px: None,
        sort: None,
        has_focus: false,
        show_scrollbar: false,
        min_total_width: None,
        h_scroll: 0.0,
        column_overrides: vec![],
        footer: None,
        bordered: false,
        striped: false,
        glyphs: None,
        row_height: None,
        cell_padding_x: Some(PAD),
        editing: None,
    }
}

fn tinted_row(text: &str) -> DataRow {
    let cell = StyledText {
        spans: vec![StyledSpan {
            bg: Some(TINT),
            ..StyledSpan::plain(text)
        }],
    };
    DataRow {
        cells: vec![cell.clone(), cell],
        decoration: Default::default(),
    }
}

fn mixed_row() -> DataRow {
    let cell = StyledText {
        spans: vec![
            StyledSpan {
                bg: Some(TINT_A),
                ..StyledSpan::plain("aaaa")
            },
            StyledSpan {
                bg: Some(TINT_B),
                ..StyledSpan::plain("bbbb")
            },
        ],
    };
    DataRow {
        cells: vec![cell.clone(), cell],
        decoration: Default::default(),
    }
}

#[test]
fn uniform_span_bg_fills_the_whole_cell_selection_wins() {
    let rows = vec![tinted_row("row0"), tinted_row("row1")];
    let t = table(rows, Some(1));

    let laid_out: Rc<RefCell<Option<DataTablePrimitiveLayout>>> = Rc::default();
    let record = laid_out.clone();
    let mut driver = drive(move |b| {
        let layout = b.draw_dyn(TABLE_RECT, &t, &());
        *record.borrow_mut() = layout
            .as_any()
            .downcast_ref::<DataTablePrimitiveLayout>()
            .cloned();
    });
    let layout = laid_out.borrow().clone().expect("a DataTable layout");
    let col0_x = layout.area.x + layout.layout.columns[0].x;
    let row_h = layout.layout.row_height;
    let header_h = layout.layout.header_height;

    // Row 0 (unselected): sampled well inside the padding before any
    // glyph starts — the uniform `bg` fills the cell's whole rect.
    let row0_y = layout.area.y + header_h + row_h / 2.0;
    let sample0 = (col0_x + 3.0, row0_y);
    let p0 = driver.pixel(sample0.0 as i32, sample0.1 as i32);
    assert!(
        close(p0, (TINT.r, TINT.g, TINT.b)),
        "row 0's cell bg must carry the span tint, got {p0:?}"
    );

    // Row 1 (selected): the selection colour wins over the span's own
    // `bg` — the same pixel must no longer read the tint.
    let row1_y = layout.area.y + header_h + row_h + row_h / 2.0;
    let sample1 = (col0_x + 3.0, row1_y);
    let p1 = driver.pixel(sample1.0 as i32, sample1.1 as i32);
    assert!(
        !close(p1, (TINT.r, TINT.g, TINT.b)),
        "selected row's cell must not carry the span tint, got {p1:?}"
    );
}

#[test]
fn mixed_span_bgs_each_tint_their_own_run() {
    let rows = vec![mixed_row()];
    let t = table(rows, None);

    let mut driver = drive(move |b| {
        let _ = b.draw_dyn(TABLE_RECT, &t, &());
    });

    let a_bounds = driver.find_bounds("aaaa").expect("span a painted");
    let b_bounds = driver.find_bounds("bbbb").expect("span b painted");

    let pa = driver.pixel((a_bounds.x + 1.0) as i32, (a_bounds.y + 1.0) as i32);
    let pb = driver.pixel((b_bounds.x + 1.0) as i32, (b_bounds.y + 1.0) as i32);
    assert!(
        close(pa, (TINT_A.r, TINT_A.g, TINT_A.b)),
        "span a's own run must carry its bg, got {pa:?}"
    );
    assert!(
        close(pb, (TINT_B.r, TINT_B.g, TINT_B.b)),
        "span b's own run must carry its bg, got {pb:?}"
    );
}
