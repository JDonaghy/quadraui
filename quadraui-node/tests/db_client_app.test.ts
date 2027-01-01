// Black-box coverage for `examples/db_client_app.ts`'s ready-tier port --
// every feature driven through the real `event -> handle -> render` path on
// `@quadraui/node/testing`'s harness, never a hardcoded coordinate: a click
// target is always found from what actually painted (`h.find`/`h.clickText`/
// a header separator's own position), per this repo's own test convention.

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const { harness } = require("@quadraui/node/testing");
const { DbClientApp } = require("../examples/db_client_app.ts");

function app(): InstanceType<typeof DbClientApp> {
  return new DbClientApp(100, 30);
}

/** Clicks the settings gear: the activity bar's bottom-pinned item, the last cell column-0..2 row above the frame's end. */
function clickSettingsGear(h: ReturnType<typeof harness>): void {
  const lines = h.screenLines();
  for (let y = lines.length - 1; y >= 0; y--) {
    const x = lines[y].slice(0, 3).indexOf("S");
    if (x >= 0) {
      h.clickAt(x, y);
      return;
    }
  }
  throw new Error(`no settings gear on the activity bar\n${h.screen()}`);
}

// --- schema tree ------------------------------------------------------------

test("the schema tree lists the active connection's tables", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("users", "orders", "products");
});

test("the tree lists every connection -> schema -> tables, with the active table starred", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("EXPLORER", "CONNECTIONS", "Local Postgres", "public", "users *", "Analytics");
});

test("Left collapses the cursored schema row and Right re-expands it", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0];
  h.refresh();
  h.press("Left");
  h.assertNotText("orders");
  h.press("Right");
  h.assertText("orders");
});

test("Enter on a table of the other connection switches connection and opens it", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [1, 0, 0]; // events
  h.refresh();
  h.press("Enter");
  assert.equal(db.connectionIdx, 1);
  assert.equal(db.selectedTable, "events");
});

test("Enter on the cursored table opens it: loads its rows and its SELECT", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 1]; // "orders"
  h.refresh();
  h.press("Enter");
  assert.equal(db.selectedTable, "orders");
  h.assertText("SELECT * FROM orders");
  h.assertText("4299"); // a real orders row
});

test("a right-click on a table row opens a context menu; clicking its item opens that table", () => {
  const db = app();
  const h = harness(db.app);
  const tree = h.find({ id: "db:tree" });
  tree.sendScoped({ ContextMenuRequested: { path: [0, 0, 2], position: { x: 2, y: 2 } } }); // "products"
  h.assertText("Open products", "Copy table name");
  h.clickText("Open products");
  assert.equal(db.selectedTable, "products");
  h.assertText("7999"); // a real products row
});

// --- connection combo box ----------------------------------------------------

test("committing a different connection in the combo box opens its first table in the tree", () => {
  const db = app();
  const h = harness(db.app);
  // `ComboBox`/`Form` fields route through the "Form" wire wrapper; the
  // testing harness's `EVENT_SCOPES` (tree/data_table/list/...) has no
  // entry for either, so `Widget.sendScoped` doesn't reach them -- the
  // raw `Form` dispatch is the real, sanctioned shape here (see
  // `tests/app_layer.test.ts` and `examples/settings_app.ts`'s own
  // `runHeadless`, which both do exactly this).
  h.dispatch({ Form: ["db:connection", { ComboBoxTextChanged: { id: "db:connection", value: "Analytics (read-only)" } }] });
  h.dispatch({ Form: ["db:connection", { ComboBoxCommitted: { id: "db:connection", value: "Analytics (read-only)" } }] });
  assert.equal(db.connections[db.connectionIdx].name, "Analytics (read-only)");
  h.assertText("sessions", "events *");
  assert.equal(db.selectedTable, "events");
});

// --- toolbar (one `ToolbarStrip`, as the Rust port's `build_toolbar`) ----

/** One button of the query toolbar, found by label through the real hit test. */
function toolbarButton(h: any, label: string) {
  return h.find({ id: "db:toolbar", role: "toolbar" }).button(label);
}

test("the Run button runs the query: the toolbar routes its clicks", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users" first so there's something to re-run
  toolbarButton(h, "Run").click();
  h.assertText("ran query against users");
});

test("the Settings button opens the settings pane", () => {
  const db = app();
  const h = harness(db.app);
  clickSettingsGear(h);
  assert.ok(db.settingsOpen);
  h.assertText("Row limit", "Auto-complete", "Connection string template");
});

// --- SQL editor: a Document behind a CodeEditor ------------------------------

test("typing while the editor is focused edits its document", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("SELECT 1");
  h.refresh();
  h.focus("db:editor");
  h.press("End", { ctrl: true });
  h.type(";");
  assert.equal(db.doc.getText(), "SELECT 1;");
  h.assertText("SELECT 1;");
});

test("Backspace while the editor is focused deletes the character before the cursor", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("SELECT 1;");
  h.refresh();
  h.focus("db:editor");
  h.press("End", { ctrl: true });
  h.press("Backspace");
  assert.equal(db.doc.getText(), "SELECT 1");
});

// --- completions popup ---------------------------------------------------------

test("typing a prefix opens the completions popup; activating an item replaces the prefix", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("SEL");
  h.refresh();
  h.focus("db:editor");
  h.press("End", { ctrl: true });
  h.type("E");
  h.settle();
  h.assertText("SELECT", "keyword");
  h.dispatch({ CompletionItemActivated: ["db:completions", 0] });
  h.settle();
  assert.equal(db.doc.getText(), "SELECT ");
  h.assertNotText("keyword");
});

test("completions list tables and columns by case-insensitive prefix, and exclude an exact match", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("");
  h.refresh();
  h.focus("db:editor");
  h.type("us");
  h.settle();
  h.assertText("users", "user_id", "table", "column");
  h.type("ers");
  h.settle();
  h.assertNotText("table");
});

test("Escape closes the completions popup without changing the text", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("");
  h.refresh();
  h.focus("db:editor");
  h.type("ord");
  h.settle();
  h.assertText("orders");
  h.press("Escape");
  h.settle();
  h.assertNotText("table");
  assert.equal(db.doc.getText(), "ord");
});

