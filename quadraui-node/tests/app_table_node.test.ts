// Black-box coverage for the `Table` app-layer node, the Node twin of
// `quadraui-py/tests/test_app_table_node.py`: every `DataTable` field the
// node takes reaches the painted frame (striping, the cursor row, the sort
// marker, column widths, the footer, a window over a larger collection),
// and every callback fires from the real event a user's gesture produces
// -- `onSort` from a header click, `onContextMenu` from a right-click,
// `onColumnResized` from a divider drag, `onRowsRequested` from a windowed
// table's `RowsRequested`, `onColumnFocus` from a press or Left/Right
// moving the keyboard's column cursor, and `onContextMenu`/`onActivate`'s
// own trailing `col` argument.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Table, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const COLUMNS = [
  { title: "Name", width: { Native: 10.0 } },
  // A title wide enough that a click on its middle lands well clear of
  // the divider grab zone, so it is a header click rather than a resize.
  { title: "Age in years", width: { Native: 14.0 } },
];

function cell(text: string) {
  return { spans: [{ text, fg: null, bg: null }] };
}

function row(name: string, age: string) {
  return { cells: [cell(name), cell(age)] };
}

const ROWS = [row("alice", "30"), row("bob", "40"), row("cleo", "50"), row("dave", "60")];

/** A harness over an `App` whose whole view is one `Table` node. */
function ui(options: Record<string, unknown> = {}, rows = ROWS) {
  return harness(new App(40, 12, { view: () => Table(COLUMNS, rows, { id: "t", ...options }) }));
}

/** The background colour of the first cell `text` painted in. */
function bg(h: any, text: string): number[] {
  const [[x, y]] = h.locateAll(text);
  const [, back] = h.qui.cellColors(Math.floor(x), Math.floor(y)) as [number[], number[]];
  return back;
}

function table(h: any) {
  return h.find({ id: "t", role: "data_table" });
}

function rightClick(h: any, text: string) {
  const [[x, y]] = h.locateAll(text);
  const position = { x, y };
  h.dispatch({ MouseDown: { button: "Right", position, modifiers: {} } });
  h.dispatch({ MouseUp: { button: "Right", position } });
}

test("every field reaches the descriptor", () => {
  const footer = row("total", "180");
  const h = ui({
    selected: 1,
    sort: [0, true],
    hasFocus: true,
    striped: true,
    bordered: true,
    showScrollbar: true,
    minTotalWidth: 90,
    hScroll: 5,
    columnOverrides: [12.0, null],
    footer,
    editing: { text: "al", cursor: 2 },
  });
  const t = table(h);
  assert.equal(t.get("selected_idx"), 1);
  assert.deepEqual(t.get("sort"), [0, "Ascending"]);
  assert.equal(t.get("has_focus"), true);
  assert.equal(t.get("striped"), true);
  assert.equal(t.get("bordered"), true);
  assert.equal(t.get("show_scrollbar"), true);
  assert.equal(t.get("min_total_width"), 90);
  assert.equal(t.get("h_scroll"), 5);
  assert.deepEqual(t.get("column_overrides"), [12.0, null]);
  assert.deepEqual(t.get("footer"), footer);
  assert.deepEqual(t.get("editing"), { text: "al", cursor: 2 });
});

test("minTotalWidth keeps a Flex column from being crushed on a narrow viewport", () => {
  const cols = [
    { title: "Issue", width: { FixedCells: 8 } },
    { title: "Title", width: { Flex: 1 } },
    { title: "Section", width: { FixedCells: 12 } },
  ];
  const wideRow = { cells: [cell("#1"), cell("a long title here"), cell("in-progress")] };
  const h = harness(
    new App(40, 6, {
      view: () => Table(cols, [wideRow], { id: "t", minTotalWidth: 90 }),
    }),
  );
  assert.ok(h.contains("a long"), h.screen());
});

test("rowHeight and cellPaddingX reach the descriptor", () => {
  const t = table(ui({ rowHeight: 28, cellPaddingX: 8 }));
  assert.equal(t.get("row_height"), 28);
  assert.equal(t.get("cell_padding_x"), 8);
  const plain = table(ui());
  assert.equal(plain.get("row_height") ?? null, null);
  assert.equal(plain.get("cell_padding_x") ?? null, null);
});

