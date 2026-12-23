#![cfg(feature = "tui")]
//! Black-box coverage for [`CellGrid::edit_keymap`] — the inline editor
//! driven through a `quadraui-editor` [`CellEditKeymap`] instead of the
//! grid's own bespoke single-line editor — driven through the real
//! `event -> handle -> render` path the same way
//! `tests/cell_grid_interactive_driver.rs` does.
//!
//! The host-intercept contract itself ([`CellGrid::insert_bypassing_keymap`]/
//! [`CellGrid::edit_keymap_has_pending_input`]) is only reachable by a
//! host that owns [`CellGridState`] directly — see those methods' own
//! doc — so [`a_host_intercepted_key_leaves_the_vim_engine_consistent`]
//! below drives `CellGrid::handle` directly, the same "hand-rolled
//! dispatch" pattern `examples/common/cell_grid_demo.rs` uses, rather
//! than through [`quadraui::tui::testing::TuiDriver`].

use quadraui::primitive::{LayoutCtx, Units};
use quadraui::primitives::cell_grid::{CellEditKeymap, CellEditState};
use quadraui::{
    AppLogic, Backend, Cell, CellEditMode, CellGrid, CellGridEvent, CellGridState, DrawsPrimitives,
    EventCx, EventHost, FrameTree, Handled, Interactive, Key, Modifiers, NamedKey, PointerShape,
    Primitive, Reaction, Rect, RoutedEvent, UiEvent, WidgetId,
};

const GRID_RECT: Rect = Rect::new(0.0, 0.0, 40.0, 10.0);

/// Minimal `AppLogic` wiring one vim-keymap `CellGrid` through the
/// generic `Interactive`/`FrameTree` routing engine — see
/// `tests/cell_grid_interactive_driver.rs`'s own `CellGridDriverApp`,
/// which this mirrors with `edit_keymap` turned on.
struct KeymapGridApp {
    id: WidgetId,
    grid: CellGrid,
    commits: Vec<String>,
}

impl KeymapGridApp {
    fn new() -> Self {
        let id = WidgetId::new("grid:keymap");
        let mut grid = CellGrid::new(id);
        grid.row_count = 4;
        grid.col_count = 2;
        grid.default_col_width = 10.0;
        // No headers, so every cell's screen rect is exact arithmetic
        // (`col * 10`, `row * 1`) — the stale-session/paste/click
        // regression tests below click a specific character inside the
        // cell being edited and need its on-screen column to start at
        // exactly `col * default_col_width`.
        grid.show_row_headers = false;
        grid.show_col_headers = false;
        grid.cells = vec![
            vec![Cell::plain("hello"), Cell::plain("b0")],
            vec![Cell::plain("a1"), Cell::plain("b1")],
            vec![Cell::plain("a2"), Cell::plain("b2")],
            vec![Cell::plain("a3"), Cell::plain("b3")],
        ];
        grid.edit_keymap = Some(CellEditKeymap::Vim);
        Self {
            id,
            grid,
            commits: Vec::new(),
        }
    }
}

impl AppLogic for KeymapGridApp {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        DrawsPrimitives::draw_primitive(backend, GRID_RECT, &self.grid);
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let mut tree = FrameTree::new();
        tree.push(self.id, GRID_RECT, Box::new(self.grid.clone()));
        tree
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        let UiEvent::CellGrid(id, cell_event) = &event else {
            return Reaction::Continue;
        };
        if *id != self.id {
            return Reaction::Continue;
        }
        self.grid.has_focus = true;
        match cell_event {
            CellGridEvent::Navigated { cursor, .. } => {
                self.grid.cursor = *cursor;
            }
            CellGridEvent::CellEditRequested { row, col } => {
                let text = self
                    .grid
                    .cells
                    .get(*row)
                    .and_then(|r| r.get(*col))
                    .map(|c| c.text.clone())
                    .unwrap_or_default();
                let cursor = text.len();
                self.grid.editing = Some(CellEditState {
                    text,
                    cursor,
                    selection_anchor: None,
                    placeholder: None,
                });
                self.grid.edit_mode = CellEditMode::Edit;
            }
            CellGridEvent::CellEditStarted { edit, .. }
            | CellGridEvent::CellEditChanged { edit, .. } => {
                self.grid.editing = Some(edit.clone());
            }
            CellGridEvent::CellEditCommitted { row, col, text } => {
                if let Some(cell) = self.grid.cells.get_mut(*row).and_then(|r| r.get_mut(*col)) {
                    cell.text = text.clone();
                }
                self.commits.push(text.clone());
                self.grid.editing = None;
                self.grid.edit_mode = CellEditMode::Enter;
            }
            CellGridEvent::CellEditCancelled { .. } => {
                self.grid.editing = None;
                self.grid.edit_mode = CellEditMode::Enter;
            }
            _ => {}
        }
        Reaction::Redraw
    }
}

