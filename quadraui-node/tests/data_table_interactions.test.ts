// Black-box coverage for `DataTable`/`ListView` double-click vs single-click
// event parity: a single click on a `DataTable` row synthesizes
// `DataTableEvent::RowSelected` (select), a double-click synthesizes the
// distinct `RowDoubleClicked` (open), and a `ListView` double-click
// synthesizes `ItemDoubleClicked` rather than reusing `ItemActivated` --
// all produced by `quadraui-binding-core`'s `InteractionEngine` and
// reaching JS exactly as the typed `UiEvent::DataTable`/`UiEvent::List`
// shape, not as a raw `MouseDown`/`DoubleClick` plus a `"hit"` dict the
// handler would have to re-interpret itself. Also covers Enter on a
// focused `ListView` with a selection synthesizing `ItemActivated`, the
// keyboard equivalent of `ItemDoubleClicked`. Ports
// `quadraui-py/tests/test_data_table_interactions.py`'s click cases plus
// `quadraui-py/src/lib.rs`'s list double-click and Enter-activation tests.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { QuiApp } = require("@quadraui/node");

// Two `Native(8.0)` columns keep every coordinate below exact: the header
// occupies row 0 (TUI header height is one cell); body rows start at row 1.
const COLUMNS = [
  { title: "Name", width: { Native: 8.0 } },
  { title: "Age", width: { Native: 8.0 } },
];

function cell(text: string) {
  return { spans: [{ text, fg: null, bg: null }] };
}

function row(name: string, age: string) {
  return { cells: [cell(name), cell(age)] };
}

function insertTable(app: any) {
  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40"), row("Cleo", "50")],
    },
  }));
  // Force the first paint so the table's hit-test layout is on the hit
  // map before any interaction below -- `pushEvent`/`run` only ever
  // re-render on a handler-returned `Reaction::Redraw`, never on their
  // own.
  app.screen();
}

test("single click on a data table row emits RowSelected, not RowActivated", () => {
  const app = new QuiApp(24, 8);
  insertTable(app);

  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 2.0, y: 1.0 }, modifiers: {} },
  });
  app.run(1);

  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[0] === "table" &&
        event.DataTable[1].RowSelected?.idx === 0,
    ),
    `expected a DataTable RowSelected{idx: 0}, got: ${JSON.stringify(received)}`,
  );
  assert.ok(
    !received.some((event) => event.DataTable && "RowActivated" in event.DataTable[1]),
    `a single click must not emit RowActivated: ${JSON.stringify(received)}`,
  );
});

test("double click on a data table row emits the distinct RowDoubleClicked", () => {
  const app = new QuiApp(24, 8);
  insertTable(app);

  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  app.pushEvent({ DoubleClick: { button: "Left", position: { x: 2.0, y: 1.0 } } });
  app.run(1);

  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[0] === "table" &&
        event.DataTable[1].RowDoubleClicked?.idx === 0,
    ),
    `expected a DataTable RowDoubleClicked{idx: 0}, got: ${JSON.stringify(received)}`,
  );
});

// --- inline cell edit --------------------------------------------------
//
// F2 at the keyboard cursor, typing, and Enter/Escape reach JS as
// `UiEvent::DataTable`'s `CellEditRequested`/`CellEditChanged`/
// `CellEditCommitted`/`CellEditCancelled` variants -- the same
// `{"DataTable": [id, {<variant>: {...}}]}` wire shape
// `quadraui-binding-core`'s own
// `data_table_edit_events_reach_the_sink_in_their_wire_shape` pins at the
// Rust layer, decoded here exactly as it crosses into JS, with no
// reinterpretation by this binding's own glue.

function editableTable() {
  const app = new QuiApp(24, 8);
  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40")],
      has_focus: true,
    },
  }));
  app.screen();
  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  return { app, received };
}

function f2() {
  return { KeyPressed: { key: { Named: { F: 2 } }, modifiers: {}, repeat: false } };
}