test("cellPaddingX insets a cell's text by that many cells on a terminal", () => {
  const at = (options: Record<string, unknown>) => ui(options).locateAll("alice")[0][0];
  assert.equal(at({ cellPaddingX: 2 }) - at({ cellPaddingX: 0 }), 2);
});

test("striped rows alternate their background", () => {
  const h = ui({ striped: true });
  assert.deepEqual(bg(h, "alice"), bg(h, "cleo"));
  assert.notDeepEqual(bg(h, "alice"), bg(h, "bob"));

  const plain = ui({ striped: false });
  assert.deepEqual(bg(plain, "alice"), bg(plain, "bob"));
});

test("the selected row is highlighted", () => {
  const h = ui({ selected: 2, hasFocus: true });
  assert.notDeepEqual(bg(h, "cleo"), bg(h, "bob"));
  assert.deepEqual(bg(h, "bob"), bg(h, "dave"));
  assert.equal(table(h).selectedRow.text, "cleo 50");
});

test("sort paints the direction marker", () => {
  const ascending = ui({ sort: [1, true] });
  ascending.assertText("▲");
  ascending.assertNotText("▼");

  const descending = ui({ sort: [1, "Descending"] });
  descending.assertText("▼");
  descending.assertNotText("▲");

  ui().assertNotText("▲", "▼");
});

test("footer paints and column overrides widen a column", () => {
  ui({ footer: row("total", "180") }).assertText("total", "180");

  const narrow = ui();
  const wide = ui({ columnOverrides: [20.0, null] });
  assert.ok(wide.locateAll("Age")[0][0] > narrow.locateAll("Age")[0][0]);
});

test("a header click fires onSort with the next direction", () => {
  const state: { sort: [number, boolean] | undefined; calls: Array<[number, boolean]>; headers: number[] } = {
    sort: undefined,
    calls: [],
    headers: [],
  };
  const name = (r: (typeof ROWS)[number]) => r.cells[0].spans[0].text;
  const view = () => {
    const descending = state.sort !== undefined && state.sort[0] === 0 && !state.sort[1];
    const rows = [...ROWS].sort((a, b) => (descending ? name(b).localeCompare(name(a)) : name(a).localeCompare(name(b))));
    return Table(COLUMNS, rows, {
      id: "t",
      sort: state.sort,
      onSort: (col: number, ascending: boolean) => {
        state.calls.push([col, ascending]);
        state.sort = [col, ascending];
      },
      onHeaderClick: (col: number) => state.headers.push(col),
    });
  };
  const h = harness(new App(40, 12, { view }));

  h.clickText("Name");
  assert.deepEqual(state.calls, [[0, true]]);
  assert.deepEqual(state.headers, [0]);
  h.assertText("▲");

  h.clickText("Name");
  assert.deepEqual(state.calls, [[0, true], [0, false]]);
  h.assertText("▼");
  assert.equal(table(h).rowTexts[0], "dave 60");

  h.clickText("Age in years");
  assert.deepEqual(state.calls[state.calls.length - 1], [1, true]);
});

test("a right-click fires onContextMenu with the column under the pointer", () => {
  const seen: Array<[number, unknown, number | undefined]> = [];
  const h = ui({ onContextMenu: (idx: number, position: unknown, col?: number) => seen.push([idx, position, col]) });
  rightClick(h, "bob");
  assert.deepEqual(
    seen.map(([idx, , col]) => [idx, col]),
    [[1, 0]],
  );
  assert.ok("x" in (seen[0][1] as object) && "y" in (seen[0][1] as object));

  rightClick(h, "40");
  assert.deepEqual(
    seen.map(([idx, , col]) => [idx, col]),
    [[1, 0], [1, 1]],
  );
});

test("a double-click fires onActivate with the last column the keyboard cursor or a press focused", () => {
  const focused: number[] = [];
  const activated: Array<[number, number | undefined]> = [];
  const h = ui({
    onColumnFocus: (col: number) => focused.push(col),
    onActivate: (idx: number, col?: number) => activated.push([idx, col]),
  });

  // The click lands in "Name" (column 0), moving the keyboard's column
  // cursor there for the first time, so it is reported too.
  h.clickText("alice");
  assert.deepEqual(focused, [0]);

  // Right moves the cursor to "Age in years" (column 1).
  h.press("Right");
  assert.deepEqual(focused, [0, 1]);

  // A double-click back on "Name" moves the cursor again before
  // activating the row, and `onActivate`'s own `col` is that move, not
  // a field of `RowDoubleClicked` itself.
  h.doubleClickText("cleo");
  assert.deepEqual(focused, [0, 1, 0]);
  assert.deepEqual(activated, [[2, 0]]);
});

