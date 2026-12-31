#![cfg(feature = "tui")]
//! Black-box coverage for `DataTable`'s inline cell edit, keyboard- and
//! mouse-triggered alike: F2 at the keyboard cursor asks for an edit
//! (`DataTableEvent::CellEditRequested`), a double-click self-seeds one
//! at the clicked cell and caret (`CellEditStarted`), typing edits the
//! buffer (`CellEditChanged`), Enter/Tab commit (`CellEditCommitted`),
//! Escape cancels (`CellEditCancelled`) — driven through the real
//! `event -> handle -> render` path (`FrameTree` + `Surface::Widget`), the
//! same way `tests/tui_widgets_a/widget_contract_cell_grid_editing.rs`
//! covers `CellGrid`'s own inline edit.

#[path = "common/one_widget.rs"]
mod one_widget;

use one_widget::{Apply, OneWidgetApp};
use quadraui::primitives::cell_grid::CellEditState;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DataTableEvent, ItemsWindow, NamedKey,
    Rect, StyledText, UiEvent, WidgetId,
};

const AREA: Rect = Rect::new(0.0, 0.0, 20.0, 5.0);

fn column(title: &str) -> Column {
    Column {
        detail: None,
        title: title.to_string(),
        width: ColumnWidth::Flex(1.0),
        align: ColumnAlign::Left,
    }
}

fn row(name: &str, size: &str) -> DataRow {
    DataRow {
        cells: vec![StyledText::plain(name), StyledText::plain(size)],
        decoration: Default::default(),
    }
}

/// `row` rebased from an absolute index onto `table.rows`'s own slice —
/// `row` itself for an unwindowed table, `row - items_window.start` for a
/// windowed one, whose `rows` holds only the loaded slice (see
/// `ItemsWindow`'s own doc).
fn loaded_row(table: &DataTable, row: usize) -> usize {
    match table.items_window {
        Some(window) => row - window.start,
        None => row,
    }
}

/// A plain text of the cell at `(row, col)` — the seed a
/// `CellEditRequested` answer uses, same convention
/// `CellGridEvent::CellEditRequested`'s own host answers with.
fn cell_text(table: &DataTable, row: usize, col: usize) -> String {
    table.rows[loaded_row(table, row)].cells[col]
        .spans
        .iter()
        .map(|s| s.text.as_str())
        .collect()
}

fn table() -> DataTable {
    DataTable {
        selection_mode: Default::default(),
        selected_indices: Vec::new(),
        id: WidgetId::new("table:edit"),
        columns: vec![column("Name"), column("Size")],
        rows: vec![row("alice", "3"), row("bob", "7"), row("carol", "1")],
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

/// Applies one routed `DataTableEvent` the way a host that supports
/// inline cell editing does: `selected_idx` for a plain selection,
/// `editing` for the edit lifecycle, and commits the edited text into
/// `rows` directly (an in-memory table has no separate backing store to
/// round-trip through).
fn apply(table: &mut DataTable, event: &UiEvent) -> bool {
    let UiEvent::DataTable(id, ev) = event else {
        return false;
    };
    if *id != table.id {
        return false;
    }
    match ev {
        DataTableEvent::RowSelected { idx } => table.selected_idx = Some(*idx),
        DataTableEvent::CellEditRequested { row, col } => {
            table.editing = Some(Box::new(CellEditState {
                text: cell_text(table, *row, *col),
                cursor: 0,
                selection_anchor: None,
                placeholder: None,
            }));
        }
        DataTableEvent::CellEditStarted { edit, .. } => {
            table.editing = Some(Box::new(edit.clone()));
        }
        DataTableEvent::CellEditChanged { edit, .. } => {
            table.editing = Some(Box::new(edit.clone()));
        }
        DataTableEvent::CellEditCommitted { row, col, text } => {
            let local = loaded_row(table, *row);
            table.rows[local].cells[*col] = StyledText::plain(text.clone());
            table.editing = None;
        }
        DataTableEvent::CellEditCancelled { .. } => {
            table.editing = None;
        }
        _ => {}
    }
    true
}

type TableApp = OneWidgetApp<DataTable>;

fn driver() -> TuiDriver<TableApp> {
    one_widget::driver(table(), AREA, 20, 5, apply as Apply<DataTable>)
}

fn applied(driver: &TuiDriver<TableApp>) -> Vec<DataTableEvent> {
    let id = driver.app().widget.id;
    driver
        .app()
        .events
        .iter()
        .filter_map(|e| match e {
            UiEvent::DataTable(from, ev) if *from == id => Some(ev.clone()),
            _ => None,
        })
        .collect()
}

/// Row 0 ("alice") spans local y in `[1, 2)` (row 0 of the header-offset
/// body); column 0 spans local x in `[0, 10)`. A click there selects row 0
/// and focuses column 0, the precondition every test below needs before
/// F2 can resolve a `(row, col)` to request an edit at.
fn select_alice_col0(driver: &mut TuiDriver<TableApp>) {
    driver.click(AREA.x + 2.0, AREA.y + 1.0);
}

#[test]
fn f2_requests_an_edit_seeded_with_the_cells_own_text() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    assert_eq!(driver.app().widget.selected_idx, Some(0));

    driver.press_named(NamedKey::F(2));
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditRequested { row: 0, col: 0 }),
        "F2 at the keyboard cursor requests an edit there"
    );
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| e.text.as_str()),
        Some("alice"),
        "the host seeds the edit with the cell's own current text"
    );
}