// A bare "q"/"Escape" is the App framework's own default quit key,
// checked only when onEvent's return value isn't literally `true`
// (js/app/runtime.ts's `_handle`). The editor and terminal are
// host-owned text buffers that see every unconsumed KeyPressed
// directly -- onEvent must report `true` once it has inserted the
// character, or the framework's own default quit check still fires
// right behind it, silently ending the live session the instant a
// typed query or command contains the letter "q".
test("typing a letter that collides with the quit key doesn't quit while the editor is focused", () => {
  const db = app();
  const h = harness(db.app);
  h.focus("db:editor");
  h.type("q");
  assert.ok(db.doc.getText().includes("q"), `expected the "q" to land in the buffer, got ${db.doc.getText()}`);
  assert.equal(db.app.step(), true, "the live session must not quit from a buffer-consumed keystroke");
});

test("typing a letter that collides with the quit key doesn't quit while the terminal is focused", () => {
  const db = app();
  db._openTerminal();
  const h = harness(db.app);
  h.refresh();
  h.type("q");
  assert.equal(db.terminalInput, "q");
  assert.equal(db.app.step(), true, "the live session must not quit from a buffer-consumed keystroke");
});

test("a bare q or Escape with nothing focused still quits, same as a real terminal", () => {
  const db1 = app();
  harness(db1.app).press("q");
  assert.equal(db1.app.step(), false);

  const db2 = app();
  harness(db2.app).press("Escape");
  assert.equal(db2.app.step(), false);
});

// --- results table: resize + context menu -----------------------------------

test("dragging a column divider resizes the results table", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users" -> id / email / created_at columns
  // Found from what actually painted -- the first column-separator glyph on
  // the header row, not a hardcoded x.
  const headerY = h.screenLines().findIndex((line) => line.includes("ID") && line.includes("EMAIL"));
  assert.notEqual(headerY, -1, `no header row painted:\n${h.screen()}`);
  // The header row's first "│" is the outer sidebar/body split's own
  // divider, not a results-table column divider -- the table's own first
  // internal divider (id/name) follows the bordered table's own left edge.
  const headerLine = h.screenLines()[headerY];
  const splitDivider = headerLine.indexOf("│");
  const tableEdge = headerLine.indexOf("│", splitDivider + 1);
  const dividerX = headerLine.indexOf("│", tableEdge + 1);
  assert.notEqual(dividerX, -1, "no results-table column-separator glyph on the header row");
  h.dispatch({ MouseDown: { button: "Left", position: { x: dividerX, y: headerY }, modifiers: {} } });
  h.dispatch({
    MouseMoved: { position: { x: dividerX + 6, y: headerY }, buttons: { left: true, right: false, middle: false } },
  });
  h.dispatch({ MouseUp: { button: "Left", position: { x: dividerX + 6, y: headerY } } });
  assert.ok(
    db.columnOverrides.some((w) => w !== null),
    `expected a real column override after the drag, got ${JSON.stringify(db.columnOverrides)}`,
  );
});

test("a right-click on a results row opens a context menu; clicking it reports the copy", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users"
  const results = h.find({ id: "db:results" });
  results.sendScoped({ ContextMenuRequested: { idx: 0, position: { x: 2, y: 2 } } });
  h.assertText("Copy row");
  h.clickText("Copy row");
  assert.equal(db.message, "copied row 0");
});

// --- status bar ---------------------------------------------------------------

test("the status bar shows the active connection, table and row count", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users" -- 3 mock rows
  const status = h.find({ id: "db:status" });
  assert.ok(status.text.includes("Local Postgres"));
  assert.ok(status.text.includes("users"));
  assert.ok(status.text.includes("3 rows"));
});

// --- top menu bar (real MenuBar/Menu/MenuItem nodes) --------------------------

test("the menu bar shows File/Edit/Query/Help, and Edit lists its items", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("File", "Edit", "Query", "Help");
  h.focus("db:menu-bar");
  h.press("F10");
  h.press("Right"); // bar focus starts on File -> step to Edit
  h.press("Enter");
  h.assertText("Undo", "Redo", "Cut", "Copy", "Paste", "Select All");
});

test("Edit > Select All then Cut empties the editor, and Undo restores it", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("SELECT 1;");
  h.refresh();
  db["_onMenuActivate"]("menu:edit:select-all");
  db["_onMenuActivate"]("menu:edit:cut");
  assert.equal(db.doc.getText(), "");
  db["_onMenuActivate"]("menu:edit:undo");
  assert.equal(db.doc.getText(), "SELECT 1;");
});

test("Edit > Paste inserts the system clipboard's text", (t) => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("");
  db.app.actions.clipboardWriteText("SELECT 1;");
  let landed = false;
  for (let i = 0; i < 50 && !landed; i++) {
    landed = db.app.actions.clipboardReadText() === "SELECT 1;";
    if (!landed) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
  }
  if (!landed) {
    t.skip("no working system clipboard in this environment");
    return;
  }
  h.refresh();
  h.clickText("Edit");
  h.clickText("Paste");
  assert.equal(db.doc.getText(), "SELECT 1;");
});

test("a multi-statement section collapses from its header", () => {
  const db = new DbClientApp(100, 44);
  const h = harness(db.app);
  db["_openMultiQuery"]();
  h.refresh();
  h.assertText("Result Set 1", "Ada Lovelace", "Result Set 2");
  h.clickText("Result Set 1");
  assert.deepEqual(db.multiCollapsed, [true, false, false]);
  h.assertNotText("Ada Lovelace");
});

test("File > Save Query activates the same action as the toolbar's Save button", () => {
  const db = app();
  const h = harness(db.app);
  h.focus("db:menu-bar");
  h.press("F10");
  h.press("Enter"); // opens "File" (the bar's first item)
  h.clickText("Save Query");
  assert.equal(db.message, "query saved");
});

test("Query > Run Query re-runs the active table's query", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users" so there's something to re-run
  h.clickText("Query"); // a bar-item click opens its dropdown directly
  h.clickText("Run Query");
  h.assertText("ran query against users");
});

// --- command center: breadcrumb-style search label, Search opens the palette --

test("the command center shows the active connection/table as its search label", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 1]; // "orders"
  h.refresh();
  h.press("Enter");
  h.assertText("Local Postgres / orders");
});

test("clicking the command center's search label opens the palette", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Local Postgres / users");
  assert.ok(db.paletteOpen);
  h.assertText("Go to anywhere");
});

// --- palette (Ctrl+K): fuzzy-ish filter, confirm runs the action, Escape cancels

test("Ctrl+K opens the palette; typing filters it to matching actions", () => {
  const db = app();
  const h = harness(db.app);
  h.press("k", { ctrl: true });
  assert.ok(db.paletteOpen);
  h.assertText("Run query", "orders", "Format SQL");
  h.focus("db:palette");
  h.type("ord");
  assert.equal(db.paletteQuery, "ord");
  h.assertText("orders");
  h.assertNotText("Format SQL");
});