use quadraui::tui::testing::TuiDriver;

#[test]
fn f2_then_a_appends_and_typing_edits_the_cell_through_the_vim_keymap() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);

    driver.press_named(NamedKey::F(2));
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello")
    );

    // Fresh vim session starts in Normal; `a` appends after the caret
    // (placed at the end of the seeded text), then types.
    driver.type_char('a');
    driver.type_char('!');
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello!")
    );
}

#[test]
fn a_single_escape_from_insert_goes_to_normal_without_cancelling() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));

    driver.type_char('a');
    driver.type_char('!');
    driver.press_named(NamedKey::Escape);

    // Still editing — the first Escape only left Insert for Normal.
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello!")
    );

    // A second Escape, with nothing left to step back out of, cancels.
    driver.press_named(NamedKey::Escape);
    assert!(driver.app().grid.editing.is_none());
    assert_eq!(driver.app().grid.cells[0][0].text, "hello");
}

#[test]
fn enter_commits_the_vim_edited_text() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));

    driver.type_char('a');
    driver.type_char('!');
    driver.press_named(NamedKey::Enter);

    assert!(driver.app().grid.editing.is_none());
    assert_eq!(driver.app().grid.cells[0][0].text, "hello!");
    assert_eq!(driver.app().commits, vec!["hello!".to_string()]);
}

#[test]
fn cw_changes_a_word_inside_the_cell_through_the_real_routing_engine() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));
    // Normal mode: `0` moves to column 0, `cw` changes the one word.
    driver.type_char('0');
    driver.type_char('c');
    driver.type_char('w');
    driver.type_char('h');
    driver.type_char('i');
    driver.press_named(NamedKey::Enter);

    assert_eq!(driver.app().grid.cells[0][0].text, "hi");
}

// ── Stale-session regressions ───────────────────────────────────────

/// Reproduces the exact corruption scenario a stale [`KeymapEditSlot`]
/// allowed: the host reverts a buffer on its own (a cancel it drove
/// itself, not through [`CellGridEvent::CellEditCancelled`]), leaving the
/// vim session for that cell alive and still mid-Insert with the
/// *old*, longer buffer. The very next key must not resurrect that old
/// buffer — it must see the host's reverted text instead.
#[test]
fn a_hosts_own_revert_is_not_overwritten_by_the_stale_session() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));

    // `a` appends after the caret, then "abc" — the vim session is now
    // mid-Insert with "helloabc".
    driver.type_char('a');
    driver.type_char('a');
    driver.type_char('b');
    driver.type_char('c');
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("helloabc")
    );

    // The host reverts the edit by itself — no `CellEditCancelled`/
    // `CellEditChanged` ever reaches this widget, so its own commit/
    // cancel arms never run. `Self::editing` is the app's to set at any
    // time (the module doc says so); the stale vim session has no way
    // to find out.
    driver.app_mut().grid.editing = Some(CellEditState {
        text: "hello".to_string(),
        cursor: 5,
        selection_anchor: None,
        placeholder: None,
    });

    // The next key must operate on the host's "hello", not resurrect the
    // stale session's "helloabc".
    driver.press_named(NamedKey::Escape);
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello"),
        "a stale vim session must not overwrite the host's own revert"
    );
}