#[test]
fn typing_after_f2_edits_the_seeded_buffer() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));

    driver.type_char('X');
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| e.text.as_str()),
        Some("Xalice"),
        "typing inserts at the seeded caret (byte offset 0)"
    );
}

#[test]
fn enter_commits_the_edit_and_clears_it() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));
    driver.type_char('X');

    driver.press_named(NamedKey::Enter);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCommitted {
            row: 0,
            col: 0,
            text: "Xalice".into(),
        })
    );
    assert!(driver.app().widget.editing.is_none());
    assert_eq!(cell_text(&driver.app().widget, 0, 0), "Xalice");
}

#[test]
fn tab_also_commits_the_edit() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));
    driver.type_char('Y');

    driver.press_named(NamedKey::Tab);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCommitted {
            row: 0,
            col: 0,
            text: "Yalice".into(),
        })
    );
    assert!(driver.app().widget.editing.is_none());
}

#[test]
fn escape_cancels_the_edit_and_leaves_the_cell_unchanged() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));
    driver.press_named(NamedKey::Escape);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCancelled { row: 0, col: 0 })
    );
    assert!(driver.app().widget.editing.is_none());
    assert_eq!(
        cell_text(&driver.app().widget, 0, 0),
        "alice",
        "a cancelled edit leaves the cell's text untouched"
    );
}

#[test]
fn f2_with_no_selection_is_ignored() {
    let mut driver = driver();
    driver.press_named(NamedKey::F(2));
    assert!(
        !applied(&driver)
            .iter()
            .any(|e| matches!(e, DataTableEvent::CellEditRequested { .. })),
        "F2 with no row selected and no column cursor set must not request an edit"
    );
    assert!(driver.app().widget.editing.is_none());
}

#[test]
fn left_arrow_after_edit_moves_the_caret_without_losing_the_buffer() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));
    driver.type_char('X');
    assert_eq!(
        driver.app().widget.editing.as_deref().map(|e| e.cursor),
        Some(1),
        "typing 'X' at the seeded caret (offset 0) leaves it just past the inserted char"
    );

    driver.press_named(NamedKey::Left);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditChanged {
            row: 0,
            col: 0,
            edit: CellEditState {
                text: "Xalice".into(),
                cursor: 0,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "a caret-only move with no text change still reports CellEditChanged"
    );
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| (e.text.as_str(), e.cursor)),
        Some(("Xalice", 0)),
        "Left moves the caret back to the start without touching the buffer"
    );

    driver.type_char('Y');
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| e.text.as_str()),
        Some("YXalice"),
        "typing after Left inserts at the moved caret, proving it really moved"
    );
}

#[test]
fn plain_typing_with_no_active_edit_does_not_start_one() {
    let mut driver = driver();
    select_alice_col0(&mut driver);

    driver.type_char('b');
    assert!(
        driver.app().widget.editing.is_none(),
        "a plain character with no F2 request feeds the typeahead jump, not an edit"
    );
    assert!(!applied(&driver)
        .iter()
        .any(|e| matches!(e, DataTableEvent::CellEditStarted { .. })),);
}