test("F2 after a row press requests a cell edit at the keyboard cursor", () => {
  const { app, received } = editableTable();
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 2.0, y: 1.0 }, modifiers: {} },
  });
  app.pushEvent(f2());
  app.run(2);

  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[0] === "table" &&
        event.DataTable[1].CellEditRequested?.row === 0 &&
        event.DataTable[1].CellEditRequested?.col === 0,
    ),
    `expected a DataTable CellEditRequested{row: 0, col: 0}, got: ${JSON.stringify(received)}`,
  );
});

test("typing after the host seeds an edit reports CellEditChanged, and Enter commits it", () => {
  const { app, received } = editableTable();
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 2.0, y: 1.0 }, modifiers: {} },
  });
  app.pushEvent(f2());
  app.run(2);

  // The host answers `CellEditRequested` by seeding `editing` with the
  // cell's own text, the same request/seed split the Rust-level
  // `widget_contract_data_table_editing.rs` drives.
  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40")],
      has_focus: true,
      selected_idx: 0,
      editing: { text: "Alice", cursor: 0 },
    },
  }));
  app.screen();
  received.length = 0;

  app.pushEvent({ KeyPressed: { key: { Char: "X" }, modifiers: {}, repeat: false } });
  app.run(1);
  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[1].CellEditChanged?.row === 0 &&
        event.DataTable[1].CellEditChanged?.col === 0 &&
        event.DataTable[1].CellEditChanged?.edit.text === "XAlice",
    ),
    `expected a DataTable CellEditChanged with text "XAlice", got: ${JSON.stringify(received)}`,
  );

  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40")],
      has_focus: true,
      selected_idx: 0,
      editing: { text: "XAlice", cursor: 1 },
    },
  }));
  app.screen();
  received.length = 0;

  app.pushEvent({ KeyPressed: { key: { Named: "Enter" }, modifiers: {}, repeat: false } });
  app.run(1);
  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[1].CellEditCommitted?.row === 0 &&
        event.DataTable[1].CellEditCommitted?.col === 0 &&
        event.DataTable[1].CellEditCommitted?.text === "XAlice",
    ),
    `expected a DataTable CellEditCommitted with text "XAlice", got: ${JSON.stringify(received)}`,
  );
});

test("Escape cancels an in-progress edit", () => {
  const { app, received } = editableTable();
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 2.0, y: 1.0 }, modifiers: {} },
  });
  app.pushEvent(f2());
  app.run(2);

  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40")],
      has_focus: true,
      selected_idx: 0,
      editing: { text: "Alice", cursor: 0 },
    },
  }));
  app.screen();
  received.length = 0;

  app.pushEvent({ KeyPressed: { key: { Named: "Escape" }, modifiers: {}, repeat: false } });
  app.run(1);
  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[1].CellEditCancelled?.row === 0 &&
        event.DataTable[1].CellEditCancelled?.col === 0,
    ),
    `expected a DataTable CellEditCancelled{row: 0, col: 0}, got: ${JSON.stringify(received)}`,
  );
});

test("a FixedPx column degrades to a nominal cell count on TUI", () => {
  // `ColumnWidth::FixedPx(80.0)` is a pixel width. This app always renders
  // through the cell-grid TUI backend, where it degrades to
  // `80.0 / 8.0 == 10.0` nominal cells rather than being read as 80 raw
  // cells the way `{ FixedCells: 80.0 }` would be -- so a header click at
  // viewport x == 5.0 (inside the 10-cell-wide column) hits column 0, and
  // a click at x == 15.0 (well past its right edge) hits column 1.
  const app = new QuiApp(30, 8);
  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: [
        { title: "Name", width: { FixedPx: 80.0 } },
        { title: "Age", width: { Flex: 1.0 } },
      ],
      rows: [row("Alice", "30")],
    },
  }));
  app.screen();

  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 5.0, y: 0.0 }, modifiers: {} },
  });
  app.run(1);
  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[0] === "table" &&
        event.DataTable[1].HeaderClicked?.col === 0,
    ),
    `expected a DataTable HeaderClicked{col: 0}, got: ${JSON.stringify(received)}`,
  );

  received.length = 0;
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 15.0, y: 0.0 }, modifiers: {} },
  });
  app.run(1);
  assert.ok(
    received.some(
      (event) =>
        event.DataTable &&
        event.DataTable[0] === "table" &&
        event.DataTable[1].HeaderClicked?.col === 1,
    ),
    `expected a DataTable HeaderClicked{col: 1}, got: ${JSON.stringify(received)}`,
  );
});

