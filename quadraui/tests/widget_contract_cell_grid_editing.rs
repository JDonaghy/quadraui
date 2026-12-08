#![cfg(feature = "tui")]
//! Black-box coverage for `CellGrid::edit_on_click` and
//! `CellKind::Checkbox` — click-to-edit and a checkbox cell kind, driven
//! through the real `event -> handle -> render` path the same way
//! `tests/cell_grid_interactive_driver.rs` does, rather than a direct
//! `CellGrid::handle` call that would skip the routing engine (click-to-
//! focus, hit-test) entirely.
//!
//! The sheet has no row/column headers and a fixed 8-cell-wide column, so
//! every cell's screen rect is exact arithmetic (`col * 8`, `row * 1`)
//! rather than a `find()` guess — needed to assert the inline edit's
//! caret lands at the *clicked* character, not just "an edit started".

use quadraui::primitives::cell_grid::CellEditState;
use quadraui::{
    AppLogic, Backend, Cell, CellGrid, CellGridEvent, CellKind, FrameTree, MouseButton, NamedKey,
    Reaction, Rect, UiEvent, WidgetId,
};

const AREA: Rect = Rect::new(0.0, 0.0, 16.0, 3.0);

/// A 2-column, 3-row sheet: column 0 holds plain names, column 1 holds a
/// checkbox per row — a tiny Bruno/VS Code "enabled" params table.
struct ParamsApp {
    id: WidgetId,
    grid: CellGrid,
    /// Every `CellGrid` event this app's `handle` was given, newest last
    /// — lets a test assert *which* event fired without hand-rolling its
    /// own recording `Interactive::handle` call.
    log: Vec<CellGridEvent>,
}

impl ParamsApp {
    fn new(edit_on_click: bool) -> Self {
        let id = WidgetId::new("grid:params");
        let mut grid = CellGrid::new(id);
        grid.row_count = 3;
        grid.col_count = 2;
        grid.col_width = Some(8.0);
        grid.row_height = Some(1.0);
        grid.show_row_headers = false;
        grid.show_col_headers = false;
        grid.has_focus = false;
        grid.edit_on_click = edit_on_click;
        grid.cells = vec![
            vec![Cell::plain("alice"), Cell::checkbox(false)],
            vec![Cell::plain("bob"), Cell::checkbox(true)],
            vec![Cell::plain("carol"), Cell::checkbox(false)],
        ];
        Self {
            id,
            grid,
            log: Vec::new(),
        }
    }
}

impl AppLogic for ParamsApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let mut frame = quadraui::ScreenLayout::new();
        frame.push(quadraui::Surface::Widget {
            rect: AREA,
            widget: Box::new(self.grid.clone()),
        });
        frame.draw(backend);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.id, AREA, Box::new(self.grid.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::CellGrid(id, cell_event) = &event else {
            return Reaction::Continue;
        };
        if *id != self.id {
            return Reaction::Continue;
        }
        self.log.push(cell_event.clone());
        // A routed `CellGrid` event implies click-to-focus already ran.
        self.grid.has_focus = true;
        match cell_event {
            CellGridEvent::Navigated {
                cursor,
                selection_anchor,
                row_scroll,
                col_scroll,
            } => {
                self.grid.cursor = *cursor;
                self.grid.selection_anchor = *selection_anchor;
                self.grid.row_scroll = *row_scroll;
                self.grid.col_scroll = *col_scroll;
            }
            CellGridEvent::CellEditStarted { edit, .. }
            | CellGridEvent::CellEditChanged { edit, .. } => {
                self.grid.editing = Some(edit.clone());
            }
            CellGridEvent::CellEditCommitted { row, col, text } => {
                if let Some(cell) = self.grid.cells.get_mut(*row).and_then(|r| r.get_mut(*col)) {
                    cell.text = text.clone();
                }
                self.grid.editing = None;
            }
            CellGridEvent::CellEditCancelled { .. } => {
                self.grid.editing = None;
            }
            CellGridEvent::CellToggled { row, col, checked } => {
                if let Some(cell) = self.grid.cells.get_mut(*row).and_then(|r| r.get_mut(*col)) {
                    cell.kind = CellKind::Checkbox { checked: *checked };
                }
            }
            _ => {}
        }
        Reaction::Redraw
    }
}

/// Checked state of the checkbox at `(row, col)`, for assertions —
/// panics if that cell isn't a checkbox.
fn checked_at(app: &ParamsApp, row: usize, col: usize) -> bool {
    match app.grid.cells[row][col].kind {
        CellKind::Checkbox { checked } => checked,
        _ => panic!("cell ({row}, {col}) is not a checkbox"),
    }
}

