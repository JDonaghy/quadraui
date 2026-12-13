// Black-box coverage for the app layer's `CellGrid` and `Editor` builders,
// driven through `@quadraui/node/testing`'s harness: the view is built from
// typed nodes, input is the click/key a user performs, and assertions read
// the rendered frame and the callbacks the app registered.
//
// `CellGrid`'s cursor and in-progress edit are app state: the app below
// keeps whatever `onNavigate`/`onEditStart`/`onEditChange` last reported
// and sends it back on the next render, the way a real MVU app does.

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, CellGrid, Column, Editor } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

type Pos = [number, number];

function paramsApp() {
  const state = {
    rows: [
      ["page", "1"],
      ["limit", "20"],
    ],
    cursor: [0, 0] as Pos,
    anchor: null as Pos | null,
    editing: null as unknown,
  };
  const commits: Array<[number, number, string]> = [];
  const navigations: Pos[] = [];
  const cancels: Pos[] = [];
  const app = new App(40, 8, {
    view: () =>
      Column([
        CellGrid(state.rows, {
          id: "params",
          colLabels: { 0: "Key", 1: "Value" },
          showRowHeaders: false,
          cursor: state.cursor,
          selectionAnchor: state.anchor,
          editing: state.editing,
          hasFocus: true,
          onNavigate: (cursor: Pos, anchor: Pos | null) => {
            state.cursor = cursor;
            state.anchor = anchor;
            navigations.push(cursor);
          },
          onEditStart: (_row: number, _col: number, edit: unknown) => {
            state.editing = edit;
          },
          onEditChange: (_row: number, _col: number, edit: unknown) => {
            state.editing = edit;
          },
          onEditCommit: (row: number, col: number, text: string) => {
            state.editing = null;
            state.rows[row][col] = text;
            commits.push([row, col, text]);
          },
          onEditCancel: (row: number, col: number) => {
            state.editing = null;
            cancels.push([row, col]);
          },
        }),
      ]),
  });
  return { app, state, commits, navigations, cancels };
}

test("CellGrid view renders its cells and headers", () => {
  const { app } = paramsApp();
  const h = harness(app);
  const grid = h.find({ role: "cell_grid" });
  assert.equal(grid.id, "params");
  h.assertText("Key", "Value", "page", "limit", "20");
});

test("CellGrid arrow keys move the cursor and report it through onNavigate", () => {
  const { app, state, navigations } = paramsApp();
  const h = harness(app);
  h.clickText("page");
  assert.deepEqual(state.cursor, [0, 0]);

  h.press("Right");
  assert.deepEqual(state.cursor, [0, 1], JSON.stringify(navigations));
  h.press("Down");
  assert.deepEqual(state.cursor, [1, 1]);
  h.press("Left");
  assert.deepEqual(state.cursor, [1, 0]);
});

test("CellGrid editing a cell fires onEditCommit with the new value", () => {
  const { app, state, commits } = paramsApp();
  const h = harness(app);
  h.clickText("limit");
  assert.deepEqual(state.cursor, [1, 0]);
  h.press("Right");
  assert.deepEqual(state.cursor, [1, 1]);

  h.type("50");
  assert.notEqual(state.editing, null, "typing starts an inline edit");
  h.press("Enter");

  assert.deepEqual(commits, [[1, 1, "50"]]);
  assert.equal(state.editing, null);
  h.assertText("50");
  h.assertNotText("20");
});

test("CellGrid an arrow key while editing commits and moves on", () => {
  const { app, state, commits } = paramsApp();
  const h = harness(app);
  h.clickText("page");
  h.type("q");
  h.press("Down");
  assert.deepEqual(commits, [[0, 0, "q"]]);
  assert.deepEqual(state.cursor, [1, 0]);
  h.assertText("q");
});

test("CellGrid Escape cancels an edit and keeps the old value", () => {
  const { app, state, commits, cancels } = paramsApp();
  const h = harness(app);
  h.clickText("page");
  h.type("zz");
  h.press("Escape");
  assert.deepEqual(commits, []);
  assert.deepEqual(cancels, [[0, 0]]);
  assert.equal(state.editing, null);
  h.assertText("page");
  h.assertNotText("zz");
});

const JSON_BODY = '{\n  "name": "quadraui",\n  "count": 3\n}';

const KEY_STYLE = { fg: { r: 156, g: 220, b: 254, a: 255 }, font_scale: 1.0 };
const NUMBER_STYLE = { fg: { r: 181, g: 206, b: 168, a: 255 }, font_scale: 1.0 };

