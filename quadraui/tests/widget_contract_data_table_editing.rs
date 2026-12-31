#![cfg(feature = "tui")]
//! Black-box coverage for `DataTable`'s keyboard-triggered inline cell
//! edit: F2 at the keyboard cursor asks for an edit
//! (`DataTableEvent::CellEditRequested`), typing edits the buffer
//! (`CellEditChanged`), Enter/Tab commit (`CellEditCommitted`), Escape
//! cancels (`CellEditCancelled`) — driven through the real
//! `event -> handle -> render` path (`FrameTree` + `Surface::Widget`), the
//! same way `tests/tui_widgets_a/widget_contract_cell_grid_editing.rs`
//! covers `CellGrid`'s own inline edit.

#[path = "common/one_widget.rs"]
mod one_widget;

use one_widget::{Apply, OneWidgetApp};
use quadraui::primitives::cell_grid::CellEditState;
use quadraui::tui::testing::TuiDriver;
use quadraui::{
    Column, ColumnAlign, ColumnWidth, DataRow, DataTable, DataTableEvent, NamedKey, Rect,
    StyledText, UiEvent, WidgetId,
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

/// A plain text of the cell at `(row, col)` — the seed a
/// `CellEditRequested` answer uses, same convention
/// `CellGridEvent::CellEditRequested`'s own host answers with.
fn cell_text(table: &DataTable, row: usize, col: usize) -> String {
    table.rows[row].cells[col]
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
        DataTableEvent::CellEditChanged { edit, .. } => {
            table.editing = Some(Box::new(edit.clone()));
        }
        DataTableEvent::CellEditCommitted { row, col, text } => {
            table.rows[*row].cells[*col] = StyledText::plain(text.clone());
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