test("confirming a filtered palette item runs it and closes the palette", () => {
  const db = app();
  const h = harness(db.app);
  h.press("k", { ctrl: true });
  h.focus("db:palette");
  h.type("orders");
  // A single click only highlights a row (`PaletteEvent::SelectionChanged`)
  // -- confirming takes Enter or a double-click, per `palette.rs`'s own
  // `handle()`. Enter is the realistic "type then confirm" palette UX.
  h.press("Enter");
  assert.equal(db.selectedTable, "orders");
  assert.equal(db.paletteOpen, false);
  h.assertNotText("Go to anywhere");
});

test("Escape closes the palette without running anything", () => {
  const db = app();
  const h = harness(db.app);
  db.treeCursor = [0, 0, 0];
  h.refresh();
  h.press("Enter"); // open "users"
  h.press("k", { ctrl: true });
  h.focus("db:palette");
  h.type("orders");
  h.press("Escape");
  assert.equal(db.paletteOpen, false);
  assert.equal(db.selectedTable, "users", "Escape must not have confirmed a filtered item");
});

// --- settings: real draft/commit round trip -----------------------------------

test("Save commits every changed settings field; Cancel discards them", () => {
  const db = app();
  const h = harness(db.app);

  clickSettingsGear(h);
  const draftBefore = { ...db.settingsDraft };
  const FORM = "db:settings:form"; // the outer `Form` dispatch tuple's own id -- never the field's.

  h.dispatch({ Form: [FORM, { DropdownChanged: { id: "db:settings:row-limit", selected_idx: 3 } }] });
  h.dispatch({
    Form: [FORM, { ToggleChanged: { id: "db:settings:auto-complete", value: !draftBefore.autoComplete } }],
  });
  h.dispatch({ Form: [FORM, { TextInputChanged: { id: "db:settings:conn-string", value: "mysql://edited" } }] });

  assert.equal(db.settingsDraft.rowLimit, 500);
  assert.equal(db.settingsDraft.autoComplete, !draftBefore.autoComplete);
  assert.equal(db.settingsDraft.connStringTemplate, "mysql://edited");
  // The committed settings must not move until Save -- only the draft has.
  assert.equal(db.settings.rowLimit, draftBefore.rowLimit);

  h.find({ id: "db:settings:save" }).click();
  assert.equal(db.settingsOpen, false);
  assert.equal(db.settings.rowLimit, 500);
  assert.equal(db.settings.connStringTemplate, "mysql://edited");

  // Reopen, change again, then Cancel: the committed settings must not move.
  clickSettingsGear(h);
  h.dispatch({ Form: [FORM, { DropdownChanged: { id: "db:settings:row-limit", selected_idx: 0 } }] });
  assert.equal(db.settingsDraft.rowLimit, 50);
  h.find({ id: "db:settings:cancel" }).click();
  assert.equal(db.settingsOpen, false);
  assert.equal(db.settings.rowLimit, 500, "Cancel must not have committed the draft's last change");
});

// --- schema diff tab: real DiffView content, added/removed/changed rows -------

test("Query > Compare Schema opens the schema diff tab with real added/removed/changed content", () => {
  const db = app();
  const h = harness(db.app);
  // The constructor already opens "users" -- the diff compares its own
  // real column list against the deterministic transform in
  // `buildSchemaDiff`, so every row kind below is real, not placeholder text.
  h.clickText("Query");
  h.clickText("Compare Schema...");
  assert.ok(db.schemaDiffOpen);
  h.assertText("Local Postgres (current)", "proposed");
  h.assertText("VARCHAR(255)"); // the changed "name" column's new type
  h.assertText("updated_at"); // an added column
  h.assertText("metadata"); // the other added column
  // "created_at" is the dropped column: it must still show on the left
  // (the original schema) even though it has no right-side counterpart.
  h.assertText("created_at");
});

test("schema diff tab is a workspace tab: the toolbar is hidden, and closing the tab returns to the query", () => {
  const db = app();
  const h = harness(db.app);
  db["_openSchemaDiff"]();
  h.refresh();
  assert.ok(db.schemaDiffOpen);
  h.assertText("Diff: users");
  assert.throws(() => h.find({ id: "db:toolbar", role: "toolbar" }), "the query toolbar must be hidden on a non-query tab");
  db["_closeTab"](db.activeTabIdx);
  h.refresh();
  assert.equal(db.schemaDiffOpen, false);
  assert.deepEqual(db.openTabs, ["users"]);
  h.find({ id: "db:toolbar", role: "toolbar" });
  h.assertText("SELECT");
});

// --- performance tab: real Chart (Bar) content from mock query timings -------

test("Query > Performance opens the performance tab with a real bar chart", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Query");
  h.clickText("Performance");
  assert.ok(db.performanceOpen);
  h.assertText("ms", "Run"); // the chart's own y_label/x_label
  const screen = h.screen();
  assert.ok(/[█▇▆▅▄▃▂▁]/.test(screen), `expected real bar-chart glyphs, got:\n${screen}`);
});

test("clicking a bar reports the run via a real DataPointClicked event", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Query");
  h.clickText("Performance");
  h.dispatch({ Chart: ["db:perf-chart", { DataPointClicked: { id: "db:perf-chart", series_idx: 0, data_idx: 1 } }] });
  assert.equal(db.message, "run 2 (series 0) clicked");
});

// --- ER diagram tab: real table boxes + FK edges, drag pan, wheel zoom, keyboard pan/zoom ----------

test("the palette's \"Open ER diagram\" opens the ER diagram tab with real table boxes", () => {
  const db = app();
  const h = harness(db.app);
  h.press("k", { ctrl: true });
  h.focus("db:palette");
  h.type("ER diagram");
  h.press("Enter");
  assert.ok(db.erDiagramOpen);
  h.assertText("users", "orders"); // the reference layout's top row (the rest sits below the 100x30 viewport, as in the Rust port)
  h.assertText("Reset view");
  h.assertText("\u{1f511}"); // the PK marker on each table's first column
  h.assertText("\u{21b3}"); // the FK marker on orders.user_id
});

test("Ctrl+K opens the palette with its input focused: typing filters with no click first", () => {
  const db = app();
  const h = harness(db.app);
  h.press("k", { ctrl: true });
  db.app.qui.step(); // the app's queued focus move lands once the key event returns
  h.refresh();
  h.type("ER diagram");
  h.press("Enter");
  assert.ok(db.erDiagramOpen, "the typed query selected \"Open ER diagram\" and Enter ran it");
});