test("dragging a divider fires onColumnResized", () => {
  const seen: Array<[number, (number | null)[]]> = [];
  const h = ui({ onColumnResized: (col: number, overrides: (number | null)[]) => seen.push([col, overrides]) });
  // Column 0 is 10 cells wide, so its `│` separator -- the one-cell
  // divider grab zone -- is its own last cell, x == 9 on the header row.
  h.dispatch({ MouseDown: { button: "Left", position: { x: 9, y: 0 }, modifiers: {} } });
  h.dispatch({ MouseMoved: { position: { x: 14, y: 0 }, buttons: { left: true, right: false, middle: false } } });
  // Reciprocal resize: column 0 (14) and column 1, the only other
  // column, trade space. Column 1's laid-out width before the drag is
  // not its declared 14 -- the layout stretches the last column to fill
  // the 40-wide viewport (10 + 14 == 24 of 40), so the pre-drag pair is
  // `10 + 30 == 40`, and dragging column 0 to 14 leaves `40 - 14 == 26`
  // for column 1.
  assert.deepEqual(seen, [[0, [14, 26]]]);
});

test("a windowed table asks for rows through onRowsRequested", () => {
  const total = 10_000;
  const state = { start: 0 };
  const requests: Array<[number, number]> = [];
  const view = () => {
    const rows = [];
    for (let i = state.start; i < Math.min(total, state.start + 50); i++) rows.push(row(`r${i}`, String(i)));
    return Table(COLUMNS, rows, {
      id: "t",
      window: { start: state.start, total },
      onRowsRequested: (start: number, count: number) => {
        requests.push([start, count]);
        state.start = start;
      },
    });
  };
  const h = harness(new App(40, 12, { view }));
  assert.deepEqual(table(h).get("items_window"), { start: 0, total });
  h.press("Tab");
  h.press("End");
  h.step();
  assert.equal(requests.length, 1, JSON.stringify(requests));
  const [start, count] = requests[0];
  assert.ok(start + count >= total);
  assert.deepEqual(table(h).get("items_window"), { start, total });
  h.assertText(`r${total - 1}`);
});

test("scrollOffset/scrollPx reach the descriptor and are omitted when unset", () => {
  const h = ui({ scrollOffset: 2, scrollPx: 2.5 });
  assert.equal(table(h).get("scroll_offset"), 2);
  assert.equal(table(h).get("scroll_px"), 2.5);
  const plain = table(ui());
  assert.equal(plain.get("scroll_offset") ?? undefined, undefined);
  assert.equal(plain.get("scroll_px") ?? undefined, undefined);
});

test("wheel scroll fires onScroll with the new offset and reveals the row it scrolled to", () => {
  const manyRows = Array.from({ length: 20 }, (_, i) => row(`r${i}`, String(i)));
  const seen: number[] = [];
  const h = harness(
    new App(40, 12, {
      view: () => Table(COLUMNS, manyRows, { id: "t", onScroll: (offset: number) => seen.push(offset) }),
    }),
  );
  assert.ok(h.contains("r0"));
  assert.ok(!h.contains("r19"));
  h.scrollAt(1, 2, -1); // a forward/down notch over the table body (row 0, below the header)
  assert.deepEqual(seen, [1]);
  assert.ok(!h.contains("r0"), "the first loaded row scrolled out of view");
});

test("a Table whose onScroll pins scrollOffset keeps its position across a remount", () => {
  const manyRows = Array.from({ length: 20 }, (_, i) => row(`r${i}`, String(i)));
  const state: { scrollOffset: number | undefined; show: boolean } = { scrollOffset: undefined, show: true };
  const view = () =>
    state.show
      ? Table(COLUMNS, manyRows, {
          id: "t",
          scrollOffset: state.scrollOffset,
          onScroll: (offset: number) => {
            state.scrollOffset = offset;
          },
        })
      : Text("elsewhere");
  const h = harness(new App(40, 12, { view }));

  h.scrollAt(1, 2, -1);
  h.scrollAt(1, 2, -1);
  const scrolled = state.scrollOffset;
  assert.ok(scrolled !== undefined && scrolled > 0);

  state.show = false;
  h.step();
  state.show = true;
  h.step();
  assert.equal(table(h).get("scroll_offset"), scrolled);
});

