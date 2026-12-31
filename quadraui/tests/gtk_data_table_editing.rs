#![cfg(feature = "gtk")]
//! GTK pixel paint of `DataTable`'s inline cell edit — the same
//! `DataTableEditingApp` [`tests/tui_example_driver.rs`]'s own
//! `data_table_editing_*` tests drive, here through [`GtkDriver`] so the
//! acceptance bar covers the backend
//! [`quadraui::primitives::data_table::native_surface_paint::paint_laid_out_editing`]
//! paints through.

#[path = "../examples/common/data_table_editing_demo.rs"]
mod data_table_editing_demo;
use data_table_editing_demo::DataTableEditingApp;

use quadraui::gtk::testing::GtkDriver;
use quadraui::{MouseButton, NamedKey, Point, Theme, UiEvent};

fn close(a: (u8, u8, u8), b: (u8, u8, u8)) -> bool {
    let d = |x: u8, y: u8| (x as i16 - y as i16).abs();
    d(a.0, b.0) <= 28 && d(a.1, b.1) <= 28 && d(a.2, b.2) <= 28
}

/// F2 starts an edit on the keyboard cursor cell, seeded with its own
/// text; typing far enough to overflow the column proves the overlay
/// clips to its own cell (never spills into the next column's content),
/// and a caret-coloured pixel paints somewhere inside that same cell.
#[test]
fn f2_edit_paints_the_buffer_clipped_to_the_cell_with_a_caret() {
    let mut driver = GtkDriver::new(DataTableEditingApp::new(), 300, 200);

    // Select row 0 and focus column 0 — a left click on its own cell
    // does both, mirroring `handle_row_press`'s `focus_column` call.
    let (x, y) = driver.find("Ada").unwrap_or_else(|| {
        panic!(
            "Ada Lovelace row not painted:\n{:?}",
            driver.painted_texts()
        )
    });
    driver.click(x, y);

    // Column 0's and column 1's own pre-edit bounds — the cell's content
    // x-range the overlay must clip within, and the boundary it must
    // never cross into.
    let col0_bounds = driver
        .find_bounds("Ada Lovelace")
        .expect("the name cell must paint before editing starts");
    let col1_bounds = driver
        .find_bounds("Mathematician")
        .expect("the role cell must paint before editing starts");
    let col0_x = col0_bounds.x;
    let col1_x = col1_bounds.x;
    assert!(
        col1_x > col0_x,
        "column 1 must start to the right of column 0"
    );

    driver.press_named(NamedKey::F(2));
    assert!(
        driver.screen_contains("editing"),
        "the status bar should say an edit is in progress once F2 seeds it:\n{:?}",
        driver.painted_texts()
    );

    // 'Z' appears in no other cell this demo paints, and enough of them
    // make the buffer wider than the column — proving the overlay
    // truncates rather than spilling into column 1's own content.
    for _ in 0..24 {
        driver.type_char('Z');
    }

    let edit_bounds = driver
        .find_bounds("Z")
        .expect("the edit overlay's buffer must paint");
    assert!(
        (edit_bounds.x - col0_x).abs() < 4.0,
        "the overlay must start where the cell's own text did: {edit_bounds:?} vs col0_x \
         {col0_x}"
    );
    assert!(
        edit_bounds.x + edit_bounds.width <= col1_x + 2.0,
        "24 typed 'Z's must overflow the column, so the clipped run must never reach \
         column 1's own content start: {edit_bounds:?} vs col1_x {col1_x}"
    );
    assert!(
        (edit_bounds.y - col0_bounds.y).abs() < 10.0,
        "the overlay must paint on row 0, not drift onto another row: {edit_bounds:?} vs \
         row 0 y {}",
        col0_bounds.y
    );

    // A caret-coloured pixel somewhere across the cell's own content
    // width, at the overlay's own vertical middle.
    let accent = Theme::default().accent_fg;
    let caret_y = (edit_bounds.y + edit_bounds.height / 2.0) as i32;
    let found_caret = (col0_x as i32..col1_x as i32)
        .any(|px| close(driver.pixel(px, caret_y), (accent.r, accent.g, accent.b)));
    assert!(
        found_caret,
        "a caret-coloured pixel must paint somewhere inside the edited cell at y={caret_y}"
    );
}

/// A double-click on a cell seeds an edit with the caret under the
/// pointer with no preceding `CellEditRequested` round trip; typing and
/// Enter commit it into the table's own row — the same
/// request/seed/commit vocabulary `CellGrid::editing` follows, now also
/// painted by the GTK pixel path.
#[test]
fn double_click_type_and_enter_round_trip_commits_the_cell() {
    let mut driver = GtkDriver::new(DataTableEditingApp::new(), 300, 200);

    let (x, y) = driver.find("Grace").unwrap_or_else(|| {
        panic!(
            "Grace Hopper row not painted:\n{:?}",
            driver.painted_texts()
        )
    });

    driver.dispatch(UiEvent::DoubleClick {
        widget: None,
        button: MouseButton::Left,
        position: Point::new(x, y),
    });
    assert!(
        driver.screen_contains("editing"),
        "a double-click must seed an edit the status bar reports:\n{:?}",
        driver.painted_texts()
    );

    // 'Q' appears in no row this demo paints, so its presence after
    // commit proves the typed character landed in the table's own cell.
    driver.type_char('Q');
    driver.press_named(NamedKey::Enter);

    assert!(
        driver.screen_contains("Q"),
        "Enter must commit the edited text (with the typed 'Q') into the cell:\n{:?}",
        driver.painted_texts()
    );
    assert!(
        driver.screen_contains("committed"),
        "the status bar should confirm the commit:\n{:?}",
        driver.painted_texts()
    );
}