test("arrow keys pan the ER diagram and +/- zoom it, once focused", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  const panBefore = [db.erPanX, db.erPanY];
  h.focus("db:er-diagram");
  h.press("Right");
  assert.notDeepEqual([db.erPanX, db.erPanY], panBefore, "Right must have panned the view");
  const zoomBefore = db.erZoom;
  h.press("+");
  assert.ok(db.erZoom > zoomBefore, "+ must have zoomed in");
  h.press("-");
  h.press("-");
  assert.ok(db.erZoom < zoomBefore, "- must zoom back out below the post-+ level");
});

test("dragging the ER diagram pans it by the pointer's movement", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  const [x0, y0] = [db.erPanX, db.erPanY];
  h.dragAt([40, 12], [47, 15]);
  assert.deepEqual([db.erPanX - x0, db.erPanY - y0], [7, 3]);
  assert.equal(db.erZoom, 1, "a drag only pans");
});

test("the scroll wheel zooms the ER diagram, keeping the point under the cursor fixed", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  h.scrollAt(40, 12, 1);
  assert.ok(db.erZoom > 1, "wheel up zooms in");
  h.scrollAt(40, 12, -1);
  h.scrollAt(40, 12, -1);
  assert.ok(db.erZoom < 1, "wheel down zooms out");
});

test("wheel zoom is anchored at the cursor: the design point under it stays put", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  // The cursor's design-space point is (cursor - pan) / scale; scale is
  // proportional to zoom, so (cursor - pan) / zoom must not change. The
  // point is widget-local, as the wheel event delivers it.
  const cursor = [40, 12];
  const anchored = () => [(cursor[0] - db.erPanX) / db.erZoom, (cursor[1] - db.erPanY) / db.erZoom];
  const before = anchored();
  db["_erZoomAt"](1, cursor[0], cursor[1]);
  const after = anchored();
  assert.ok(db.erZoom > 1);
  assert.ok(Math.abs(after[0] - before[0]) < 1e-6 && Math.abs(after[1] - before[1]) < 1e-6, `${before} -> ${after}`);
});

test("Reset view restores the ER diagram's initial pan and zoom", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  h.focus("db:er-diagram");
  h.press("Right");
  h.press("+");
  assert.notEqual(db.erZoom, 1);
  h.find({ id: "er:reset-view" }).click();
  assert.deepEqual([db.erPanX, db.erPanY, db.erZoom], [4, 4, 1]);
});

test("ER diagram is a workspace tab: the toolbar is hidden, and closing the tab returns to the query", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  h.refresh();
  assert.ok(db.erDiagramOpen);
  h.assertText("ER Diagram");
  assert.throws(() => h.find({ id: "db:toolbar", role: "toolbar" }), "the query toolbar must be hidden on a non-query tab");
  db["_closeTab"](db.activeTabIdx);
  h.refresh();
  assert.equal(db.erDiagramOpen, false);
  assert.deepEqual(db.openTabs, ["users"]);
  h.find({ id: "db:toolbar", role: "toolbar" });
  h.assertText("SELECT");
});

// --- terminal tab: mocked psql session (tab-bar coverage is below) --------

test("the terminal tab echoes a mocked \\dt response", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTerminal"]();
  h.refresh();
  for (const ch of "\\dt") h.press(ch);
  h.press("Enter");
  h.assertText("List of relations", "users", "orders", "products", "(3 rows)");
  assert.equal(db.terminalInput, "");
});

test("Backspace edits the terminal's own input line before Enter submits it", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTerminal"]();
  h.refresh();
  for (const ch of "help!") h.press(ch);
  h.press("Backspace");
  assert.equal(db.terminalInput, "help");
  h.press("Enter");
  h.assertText("You are using psql");
});

test("terminal is a workspace tab: the toolbar is hidden, and closing the tab returns to the query", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTerminal"]();
  h.refresh();
  assert.ok(db.terminalOpen);
  h.assertText("Terminal");
  assert.throws(() => h.find({ id: "db:toolbar", role: "toolbar" }), "the query toolbar must be hidden on a non-query tab");
  db["_closeTab"](db.activeTabIdx);
  h.refresh();
  assert.equal(db.terminalOpen, false);
  assert.deepEqual(db.openTabs, ["users"]);
  h.find({ id: "db:toolbar", role: "toolbar" });
  h.assertText("SELECT");
});

// --- multi-statement query tab: collapsible MultiSectionView sections --------

test("Query > Multi-Statement Results shows all three independent result sets", () => {
  const db = new DbClientApp(100, 44);
  const h = harness(db.app);
  db["_openMultiQuery"]();
  h.refresh();
  h.assertText(
    "Result Set 1",
    "Ada Lovelace",
    "Result Set 2",
    "101",
    "Result Set 3",
    "SKU-100",
    "SELECT id, name, email FROM users LIMIT 3;",
  );
});

test("multi-statement tab is a workspace tab: the toolbar is hidden, and closing the tab returns to the query", () => {
  const db = app();
  const h = harness(db.app);
  db["_openMultiQuery"]();
  h.refresh();
  assert.ok(db.multiQueryOpen);
  h.assertText("Multi-statement Query");
  assert.throws(() => h.find({ id: "db:toolbar", role: "toolbar" }), "the query toolbar must be hidden on a non-query tab");
  db["_closeTab"](db.activeTabIdx);
  h.refresh();
  assert.equal(db.multiQueryOpen, false);
  assert.deepEqual(db.openTabs, ["users"]);
  h.find({ id: "db:toolbar", role: "toolbar" });
  h.assertText("SELECT");
});

// --- reorderable tabs for opened tables (real TabBar/TabBarEvent) ---------

test("opening a second table adds a real tab; the first table's tab is still there", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  h.refresh();
  h.assertText("users×", "orders×"); // × is the close glyph (x)
  assert.deepEqual(db.openTabs, ["users", "orders"]);
  assert.equal(db.activeTabIdx, 1);
});

test("clicking an inactive tab activates it and switches the body", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  h.refresh();
  h.clickText("users×");
  assert.equal(db.selectedTable, "users");
  assert.equal(db.activeTabIdx, 0);
});

test("a real drag on the tab bar reorders the tabs", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  h.refresh();
  const headerY = h.screenLines().findIndex((line) => line.includes("users×") && line.includes("orders×"));
  assert.notEqual(headerY, -1, `no tab bar row painted:\n${h.screen()}`);
  const line = h.screenLines()[headerY];
  const usersX = line.indexOf("users×");
  const ordersX = line.indexOf("orders×");
  h.dispatch({ MouseDown: { button: "Left", position: { x: usersX, y: headerY }, modifiers: {} } });
  h.dispatch({
    MouseMoved: { position: { x: ordersX + 3, y: headerY }, buttons: { left: true, right: false, middle: false } },
  });
  h.dispatch({ MouseUp: { button: "Left", position: { x: ordersX + 3, y: headerY } } });
  assert.deepEqual(db.openTabs, ["orders", "users"], `expected a real reorder, got ${JSON.stringify(db.openTabs)}`);
});