test("double click on a list item emits ItemDoubleClicked, not ItemActivated", () => {
  const app = new QuiApp(40, 10);
  app.setRender(() => ({
    list: {
      id: "list:main",
      items: [
        { text: { spans: [{ text: "Alpha", fg: null, bg: null }] } },
        { text: { spans: [{ text: "Beta", fg: null, bg: null }] } },
      ],
      selected_idx: 0,
    },
  }));
  assert.ok(app.screenContains("Beta"));

  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  app.pushEvent({ DoubleClick: { button: "Left", position: { x: 0.0, y: 1.0 } } });
  app.run(1);

  assert.ok(
    received.some(
      (event) =>
        event.List &&
        event.List[0] === "list:main" &&
        event.List[1].ItemDoubleClicked?.idx === 1,
    ),
    `expected a List ItemDoubleClicked{idx: 1}, got: ${JSON.stringify(received)}`,
  );
});

test("enter on a focused list item emits the semantic ItemActivated, not ItemDoubleClicked", () => {
  const app = new QuiApp(40, 10);
  app.setRender(() => ({
    list: {
      id: "list:main",
      items: [
        { text: { spans: [{ text: "Alpha", fg: null, bg: null }] } },
        { text: { spans: [{ text: "Beta", fg: null, bg: null }] } },
      ],
      selected_idx: 0,
    },
  }));
  assert.ok(app.screenContains("Alpha"));

  const received: any[] = [];
  app.setHandler((event: unknown) => received.push(event));
  // A click on row 0 (already the preset selection) focuses the list
  // (click-to-focus); the Enter that follows is then routed to the
  // now-focused list.
  app.pushEvent({
    MouseDown: { button: "Left", position: { x: 0.0, y: 0.0 }, modifiers: {} },
  });
  app.pushEvent({
    KeyPressed: { key: { Named: "Enter" }, modifiers: {}, repeat: false },
  });
  app.run(2);

  assert.ok(
    received.some(
      (event) =>
        event.List &&
        event.List[0] === "list:main" &&
        event.List[1].ItemActivated?.idx === 0,
    ),
    `expected a List ItemActivated{idx: 0}, got: ${JSON.stringify(received)}`,
  );
});

function stripedRowBackgrounds(striped: boolean): string[] {
  const app = new QuiApp(24, 8);
  app.setRender(() => ({
    data_table: {
      id: "table",
      columns: COLUMNS,
      rows: [row("Alice", "30"), row("Bob", "40"), row("Cleo", "50")],
      striped,
    },
  }));
  app.screen();
  return [1, 2, 3].map((y) => {
    const [, bg] = app.cellColors(2, y) as [number[], number[]];
    return JSON.stringify(bg);
  });
}

test("a striped data table tints every other row", () => {
  const [first, second, third] = stripedRowBackgrounds(true);
  assert.equal(first, third);
  assert.notEqual(second, first);
});

test("an unstriped data table paints every row on one background", () => {
  const [first, second, third] = stripedRowBackgrounds(false);
  assert.equal(first, second);
  assert.equal(second, third);
});

function stripedListBackgrounds(striped: boolean): string[] {
  const app = new QuiApp(24, 8);
  app.setRender(() => ({
    list: {
      id: "list:striped",
      items: ["Alice", "Bob", "Cleo"].map((name) => ({
        text: { spans: [{ text: name, fg: null, bg: null }] },
      })),
      selected_idx: 0,
      striped,
    },
  }));
  app.screen();
  return [0, 1, 2].map((y) => {
    const [, bg] = app.cellColors(4, y) as [number[], number[]];
    return JSON.stringify(bg);
  });
}

test("a striped list tints every other item", () => {
  const [first, second, third] = stripedListBackgrounds(true);
  assert.equal(first, third);
  assert.notEqual(second, first);
});

test("an unstriped list paints every item on one background", () => {
  const [first, second, third] = stripedListBackgrounds(false);
  assert.equal(first, second);
  assert.equal(second, third);
});