/// A commit ends the edit, so a later `F2` on the *same* cell must start
/// a fresh vim session — not resume whatever mode the previous edit's
/// session was left in.
#[test]
fn committing_then_reediting_the_same_cell_starts_a_fresh_vim_session() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));

    // `a!` then Enter: commits "hello!" and moves to (1, 0), leaving the
    // (0, 0) session — pre-fix — alive in Insert.
    driver.type_char('a');
    driver.type_char('!');
    driver.press_named(NamedKey::Enter);
    assert_eq!(driver.app().grid.cells[0][0].text, "hello!");

    driver.press_named(NamedKey::Up);
    driver.press_named(NamedKey::F(2));
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello!")
    );

    // A fresh session starts in Normal: `i` enters Insert rather than
    // typing a literal `i`, so only the `x` that follows lands in the
    // buffer.
    driver.type_char('i');
    driver.type_char('x');
    driver.press_named(NamedKey::Escape);
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("hello!x"),
        "a stale Insert-mode session would type the `i` literally instead of entering Insert"
    );
}

/// A pasted [`UiEvent::ClipboardPaste`] reaches this widget as a
/// [`RoutedEvent::Text`] (`compose/widget_host.rs`'s translation — see
/// `handle_event`'s own doc), which goes through the grid's bespoke
/// flat-value editor, not the vim session. Driven by direct
/// `CellGrid::handle` calls, the same "hand-rolled dispatch" pattern as
/// [`a_host_intercepted_key_leaves_the_vim_engine_consistent`], since
/// `TuiDriver`'s own routing never delivers a raw `ClipboardPaste` to a
/// widget that (like this one) doesn't go through the `quadraui::app`
/// layer. The next vim key must still see the pasted text, not the
/// session's buffer from before the paste.
#[test]
fn a_pasted_clipboard_text_survives_the_next_vim_key() {
    let id = WidgetId::new("grid:paste");
    let mut grid = CellGrid::new(id);
    grid.row_count = 1;
    grid.col_count = 1;
    grid.cells = vec![vec![Cell::plain("hello")]];
    grid.edit_keymap = Some(CellEditKeymap::Vim);
    grid.has_focus = true;
    grid.edit_mode = CellEditMode::Edit;
    grid.editing = Some(CellEditState {
        text: "hello".to_string(),
        cursor: 5,
        selection_anchor: None,
        placeholder: None,
    });

    let mut state = CellGridState::default();
    let ctx = LayoutCtx::new(16.0, 8.0, false);
    let layout = Primitive::layout(&grid, &ctx, GRID_RECT);

    let send = |grid: &CellGrid,
                state: &mut CellGridState,
                event: RoutedEvent|
     -> Handled<CellGridEvent> {
        let mut host = NullHost {
            emitted: Vec::new(),
        };
        let mut cx = EventCx::new(grid.id, &mut host);
        grid.handle(state, &event, &layout, &mut cx)
    };
    let send_key = |grid: &CellGrid, state: &mut CellGridState, key: Key| {
        send(
            grid,
            state,
            RoutedEvent::Key(quadraui::KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            }),
        )
    };

    // `0`: Normal mode, caret to column 0 — opens the vim session.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send_key(&grid, &mut state, Key::Char('0'))
    {
        grid.editing = Some(edit);
    }

    // The paste — not a vim key at all — goes through the bespoke editor.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, RoutedEvent::Text("XY".to_string()))
    {
        grid.editing = Some(edit);
    } else {
        panic!("expected the paste to report a changed edit");
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "XYhello");

    // `x` deletes the character under the caret — the one right after
    // the pasted "XY", if the vim session resynced to the paste.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send_key(&grid, &mut state, Key::Char('x'))
    {
        grid.editing = Some(edit);
    }
    assert_eq!(
        grid.editing.as_ref().unwrap().text,
        "XYello",
        "a stale vim session ignoring the paste would delete the pasted text's own first character instead"
    );
}