test("closing the active tab lands on its left neighbour, and closing the last tab clears the view", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  db["_openTable"]("products", true);
  h.refresh();
  assert.deepEqual(db.openTabs, ["users", "orders", "products"]);
  assert.equal(db.activeTabIdx, 2);
  db["_closeTab"](2);
  assert.deepEqual(db.openTabs, ["users", "orders"]);
  assert.equal(db.selectedTable, "orders", "closing the active last tab must land on its left neighbour");
  db["_closeTab"](1);
  db["_closeTab"](0);
  assert.deepEqual(db.openTabs, []);
  assert.equal(db.selectedTable, null, "closing the last tab must clear the view");
});

test("closing an active middle tab also lands on its left neighbour, not its right", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  db["_openTable"]("products", true);
  h.refresh();
  db["_activateTab"](1); // "orders"
  assert.equal(db.selectedTable, "orders");
  db["_closeTab"](1);
  assert.deepEqual(db.openTabs, ["users", "products"]);
  assert.equal(db.selectedTable, "users", "closing an active middle tab must land on its left neighbour, not its right");
});

test("closing the active first tab lands on the new first tab", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTable"]("orders", true);
  h.refresh();
  db["_activateTab"](0); // "users"
  db["_closeTab"](0);
  assert.deepEqual(db.openTabs, ["orders"]);
  assert.equal(db.selectedTable, "orders", "closing the active first tab must land on the new first tab");
});

// --- toast: wired only where the Rust port's own push_toast call sites apply ---

test("switching connections shows a real \"Connected\" toast", () => {
  const db = app();
  const h = harness(db.app);
  h.dispatch({ Form: ["db:connection", { ComboBoxTextChanged: { id: "db:connection", value: "Analytics (read-only)" } }] });
  h.dispatch({ Form: ["db:connection", { ComboBoxCommitted: { id: "db:connection", value: "Analytics (read-only)" } }] });
  h.assertText("Connected: Analytics (read-only)");
});

test("saving settings shows a real \"Settings saved\" toast", () => {
  const db = app();
  const h = harness(db.app);
  clickSettingsGear(h);
  h.find({ id: "db:settings:save" }).click();
  h.assertText("Settings saved");
});

test("a toast auto-dismisses after TOAST_TICKS ticks", () => {
  const db = app();
  const h = harness(db.app);
  clickSettingsGear(h);
  h.find({ id: "db:settings:save" }).click();
  h.assertText("Settings saved");
  h.tick(23);
  h.assertText("Settings saved");
  h.tick(1);
  h.assertNotText("Settings saved");
  assert.equal(db.toastTicksLeft, 0);
});

// --- connections grid: a real IconGrid alternate to the sidebar tree ---------

test("the List/Grid toggle switches the sidebar between the tree and a connections grid", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("▾"); // the tree's own expand glyph -- confirms it's showing by default
  h.find({ id: "db:sidebar:view:grid" }).click();
  assert.equal(db.sidebarViewMode, "Grid");
  // The sidebar's own 0.25 split ratio leaves each card too narrow for its
  // full "name -- N tables" label, so `IconGrid::paint_cells`'s own TUI
  // truncation (confirmed in icon_grid.rs's own doc) kicks in -- assert
  // the real descriptor content instead of the truncated screen text.
  const grid = h.find({ id: "db:conngrid", role: "icon_grid" });
  const items = grid.get("items") as { label: { spans: { text: string }[] } }[];
  assert.deepEqual(
    items.map((i) => i.label.spans[0].text),
    ["Local Postgres — 3 tables", "Analytics (read-only) — 2 tables"],
  );
  h.assertNotText("▾");
  h.find({ id: "db:sidebar:view:tree" }).click();
  assert.equal(db.sidebarViewMode, "Tree");
  h.assertText("▾");
});

test("activating a card in the connections grid switches the active connection, same as the tree", () => {
  const db = app();
  const h = harness(db.app);
  h.find({ id: "db:sidebar:view:grid" }).click();
  h.focus("db:conngrid");
  h.press("Right"); // move the 2D cursor from Local Postgres (idx 0) to Analytics (read-only) (idx 1)
  h.press("Enter"); // Enter fires ItemActivated, per icon_grid.rs's own handle_key
  assert.equal(db.connections[db.connectionIdx].name, "Analytics (read-only)");
  h.find({ id: "db:sidebar:view:tree" }).click();
  h.assertText("sessions"); // Analytics (read-only)'s own table, proves the switch was real
});

// --- export wizard: format select + checkboxes (ready tier) -> the real
// OS-native folder dialog (PathPicker/FolderPicker has no embeddable wire
// descriptor at all, permanently blocked as quadraui#3422 -- the native
// dialog is the sanctioned replacement) -> progress (a `rawLeaf`) -> a
// real completion toast --------------------------------------------------

function tmpDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), "quadraui-node-export-wizard-"));
}

test("the export wizard guards on having no open table, via a real toast", () => {
  const db = app();
  const h = harness(db.app);
  db.selectedTable = null; // the constructor opens "users" by default -- clear it
  h.refresh();
  h.clickText("Query");
  h.clickText("Export Results...");
  assert.equal(db.exportWizardOpen, false);
  h.assertText("Run a query with results first");
});