/// A press anywhere other than the cell being edited is inert while an
/// edit is open: it neither moves the row/column cursor nor reaches
/// `handle_row_press`, so the eventual Enter still commits to the cell
/// F2 opened, not wherever the pointer last landed.
#[test]
fn a_press_elsewhere_during_an_edit_does_not_retarget_the_commit() {
    let mut driver = driver();
    select_alice_col0(&mut driver);
    driver.press_named(NamedKey::F(2));
    driver.type_char('X');
    let events_before_stray_press = applied(&driver).len();

    // Row 1 ("bob"), column 1 ("Size") — a different row and column from
    // the one being edited (row 0, column 0).
    driver.click(AREA.x + 12.0, AREA.y + 2.0);
    assert_eq!(
        applied(&driver).len(),
        events_before_stray_press,
        "a press outside the cell being edited reports no event at all"
    );
    assert_eq!(
        driver.app().widget.selected_idx,
        Some(0),
        "the selection stays on the row being edited; the stray press is inert"
    );

    driver.press_named(NamedKey::Enter);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCommitted {
            row: 0,
            col: 0,
            text: "Xalice".into(),
        }),
        "the commit still targets the cell the edit was opened on, not the stray press"
    );
}

/// A windowed table's loaded rows are a slice of a much larger
/// collection, laid out at band offset `0` and rebased back to the
/// absolute index on the way out (`row_window::band_relative` /
/// `ItemsWindow`'s own doc). `current_idx`/`handle_row_press`, which
/// `F2` and the commit both go through, resolve against that absolute
/// index the same as an unwindowed table's — a click on the loaded slice
/// must still open, and commit, the edit on the real row, not the
/// band-local one.
#[test]
fn a_windowed_table_edits_the_absolute_row_not_the_band_local_one() {
    const TOTAL: usize = 20;
    const WINDOW_START: usize = 5;

    let windowed = DataTable {
        rows: (WINDOW_START..WINDOW_START + 4)
            .map(|abs| row(&format!("r{abs}"), "0"))
            .collect(),
        scroll_offset: WINDOW_START,
        items_window: Some(ItemsWindow::new(WINDOW_START, TOTAL)),
        ..table()
    };
    let mut driver = one_widget::driver(windowed, AREA, 20, 5, apply as Apply<DataTable>);

    // Local body row 2 (0-indexed, below the header row) is absolute row
    // `WINDOW_START + 2` — the third row of the loaded slice.
    let target = WINDOW_START + 2;
    driver.click(AREA.x + 2.0, AREA.y + 3.0);
    assert_eq!(
        driver.app().widget.selected_idx,
        Some(target),
        "the click resolves to the absolute row, not its band-local position"
    );

    driver.press_named(NamedKey::F(2));
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditRequested {
            row: target,
            col: 0
        }),
        "F2 requests an edit on the absolute row the click selected"
    );

    driver.type_char('!');
    driver.press_named(NamedKey::Enter);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCommitted {
            row: target,
            col: 0,
            text: format!("!r{target}"),
        }),
        "the commit lands on the absolute row the edit was opened on"
    );
}

/// A double-click self-seeds an edit at the clicked cell with no
/// `CellEditRequested` round trip — the mouse already knows both the
/// cell and, through its own `x`, where in the text the caret should
/// land. Row 0 ("alice") spans local y in `[1, 2)`; column 0 spans local
/// x in `[0, 10)`; a double-click at `x == 2` lands two characters in
/// (`"al|ice"`).
#[test]
fn double_click_self_seeds_an_edit_at_the_clicked_cell_and_caret() {
    let mut driver = driver();
    driver.double_click(AREA.x + 2.0, AREA.y + 1.0);

    assert!(
        applied(&driver).contains(&DataTableEvent::CellEditStarted {
            row: 0,
            col: 0,
            edit: CellEditState {
                text: "alice".into(),
                cursor: 2,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "a double-click self-seeds the edit with the cell's own text and the clicked caret: {:?}",
        applied(&driver)
    );
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| (e.text.as_str(), e.cursor)),
        Some(("alice", 2))
    );
}

/// A double-click still reports the row as double-clicked too — the two
/// meanings ("open this row" and "edit this cell") are independent, not
/// alternatives, so a host that only listens for one of them keeps
/// working unchanged.
#[test]
fn double_click_also_still_reports_row_double_clicked() {
    let mut driver = driver();
    driver.double_click(AREA.x + 2.0, AREA.y + 1.0);

    let events = applied(&driver);
    assert!(
        events.contains(&DataTableEvent::RowDoubleClicked { idx: 0 }),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, DataTableEvent::CellEditStarted { .. })),
        "{events:?}"
    );
}