/// A pointer click inside the cell being edited places the caret through
/// the same bespoke editor the paste above goes through — the next vim
/// key must honor that caret, not the vim session's own last-known one.
#[test]
fn a_click_placed_caret_is_honored_by_the_next_vim_key() {
    let mut driver = TuiDriver::new(KeymapGridApp::new(), 60, 15);
    let (x, y) = driver.find("hello").expect("cell (0,0) visible");
    driver.click(x, y);
    driver.press_named(NamedKey::F(2));

    // `0`: Normal mode, caret to column 0 — opens the vim session there.
    driver.type_char('0');

    // Column 0 starts at local x = 0 (headers are off — see
    // `KeymapGridApp::new`); clicking at x = 3.5 lands the caret at
    // character offset 3, the second `l` of "hello".
    driver.click(3.5, 0.5);
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.cursor),
        Some(3)
    );

    // `x` deletes the character under the caret.
    driver.type_char('x');
    assert_eq!(
        driver.app().grid.editing.as_ref().map(|e| e.text.as_str()),
        Some("helo"),
        "a stale vim session ignoring the click would delete at column 0 instead, giving \"ello\""
    );
}

// ── Host key-intercept contract ───────────────────────────────────────

/// [`EventHost`] impl for the direct `CellGrid::handle` calls below —
/// see `examples/common/cell_grid_demo.rs`'s own `DemoHost`, which this
/// mirrors; nothing in these tests needs anything but [`EventHost::emit`].
struct NullHost {
    emitted: Vec<UiEvent>,
}

impl EventHost for NullHost {
    fn is_focused(&self, _id: &WidgetId, _sub: Option<quadraui::interactive::SubTarget>) -> bool {
        true
    }

    fn request_focus(&mut self, _id: &WidgetId, _sub: Option<quadraui::interactive::SubTarget>) {}

    fn capture_pointer(&mut self, _id: &WidgetId) {}

    fn release_pointer(&mut self) {}

    fn set_cursor(&mut self, _cursor: PointerShape) {}

    fn request_redraw(&mut self) {}

    fn emit(&mut self, event: UiEvent) {
        self.emitted.push(event);
    }

    fn units(&self) -> Units {
        Units::Cells
    }
}