test("Export Results... walks Format -> Destination -> Progress -> a real completion toast", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Query");
  h.clickText("Export Results...");
  assert.ok(db.exportWizardOpen);
  assert.equal(db.exportStep, "Format");
  h.assertText('Export 3 rows from "users"'); // the real queryRows.length for "users"

  const FORM = "db:export:form";
  h.dispatch({ Form: [FORM, { DropdownChanged: { id: "db:export:format", selected_idx: 1 } }] }); // JSON
  h.dispatch({ Form: [FORM, { ToggleChanged: { id: "db:export:headers", value: false } }] });
  assert.equal(db.exportFormatIdx, 1);
  assert.equal(db.exportIncludeHeaders, false);

  h.find({ id: "db:export:next" }).click();
  assert.equal(db.exportStep, "Destination");
  h.assertText("users.json"); // the format change carried through to the destination preview

  // `.find(...).click()` resolves a button by its own label text via
  // `clickText`, nth=0 -- "Export" also appears in this pane's own title
  // ("Export results") and summary line ("Export 3 rows..."), so the
  // bracket-wrapped button glyphs disambiguate the real button.
  h.clickText("[ Export ]");
  assert.equal(db.exportStep, "Progress");
  assert.equal(db.exportProgressPct, 0);
  h.find({ id: "db:export:finish" }).click(); // not done yet -- no-op
  assert.ok(db.exportWizardOpen);
  h.tick(2);
  assert.equal(db.exportProgressPct, 40, "the bar advances one step per tick");
  h.assertText("Exporting... 40%");
  h.tick(3);
  assert.equal(db.exportProgressPct, 100);
  h.assertText("Exporting... 100%");

  h.find({ id: "db:export:finish" }).click();
  assert.equal(db.exportWizardOpen, false);
  h.assertText("Exported 3 rows to users.json");
});

test("the Back button on the Destination step returns to Format without losing the format choice", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Query");
  h.clickText("Export Results...");
  h.dispatch({
    Form: ["db:export:form", { DropdownChanged: { id: "db:export:format", selected_idx: 2 } }], // SQL
  });
  h.find({ id: "db:export:next" }).click();
  assert.equal(db.exportStep, "Destination");
  h.find({ id: "db:export:back" }).click();
  assert.equal(db.exportStep, "Format");
  assert.equal(db.exportFormatIdx, 2, "the format choice must survive a Back");
});

test("Cancel on the Format step closes the wizard without exporting anything", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("Query");
  h.clickText("Export Results...");
  h.find({ id: "db:export:cancel" }).click();
  assert.equal(db.exportWizardOpen, false);
  assert.equal(db.message, "export cancelled");
});

// The deferred, handler-safe `actions().showFolderDialog` call can't be
// driven through a normal UI-event dispatch (it opens a real nested
// dialog loop) -- `h.qui.queueDialogEvents([...])` is this repo's own
// real headless mechanism for it (`tests/platform.test.ts`'s
// `actions().showFolderDialog resolves ... via its callback` tests), not
// a stand-in: it's the same `TuiDriver::queue_dialog_events` scripting
// hook the dialog's own nested loop reads from on every backend.

test("Browse opens the real OS-native folder dialog; a selected path updates the destination", () => {
  const db = app();
  const h = harness(db.app);
  const dir = tmpDir();
  fs.mkdirSync(path.join(dir, "exports"));
  db.exportDestination = dir; // the dialog opens rooted at `this.exportDestination`
  h.clickText("Query");
  h.clickText("Export Results...");
  h.find({ id: "db:export:next" }).click();

  h.qui.queueDialogEvents([
    { KeyPressed: { key: { Char: "e" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } },
    { KeyPressed: { key: { Char: "x" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } },
    { KeyPressed: { key: { Char: "p" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } },
    { KeyPressed: { key: { Named: "Enter" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } },
  ]);
  h.find({ id: "db:export:browse" }).click();

  assert.equal(db.exportDestination, path.join(dir, "exports"));
});

test("Escape-cancelling the folder dialog leaves the destination unchanged", () => {
  const db = app();
  const h = harness(db.app);
  const before = db.exportDestination;
  h.clickText("Query");
  h.clickText("Export Results...");
  h.find({ id: "db:export:next" }).click();

  h.qui.queueDialogEvents([{ KeyPressed: { key: { Named: "Escape" }, modifiers: { shift: false, ctrl: false, alt: false, cmd: false }, repeat: false } }]);
  h.find({ id: "db:export:browse" }).click();

  assert.equal(db.exportDestination, before);
});

// --- toolbar parity with the Rust port: Format / Auto-run / New Conn / Export ----

test("the toolbar carries Save, Run, Auto-run, Format, New Conn and Export like the Rust port", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("Save", "Run", "Auto-run", "Format", "New Conn", "Export");
  assert.equal(db.settings.rowLimit, 100, "the default row limit is the Rust port's 100");
  h.assertText("LIMIT 100");
});

test("Format upper-cases SQL keywords, like the Rust port's format_sql", () => {
  const db = app();
  const h = harness(db.app);
  db.doc.setText("select  *   from users limit 5;");
  h.refresh();
  toolbarButton(h, "Format").click();
  assert.equal(db.doc.getText(), "SELECT * FROM users LIMIT 5;");
  h.assertText("formatted SQL");
});

test("Auto-run toggles, and once on a keystroke in the editor re-runs the query", () => {
  const db = app();
  const h = harness(db.app);
  assert.equal(db.autoRun, false);
  toolbarButton(h, "Auto-run").click();
  assert.equal(db.autoRun, true);
  db.message = "";
  h.focus("db:editor");
  h.type("x");
  assert.match(db.message, /ran query against users/);
});

test("New Conn opens the pane; Connect adds a labelled connection and switches to it", () => {
  const db = app();
  const h = harness(db.app);
  toolbarButton(h, "New Conn").click();
  assert.ok(db.newConnOpen);
  h.assertText("Name", "Type", "SQLite", "Postgres", "MySQL", "Host", "Port", "Password", "Connect");
  const FORM = "db:newconn:form";
  h.dispatch({ Form: [FORM, { TextInputChanged: { id: "db:newconn:name", value: "Prod" } }] });
  h.dispatch({ Form: [FORM, { TextInputChanged: { id: "db:newconn:user", value: "ada" } }] });
  h.dispatch({ Form: [FORM, { RadioChanged: { id: "db:newconn:type", selected: 2 } }] });
  h.dispatch({ Form: [FORM, { NumberChanged: { id: "db:newconn:port", value: 3307 } }] });
  // The dialog's own content, not the main tree -- `h.find`'s query walks
  // only `app._render()`'s wire, which a `showDialog`-opened overlay never
  // joins; a real screen-text click reaches it the same way a user would.
  h.clickText("Connect");
  assert.equal(db.newConnOpen, false);
  assert.equal(db.connections[db.connectionIdx].name, "Prod (MySQL ada@localhost:3307)");
  h.assertText("Connected: Prod (MySQL ada@localhost:3307)");
});

test("New Conn refuses an empty name with an error toast", () => {
  const db = app();
  const h = harness(db.app);
  toolbarButton(h, "New Conn").click();
  h.clickText("Connect");
  assert.ok(db.newConnOpen, "the pane stays open");
  h.assertText("Connection needs a name");
});

test("the Export button opens the export wizard", () => {
  const db = app();
  const h = harness(db.app);
  toolbarButton(h, "Export").click();
  assert.ok(db.exportWizardOpen);
});

test("the palette lists the Rust port's action set, in its order", () => {
  const db = app();
  const h = harness(db.app);
  h.press("k", { ctrl: true });
  h.assertText("Format SQL", "New connection", "New Query (multi-statement)", "events", "sessions");
});

test("the Line numbers setting shows and hides the editor gutter", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("1 SELECT");
  db.settings.lineNumbers = false;
  h.refresh();
  h.assertNotText("1 SELECT");
});

test("the performance tab starts with the Rust port's 8 runs; Run benchmark appends one and caps at 10", () => {
  const db = app();
  const h = harness(db.app);
  db["_openPerformance"]();
  h.refresh();
  h.assertText("8 runs", "avg 57ms", "last 55ms", "Run benchmark");
  h.find({ id: "db:perf-run" }).click();
  assert.equal(db.perfRuns.length, 8, "the run is pending behind a spinner");
  h.assertText("Running...");
  const spinner = h.find({ id: "db:perf-spinner" });
  assert.equal(spinner.get("frame_idx"), 0);
  h.tick(3);
  assert.equal(h.find({ id: "db:perf-spinner" }).get("frame_idx"), 3, "the spinner advances once per tick");
  h.tick(4);
  assert.equal(db.perfRuns.length, 9);
  h.assertText("9 runs", "Run benchmark");
  assert.throws(() => h.find({ id: "db:perf-spinner" }));
  h.find({ id: "db:perf-run" }).click();
  h.tick(7);
  h.find({ id: "db:perf-run" }).click();
  h.tick(7);
  assert.equal(db.perfRuns.length, 10, "the oldest run is evicted past the cap");
  assert.equal(db.perfRuns[0].id, 2);
  assert.equal(db.perfRuns[9].id, 11);
});

test("the editor's gutter text is the bare line number (a trailing space is clipped off-pane by the pixel painter)", () => {
  const db = app();
  const h = harness(db.app);
  const lines = h.find({ id: "db:editor" }).get("lines") as { gutter_text: string }[];
  assert.equal(lines[0].gutter_text, "1");
});

test("the results table is bordered and striped with the first row selected, like the Rust port", () => {
  const db = app();
  const h = harness(db.app);
  const table = h.find({ id: "db:results", role: "data_table" });
  assert.equal(table.get("bordered"), true);
  assert.equal(table.get("striped"), true);
  assert.equal(table.get("selected_idx"), 0);
});

// --- quick-win parity with the Rust port's chrome -----------------------------

test("the tab strip carries the reference accent (#0078d4) for the active tab", () => {
  const db = app();
  const h = harness(db.app);
  const tabs = h.find({ id: "db:tabs", role: "tab_bar" });
  assert.deepEqual(tabs.get("active_accent"), { r: 0, g: 120, b: 212, a: 255 });
});

test("the theme pins the Rust port's chrome tokens", () => {
  const { APP_THEME } = require("../examples/db_client_app.ts");
  assert.equal(APP_THEME.accent_fg, "#0078d4");
  assert.equal(APP_THEME.accent_bg, "#0078d4");
  assert.equal(APP_THEME.tab_bar_bg, "#191919");
  assert.equal(APP_THEME.separator, "#3a3a3a");
});

test("Nerd Fonts stay off by default and opt in through enableNerdFontsGuess", () => {
  const db = app();
  assert.equal(db.app.qui.nerdFontsEnabled(), false);
  db.enableNerdFontsGuess();
  assert.equal(db.app.qui.nerdFontsEnabled(), process.platform !== "win32");
});

// --- .sql file drop -----------------------------------------------------------

test("dropping a .sql file loads it into the editor; other files are ignored", () => {
  const db = app();
  const h = harness(db.app);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "dbdrop-"));
  const sql = path.join(dir, "report.sql");
  fs.writeFileSync(sql, "SELECT id\nFROM orders;\n");
  h.dispatch({ FilesDropped: { paths: [path.join(dir, "notes.txt")], position: { x: 5, y: 5 } } });
  h.assertNotText("FROM orders;");
  h.dispatch({ FilesDropped: { paths: [path.join(dir, "notes.txt"), sql], position: { x: 5, y: 5 } } });
  h.assertText("SELECT id", "FROM orders;");
  assert.match(db.message, /^loaded .*report\.sql$/);
});