test("Editor view renders multi-line JSON with line numbers", () => {
  const app = new App(40, 8, { view: () => Column([Editor(JSON_BODY, { id: "body" })]) });
  const h = harness(app);
  const editor = h.find({ role: "editor" });
  assert.equal(editor.id, "body");
  h.assertText("{", '"name": "quadraui",', '"count": 3', "}");

  const lines = h.screenLines();
  const nameRow = lines.findIndex((line) => line.includes('"name"'));
  const countRow = lines.findIndex((line) => line.includes('"count"'));
  assert.equal(countRow, nameRow + 1, "each buffer line paints on its own row");
  assert.ok(lines[nameRow].trimStart().startsWith("2"), lines[nameRow]);
});

test("Editor paints the highlight spans it is given", () => {
  const highlights = [[], [{ start_byte: 2, end_byte: 8, style: KEY_STYLE }], [{ start_byte: 11, end_byte: 12, style: NUMBER_STYLE }], []];
  const app = new App(40, 8, {
    view: () => Column([Editor(JSON_BODY, { id: "body", highlights })]),
  });
  const h = harness(app);
  const lines = h.find({ role: "editor" }).get("lines") as Array<{ raw_text: string; spans: unknown[] }>;
  assert.equal(lines.length, 4);
  assert.deepEqual(lines[1].spans, highlights[1]);
  assert.deepEqual(lines[2].spans, highlights[2]);
  h.assertText('"name": "quadraui",', '"count": 3');
});

test("Editor extraCursors/extraSelections thread through to the wire payload", () => {
  const extraCursors = [{ line: 2, col: 1 }];
  const extraSelections = [{ kind: "Char", start_line: 1, start_col: 2, end_line: 1, end_col: 8 }];
  const app = new App(40, 8, {
    view: () => Column([Editor(JSON_BODY, { id: "body", extraCursors, extraSelections })]),
  });
  const h = harness(app);
  const editor = h.find({ role: "editor" });
  assert.deepEqual(editor.get("extra_cursors"), [{ view_line: 2, col: 1 }]);
  assert.deepEqual(editor.get("extra_selections"), extraSelections);
});

test("Editor extraCursors scrolled above scrollTop are omitted, like the primary cursor", () => {
  const extraCursors = [{ line: 0, col: 0 }];
  const app = new App(40, 8, {
    view: () => Column([Editor(JSON_BODY, { id: "body", scrollTop: 1, extraCursors })]),
  });
  const h = harness(app);
  const editor = h.find({ role: "editor" });
  assert.deepEqual(editor.get("extra_cursors"), []);
});

test("Editor scrollTop starts the viewport at that line", () => {
  const app = new App(40, 8, {
    view: () => Column([Editor(JSON_BODY, { id: "body", scrollTop: 2 })]),
  });
  const h = harness(app);
  h.assertText('"count": 3');
  h.assertNotText('"name"');
});

test("Editor onWheel receives the wheel gesture", () => {
  const wheels: Array<[number, number]> = [];
  const app = new App(40, 8, {
    view: () => Column([Editor(JSON_BODY, { id: "body", onWheel: (dx: number, dy: number) => wheels.push([dx, dy]) })]),
  });
  const h = harness(app);
  const [x, y] = h.locateAll('"name"')[0];
  h.dispatch({ Scroll: { delta: { x: 0, y: -3 }, position: { x, y }, modifiers: {} } });
  assert.equal(wheels.length, 1, JSON.stringify(wheels));
});

// `Editor`'s own `Interactive::handle` leaves every key unconsumed (see
// `quadraui::primitives::editor::contract`'s own doc), so it bubbles to the
// app the same plain top-level `KeyPressed` any other unclaimed key does --
// the `onEvent` escape hatch `AppOptions` documents for "a keyboard-driven
// app ... with no single widget owning the keys". An app wanting a live,
// typed-in buffer builds it from this rather than from an `Editor`-specific
// callback: track focus through `app._focusedId`, mutate its own buffer and
// highlight spans on each keystroke, and hand the updated `text`/`cursor`
// back to `Editor` on the next render.
test("Editor leaves keys unconsumed, so typing while it is focused reaches the app's onEvent", () => {
  const state = { text: "ab", cursor: 2 };
  const keysSeen: string[] = [];
  const app = new App(40, 8, {
    view: () => Column([Editor(state.text, { id: "body", cursor: { line: 0, col: state.cursor } })]),
    onEvent: (event: unknown) => {
      if (app._focusedId !== "body" || typeof event !== "object" || event === null || !("KeyPressed" in event)) {
        return;
      }
      const key = (event as { KeyPressed: { key: { Char?: string } } }).KeyPressed.key;
      if (typeof key.Char !== "string") {
        return;
      }
      keysSeen.push(key.Char);
      state.text = state.text.slice(0, state.cursor) + key.Char + state.text.slice(state.cursor);
      state.cursor += 1;
      return true;
    },
  });
  const h = harness(app);
  h.focus("body");
  h.type("!");
  assert.deepEqual(keysSeen, ["!"]);
  assert.equal(state.text, "ab!");
  h.assertText("ab!");
});