// ── edit_on_click ────────────────────────────────────────────────────

#[test]
fn edit_on_click_a_click_on_a_text_cell_starts_an_edit_and_typing_edits_it() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(true), 20, 5);

    // Column 0 spans local x in [0, 8); clicking at x=2 inside "alice"
    // lands the caret after the 2nd character ("al|ice").
    driver.click(2.0, 0.0);
    assert_eq!(
        driver.app().log.last(),
        Some(&CellGridEvent::CellEditStarted {
            row: 0,
            col: 0,
            edit: CellEditState {
                text: "alice".into(),
                cursor: 2,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "a click with edit_on_click set starts an edit at the clicked position"
    );
    assert_eq!(driver.app().grid.cursor, (0, 0));

    driver.type_char('X');
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("alXice"),
        "typing edits the cell the click started editing"
    );

    driver.press_named(NamedKey::Enter);
    assert!(driver.app().grid.editing.is_none());
    assert_eq!(driver.app().grid.cells[0][0].text, "alXice");
}

#[test]
fn default_behaviour_with_no_edit_on_click_a_click_only_navigates() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(false), 20, 5);

    driver.click(2.0, 0.0);
    assert_eq!(driver.app().grid.cursor, (0, 0));
    assert!(
        driver.app().grid.editing.is_none(),
        "a plain click must not start an edit when edit_on_click is unset"
    );
    assert!(
        !driver
            .app()
            .log
            .iter()
            .any(|e| matches!(e, CellGridEvent::CellEditStarted { .. })),
        "no CellEditStarted without edit_on_click"
    );
}

#[test]
fn a_double_click_starts_an_edit_regardless_of_edit_on_click() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(false), 20, 5);

    // Row 1 ("bob") is local y in [1, 2); click at x=1 lands after the
    // 1st character ("b|ob").
    driver.double_click(1.0, 1.0);
    assert_eq!(
        driver.app().log.last(),
        Some(&CellGridEvent::CellEditStarted {
            row: 1,
            col: 0,
            edit: CellEditState {
                text: "bob".into(),
                cursor: 1,
                selection_anchor: None,
                placeholder: None,
            },
        }),
        "a double-click starts an edit even with edit_on_click unset"
    );
}

// ── CellKind::Checkbox ───────────────────────────────────────────────

#[test]
fn a_click_on_a_checkbox_cell_toggles_it_and_starts_no_edit() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(true), 20, 5);

    // Column 1 spans local x in [8, 16) — row 0's checkbox starts `false`.
    driver.click(9.0, 0.0);
    assert_eq!(
        driver.app().log.last(),
        Some(&CellGridEvent::CellToggled {
            row: 0,
            col: 1,
            checked: true,
        })
    );
    assert!(checked_at(driver.app(), 0, 1));
    assert!(
        driver.app().grid.editing.is_none(),
        "edit_on_click must never start an edit on a checkbox cell"
    );
    assert_eq!(
        driver.app().grid.cursor,
        (0, 1),
        "the click still moves the cursor there"
    );

    // Clicking it again flips it back.
    driver.click(9.0, 0.0);
    assert!(!checked_at(driver.app(), 0, 1));
}

#[test]
fn space_toggles_the_cursors_own_checkbox_cell() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(false), 20, 5);

    // Row 1's checkbox starts `true`; clicking it moves the cursor there
    // and flips it to `false`.
    driver.click(9.0, 1.0);
    assert!(!checked_at(driver.app(), 1, 1));

    driver.type_char(' ');
    assert!(
        checked_at(driver.app(), 1, 1),
        "Space toggles the checkbox under the cursor"
    );
    assert_eq!(
        driver.app().log.last(),
        Some(&CellGridEvent::CellToggled {
            row: 1,
            col: 1,
            checked: true,
        })
    );

    driver.type_char(' ');
    assert!(!checked_at(driver.app(), 1, 1), "Space toggles back");
}

// ── CellClicked ──────────────────────────────────────────────────────

#[test]
fn every_body_click_also_reports_cell_clicked() {
    let mut driver = quadraui::tui::testing::TuiDriver::new(ParamsApp::new(false), 20, 5);

    driver.click(2.0, 2.0);
    assert!(
        driver.app().log.iter().any(|e| matches!(
            e,
            CellGridEvent::CellClicked {
                row: 2,
                col: 0,
                button: MouseButton::Left,
            }
        )),
        "a plain navigating click still reports CellClicked: {:?}",
        driver.app().log
    );
}