test("ScrollChanged for a widget with no onScroll falls through to onEvent", () => {
  const manyRows = Array.from({ length: 20 }, (_, i) => row(`r${i}`, String(i)));
  const unclaimed: unknown[] = [];
  const h = harness(
    new App(40, 12, {
      view: () => Table(COLUMNS, manyRows, { id: "t" }),
      onEvent: (event: unknown) => unclaimed.push(event),
    }),
  );
  h.scrollAt(1, 2, -1);
  assert.ok(
    unclaimed.some((event) => {
      const obj = event as Record<string, unknown>;
      const inner = obj.DataTable as [string, Record<string, unknown>] | undefined;
      return inner !== undefined && inner[0] === "t" && "ScrollChanged" in inner[1];
    }),
  );
});

test("RowsRequested for a widget with no onRowsRequested falls through to onEvent", () => {
  const unclaimed: unknown[] = [];
  const app = new App(40, 12, {
    view: () => Table(COLUMNS, ROWS, { id: "t" }),
    onEvent: (event: unknown) => {
      unclaimed.push(event);
    },
  });
  const h = harness(app);
  const event = { RowsRequested: { id: "t", start: 5, count: 5 } };
  h.dispatch(event);
  assert.deepEqual(unclaimed, [event]);
});

// --- inline cell edit (F2 -> onEditRequest -> onEditChange -> onEditCommit/onEditCancel) ---
//
// Unlike `CellGrid`'s self-seeded start, `Table` doesn't know a cell's own
// text, so F2 only asks the host for an edit (`onEditRequest`); the host
// answers by setting `editing` to a fresh `CellEditState` seeded from its
// own data, the same request/seed split
// `quadraui/tests/widget_contract_data_table_editing.rs` drives directly
// against the primitive.

/** A harness over a `Table` whose host applies the inline-edit lifecycle onto its own row data, like a real app would. */
function editableTable() {
  const state = {
    editing: null as { text: string; cursor?: number } | null,
    rows: ROWS.map((r) => ({ cells: [...r.cells] })),
  };
  const requested: Array<[number, number]> = [];
  const started: Array<[number, number, unknown]> = [];
  const changed: Array<[number, number, unknown]> = [];
  const committed: Array<[number, number, string]> = [];
  const cancelled: Array<[number, number]> = [];
  const view = () =>
    Table(COLUMNS, state.rows, {
      id: "t",
      hasFocus: true,
      editing: state.editing,
      onEditRequest: (r: number, c: number) => {
        requested.push([r, c]);
        state.editing = { text: state.rows[r].cells[c].spans[0].text, cursor: 0 };
      },
      onEditStart: (r: number, c: number, edit: unknown) => {
        started.push([r, c, edit]);
        state.editing = edit as { text: string };
      },
      onEditChange: (r: number, c: number, edit: unknown) => {
        changed.push([r, c, edit]);
        state.editing = edit as { text: string };
      },
      onEditCommit: (r: number, c: number, text: string) => {
        committed.push([r, c, text]);
        state.rows[r].cells[c] = cell(text);
        state.editing = null;
      },
      onEditCancel: (r: number, c: number) => {
        cancelled.push([r, c]);
        state.editing = null;
      },
    });
  return { h: harness(new App(40, 12, { view })), state, requested, started, changed, committed, cancelled };
}

test("F2 after a click requests an edit the host seeds, and Enter commits the typed text", () => {
  const { h, state, requested, committed } = editableTable();
  h.clickText("alice");
  h.press("F2");
  assert.deepEqual(requested, [[0, 0]]);
  assert.deepEqual(state.editing, { text: "alice", cursor: 0 });
  assert.deepEqual(table(h).get("editing"), { text: "alice", cursor: 0 });

  h.type("X");
  assert.equal((state.editing as { text: string }).text, "Xalice");

  h.press("Enter");
  assert.deepEqual(committed, [[0, 0, "Xalice"]]);
  assert.equal(state.editing, null);
  assert.equal(table(h).get("editing"), null);
  h.assertText("Xalice");
});

test("Escape cancels the edit without touching the row's data", () => {
  const { h, state, cancelled } = editableTable();
  h.clickText("bob");
  h.press("F2");
  h.type("!");

  h.press("Escape");
  assert.deepEqual(cancelled, [[1, 0]]);
  assert.equal(state.editing, null);
  h.assertText("bob");
});