/// Typing after a double-click edits the self-seeded buffer at the
/// clicked caret, exactly as typing after F2's seeded buffer does.
#[test]
fn typing_after_a_double_click_edits_the_seeded_buffer() {
    let mut driver = driver();
    driver.double_click(AREA.x + 2.0, AREA.y + 1.0);

    driver.type_char('X');
    assert_eq!(
        driver
            .app()
            .widget
            .editing
            .as_deref()
            .map(|e| e.text.as_str()),
        Some("alXice"),
        "typing inserts at the clicked caret (byte offset 2)"
    );

    driver.press_named(NamedKey::Enter);
    assert_eq!(
        applied(&driver).last(),
        Some(&DataTableEvent::CellEditCommitted {
            row: 0,
            col: 0,
            text: "alXice".into(),
        })
    );
}

/// A double-click on a row of a table with no columns at all resolves a
/// row ([`DataTableLayout::hit_test`] only needs `y`) but
/// [`DataTableLayout::column_hit`] answers `None` for every `x` (nothing
/// to iterate), so it self-seeds no edit. Mirrors
/// [`f2_with_no_selection_is_ignored`]'s guard for the keyboard path —
/// the same `col: None` no-op [`Self::focus_column`] already has.
#[test]
fn double_click_with_no_columns_starts_no_edit() {
    let columnless = DataTable {
        columns: vec![],
        ..table()
    };
    let mut driver = one_widget::driver(columnless, AREA, 20, 5, apply as Apply<DataTable>);
    driver.double_click(AREA.x + 2.0, AREA.y + 1.0);

    assert!(
        applied(&driver)
            .iter()
            .any(|e| matches!(e, DataTableEvent::RowDoubleClicked { idx: 0 })),
        "the row event still fires: {:?}",
        applied(&driver)
    );
    assert!(
        !applied(&driver)
            .iter()
            .any(|e| matches!(e, DataTableEvent::CellEditStarted { .. })),
        "{:?}",
        applied(&driver)
    );
}

/// `cell_padding_x` insets a cell's painted text by whole cells
/// (`DataTable::padding_cells`) — the same inset
/// `paint_cells::padded_usable` adds to `col_x` for both the edit buffer
/// and the non-edit cell text. A double-click must place the caret under
/// the glyph the pointer landed on, not `padding_cells()` cells to its
/// right: with a 1-cell pad, column 0's text starts at local x `1`
/// instead of `0`, so a click at local x `3` (two cells past the text
/// start) still lands at caret `2` (`"al|ice"`), exactly where
/// [`double_click_self_seeds_an_edit_at_the_clicked_cell_and_caret`]'s
/// unpadded click at x `2` landed.
#[test]
fn double_click_accounts_for_cell_padding_when_placing_the_caret() {
    let padded = DataTable {
        cell_padding_x: Some(1.0),
        ..table()
    };
    let mut driver = one_widget::driver(padded, AREA, 20, 5, apply as Apply<DataTable>);
    driver.double_click(AREA.x + 3.0, AREA.y + 1.0);

    assert!(
        applied(&driver).contains(&DataTableEvent::CellEditStarted {
            row: 0,
            col: 0,
            edit: CellEditState {
                text: "alice".into(),
                cursor: 2,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "a 1-cell pad shifts the click target right by one cell too, so the caret still \
         lands under the pointer rather than one char further right: {:?}",
        applied(&driver)
    );
}

/// A windowed table's double-click self-seeds the edit on the absolute
/// row, reading its text from the loaded band — the mouse counterpart to
/// [`a_windowed_table_edits_the_absolute_row_not_the_band_local_one`]'s
/// F2 coverage.
#[test]
fn a_windowed_table_double_click_self_seeds_the_absolute_row() {
    const TOTAL: usize = 20;
    const WINDOW_START: usize = 5;

    let windowed = DataTable {
        rows: (WINDOW_START..WINDOW_START + 4)
            .map(|abs| row(&format!("r{abs}"), "0"))
            .collect(),
        scroll_offset: WINDOW_START,
        items_window: Some(ItemsWindow::new(WINDOW_START, TOTAL)),
        ..table()
    };
    let mut driver = one_widget::driver(windowed, AREA, 20, 5, apply as Apply<DataTable>);

    // Local body row 2 (below the header row) is absolute row
    // `WINDOW_START + 2` — the third row of the loaded slice.
    let target = WINDOW_START + 2;
    driver.double_click(AREA.x + 2.0, AREA.y + 3.0);

    assert!(
        applied(&driver).contains(&DataTableEvent::CellEditStarted {
            row: target,
            col: 0,
            edit: CellEditState {
                text: format!("r{target}"),
                cursor: 2,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "the double-click self-seeds the edit on the absolute row, not the band-local one: {:?}",
        applied(&driver)
    );
}