test("dropping an unreadable .sql path reports the failure and keeps the buffer", () => {
  const db = app();
  const h = harness(db.app);
  h.dispatch({ FilesDropped: { paths: ["/nonexistent/x.sql"], position: { x: 1, y: 1 } } });
  assert.match(db.message, /^failed to load /);
  h.assertText("SELECT * FROM users");
});

// --- shell chrome: activity bar, sidebar panels, Output/Terminal bottom panel --

test("the activity bar switches the sidebar panel; Explorer brings the tree back", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("EXPLORER", "CONNECTIONS");
  const lines = h.screenLines();
  const row = lines.findIndex((l) => l.slice(0, 3).includes("H"));
  h.clickAt(lines[row].slice(0, 3).indexOf("H"), row);
  assert.equal(db.activePanel, "panel:history");
  h.assertText("QUERY HISTORY", "Recent queries");
  h.assertNotText("CONNECTIONS");
  const back = h.screenLines().findIndex((l) => l.slice(0, 3).includes("D"));
  h.clickAt(h.screenLines()[back].slice(0, 3).indexOf("D"), back);
  assert.equal(db.activePanel, "panel:connections");
  h.assertText("CONNECTIONS");
});

test("status messages are logged to the Output tab", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("OUTPUT", "TERMINAL");
  db["_openTable"]("orders", false);
  db.message = "opened orders";
  h.refresh();
  assert.ok(db.outputLog.includes("opened orders"));
  h.assertText("opened orders");
});

test("the Terminal tab takes keystrokes and shows the mocked response in the bottom panel", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("TERMINAL");
  assert.equal(db.bottomTab, "bottom:terminal");
  for (const ch of "\\dt") h.press(ch);
  h.press("Enter");
  h.assertText("List of relations", "(3 rows)");
  assert.equal(db.terminalOpen, false, "the full-pane terminal stays closed");
  h.clickText("OUTPUT");
  assert.equal(db.bottomTab, "bottom:output");
});

// --- title bar / status bar in the shell chrome, View menu ----------------------

test("the menu bar is the title bar's top row and the status bar is the last row", () => {
  const db = app();
  const h = harness(db.app);
  const lines = h.screenLines();
  if (lines[lines.length - 1] === "") lines.pop();
  assert.ok(lines[0].includes("File") && lines[0].includes("View"), lines[0]);
  assert.ok(lines[lines.length - 1].includes("Local Postgres"), "status bar is the frame's last row");
  assert.ok(lines[lines.length - 1].includes("rows"));
});