/// quadracalc's own scenario: a formula bar (here, a cell in `Edit`
/// mode) mid-chord with `d` pending when its "point mode" wants to
/// intercept an arrow key and insert a cell reference instead of
/// handing the key to the vim keymap. Demonstrates the host checks
/// [`CellGrid::edit_keymap_has_pending_input`] first (and finds it must
/// *not* intercept), then, once the chord resolves, that
/// [`CellGrid::insert_bypassing_keymap`] leaves the vim engine's own
/// mode/pending state exactly as if the intercepted key had never been
/// pressed.
#[test]
fn a_host_intercepted_key_leaves_the_vim_engine_consistent() {
    let id = WidgetId::new("grid:point-mode");
    let mut grid = CellGrid::new(id);
    grid.row_count = 1;
    grid.col_count = 1;
    grid.cells = vec![vec![Cell::plain("")]];
    grid.edit_keymap = Some(CellEditKeymap::Vim);
    grid.has_focus = true;
    grid.edit_mode = CellEditMode::Edit;
    grid.editing = Some(CellEditState {
        text: String::new(),
        cursor: 0,
        selection_anchor: None,
        placeholder: None,
    });

    let mut state = CellGridState::default();
    let ctx = LayoutCtx::new(16.0, 8.0, false);
    let layout = Primitive::layout(&grid, &ctx, GRID_RECT);

    let send = |grid: &CellGrid, state: &mut CellGridState, key: Key| -> Handled<CellGridEvent> {
        let mut host = NullHost {
            emitted: Vec::new(),
        };
        let mut cx = EventCx::new(grid.id, &mut host);
        grid.handle(
            state,
            &RoutedEvent::Key(quadraui::KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        )
    };

    // Enter Insert, type "=" — the start of a formula.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('i'))
    {
        grid.editing = Some(edit);
    }
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('='))
    {
        grid.editing = Some(edit);
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=");

    // Still Insert mode, no pending chord — safe to intercept, so the
    // host inserts a cell reference directly rather than calling
    // `handle` with the arrow key at all.
    assert!(!grid.edit_keymap_has_pending_input(&state));
    let edit = grid.editing.clone().unwrap();
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        grid.insert_bypassing_keymap(&edit, "A1", &mut state)
    {
        grid.editing = Some(edit);
    } else {
        panic!("expected insert_bypassing_keymap to report a changed edit");
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=A1");

    // The keymap never saw that arrow key: typing continues right where
    // the host left it, in the same Insert session — no pending state
    // was consumed or desynced by the intercepted key.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('+'))
    {
        grid.editing = Some(edit);
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=A1+");
}

/// quadracalc's point mode again, but dragging to *extend* a reference it
/// already inserted rather than placing a fresh one: the caret has moved
/// on, so [`CellGrid::insert_bypassing_keymap`] (always the current
/// selection/caret) can't reach the earlier span, but
/// [`CellGrid::replace_range_bypassing_keymap`] does by naming its exact
/// byte range. Also exercises [`CellGrid::edit_keymap_mode_label`], the
/// public read of the session's vim mode a formula bar would show next
/// to it.
#[test]
fn a_host_replaces_an_earlier_reference_by_explicit_range_and_reads_the_mode_label() {
    let id = WidgetId::new("grid:point-mode-range");
    let mut grid = CellGrid::new(id);
    grid.row_count = 1;
    grid.col_count = 1;
    grid.cells = vec![vec![Cell::plain("")]];
    grid.edit_keymap = Some(CellEditKeymap::Vim);
    grid.has_focus = true;
    grid.edit_mode = CellEditMode::Edit;
    grid.editing = Some(CellEditState {
        text: String::new(),
        cursor: 0,
        selection_anchor: None,
        placeholder: None,
    });

    let mut state = CellGridState::default();
    let ctx = LayoutCtx::new(16.0, 8.0, false);
    let layout = Primitive::layout(&grid, &ctx, GRID_RECT);

    let send = |grid: &CellGrid, state: &mut CellGridState, key: Key| -> Handled<CellGridEvent> {
        let mut host = NullHost {
            emitted: Vec::new(),
        };
        let mut cx = EventCx::new(grid.id, &mut host);
        grid.handle(
            state,
            &RoutedEvent::Key(quadraui::KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            }),
            &layout,
            &mut cx,
        )
    };

    // Enter Insert, type "=" — no session exists before the first key, so
    // the mode label reads empty.
    assert_eq!(grid.edit_keymap_mode_label(&state), "");
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('i'))
    {
        grid.editing = Some(edit);
    }
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('='))
    {
        grid.editing = Some(edit);
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=");
    assert!(!grid.edit_keymap_mode_label(&state).is_empty());

    // The host inserts a first reference, same as the plain-insert test.
    let edit = grid.editing.clone().unwrap();
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        grid.insert_bypassing_keymap(&edit, "A1", &mut state)
    {
        grid.editing = Some(edit);
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=A1");

    // The caret has moved on (typing "+" after the reference), so the
    // current selection is no longer the reference's own span.
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        send(&grid, &mut state, Key::Char('+'))
    {
        grid.editing = Some(edit);
    } else {
        panic!("expected '+' to change the buffer");
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=A1+");

    // Extending the drag now replaces the *earlier* "A1" span (byte
    // range 1..3) by explicit range, leaving the "+" the host could never
    // have named through `insert_bypassing_keymap`'s selection-only API.
    let edit = grid.editing.clone().unwrap();
    if let Handled::Event(CellGridEvent::CellEditChanged { edit, .. }) =
        grid.replace_range_bypassing_keymap(&edit, 1..3, "A1:B2", &mut state)
    {
        grid.editing = Some(edit);
    } else {
        panic!("expected replace_range_bypassing_keymap to report a changed edit");
    }
    assert_eq!(grid.editing.as_ref().unwrap().text, "=A1:B2+");
}