test("View > Toggle Sidebar and Toggle Bottom Panel use the shell control", () => {
  const db = app();
  const h = harness(db.app);
  const settle = () => {
    db.app.qui.step();
    h.refresh();
  };
  h.assertText("CONNECTIONS", "OUTPUT");
  h.clickText("View");
  h.clickText("Toggle Sidebar");
  settle();
  h.assertNotText("CONNECTIONS");
  h.clickText("View");
  h.clickText("Toggle Bottom Panel");
  settle();
  h.assertNotText("OUTPUT");
  h.clickText("View");
  h.clickText("Toggle Sidebar");
  settle();
  h.assertText("CONNECTIONS");
});

test("View > Show Terminal Panel switches the bottom panel to the Terminal tab", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("View");
  h.clickText("Show Terminal Panel");
  db.app.qui.step();
  h.refresh();
  assert.equal(db.bottomTab, "bottom:terminal");
  for (const ch of "\\dt") h.press(ch);
  h.press("Enter");
  h.assertText("List of relations");
});

test("the results grid asks for the Rust app's row pitch and a one-cell inset on a terminal", () => {
  const db = app();
  const h = harness(db.app);
  const grid = h.find({ id: "db:results", role: "data_table" });
  assert.equal(grid.get("row_height"), 28);
  assert.equal(grid.get("cell_padding_x"), 1);
});

test("on a pixel host the results grid's cell padding is 8 pixels", () => {
  const db = new DbClientApp(100, 30, { pixelHost: true });
  const h = harness(db.app);
  assert.equal(h.find({ id: "db:results", role: "data_table" }).get("cell_padding_x"), 8);
});

test("the toolbar is one group plus a separator, like the Rust port's build_toolbar", () => {
  const db = app();
  const h = harness(db.app);
  const bar = h.find({ id: "db:toolbar", role: "toolbar" });
  assert.deepEqual(bar.buttonLabels, ["Save", "Run", "Auto-run", "Format", "New Conn", "Export"]);
});

test("a window too narrow for the toolbar folds it behind a chevron whose menu runs the action", () => {
  const db = new DbClientApp(45, 30);
  const h = harness(db.app);
  h.assertNotText("Export");
  h.clickText("»");
  h.assertText("Export");
  h.clickText("Export");
  assert.ok(db.exportWizardOpen, "the Export action ran");
});

// --- the menus' Ctrl shortcuts work from the keyboard, not just as labels ----

test("Ctrl+S saves, like File > Save Query", () => {
  const db = app();
  const h = harness(db.app);
  h.press("s", { ctrl: true });
  assert.equal(db.message, "query saved");
});

test("Ctrl+B toggles the sidebar, like View > Toggle Sidebar", () => {
  const db = app();
  const h = harness(db.app);
  h.assertText("CONNECTIONS");
  h.press("b", { ctrl: true });
  db.app.qui.step();
  h.refresh();
  h.assertNotText("CONNECTIONS");
  h.press("b", { ctrl: true });
  db.app.qui.step();
  h.refresh();
  h.assertText("CONNECTIONS");
});

test("Ctrl+T and Ctrl+W reach the same handlers as File > New Query and Close Tab", () => {
  const db = app();
  const h = harness(db.app);
  const calls: string[] = [];
  const original = db["_onMenuActivate"].bind(db);
  db["_onMenuActivate"] = (id: string) => (calls.push(id), original(id));
  h.press("t", { ctrl: true });
  h.press("w", { ctrl: true });
  assert.deepEqual(calls, ["menu:file:new-query", "menu:file:close-tab"]);
});

test("Cmd answers like Ctrl: Cmd+K opens the palette and Cmd+T reaches New Query", () => {
  const db = app();
  const h = harness(db.app);
  const calls: string[] = [];
  const original = db["_onMenuActivate"].bind(db);
  db["_onMenuActivate"] = (id: string) => (calls.push(id), original(id));
  h.press("t", { meta: true });
  assert.deepEqual(calls, ["menu:file:new-query"]);
  h.press("k", { meta: true });
  assert.ok(db.paletteOpen);
});

// --- AI assistant panel ------------------------------------------------------

test("View > Toggle AI Assistant shows the chat with its greeting, and again returns to the explorer", () => {
  const db = app();
  const h = harness(db.app);
  h.clickText("View");
  h.clickText("Toggle AI Assistant");
  h.assertText("Hi!");
  h.clickText("View");
  h.clickText("Toggle AI Assistant");
  h.assertText("CONNECTIONS");
});

test("a question gets a markdown reply after the thinking delay, with chips that load the editor", () => {
  const db = new DbClientApp(100, 60);
  const h = harness(db.app);
  h.clickText("View");
  h.clickText("Toggle AI Assistant");
  db._onAiSubmit("why is this slow");
  assert.equal(db.aiChat.fields.busy, true);
  h.tick(9);
  assert.equal(db.aiChat.fields.busy, true);
  h.tick(1);
  assert.equal(db.aiChat.fields.busy, false);
  h.assertText("sequential");
  h.find({ id: "db:ai-chip:0" }).click();
  assert.match(db.doc.getText(), /CREATE INDEX CONCURRENTLY/);
});

test("reopening a workspace tab activates the existing one instead of adding a second", () => {
  const db = app();
  const h = harness(db.app);
  db["_openErDiagram"]();
  db["_openTable"]("orders", true);
  db["_openErDiagram"]();
  h.refresh();
  assert.deepEqual(db.openTabs, ["users", "er", "orders"]);
  assert.equal(db.activeTabIdx, 1);
});

test("clicking a workspace tab's label switches to it; clicking a table tab restores the toolbar", () => {
  const db = app();
  const h = harness(db.app);
  db["_openTerminal"]();
  h.refresh();
  h.clickText("users×");
  assert.equal(db.terminalOpen, false);
  h.find({ id: "db:toolbar", role: "toolbar" });
  h.assertText("SELECT");
  h.clickText("Terminal×");
  assert.ok(db.terminalOpen);
});

test("the Columns inspector sits beside the results and follows the active table", () => {
  const db = app();
  const h = harness(db.app);
  h.find({ id: "db:results-split" });
  h.find({ id: "db:columns" });
  h.assertText("COLUMN", "email");
  db["_openTable"]("orders", true);
  h.refresh();
  h.assertText("COLUMN", "user_");
});
