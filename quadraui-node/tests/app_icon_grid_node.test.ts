// Black-box coverage for the `IconGrid` app-layer node, the Node twin of
// `quadraui-py/tests/test_app_icon_grid_node.py`: the wire shape it builds,
// arrow keys moving the 2D tile selection, and Enter/a right-click firing
// `onActivate`/`onContextMenu` through the real `event -> handle -> render`
// path.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, IconGrid } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const ICON = { glyph: "\u{1f4c4}", fallback: "F", color: null };

const NAMES = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];

function tile(name: string) {
  return {
    id: `file:${name}`,
    icon: ICON,
    label: { spans: [{ text: name, fg: null, bg: null }] },
  };
}

function items(n = NAMES.length) {
  return NAMES.slice(0, n).map(tile);
}

/**
 * A harness over an `App` whose whole view is one `IconGrid` node, laid
 * out 4 tiles wide (40-cell-wide view, 10-cell-wide tiles) -- the same
 * column count `widget_contract_icon_grid.rs`'s own `area()` picks, so
 * `Down`/`Right` move the 2D selection the same way.
 */
function ui(options: Record<string, unknown> = {}, gridItems = items()) {
  return harness(new App(40, 12, { view: () => IconGrid(gridItems, { id: "grid", tileSize: [10.0, 2.0], ...options }) }));
}

function grid(h: any) {
  return h.find({ id: "grid", role: "icon_grid" });
}

test("every field reaches the descriptor", () => {
  const h = ui({ selected: 3, hasFocus: true });
  const g = grid(h);
  assert.equal(g.get("selected_idx"), 3);
  assert.equal(g.get("has_focus"), true);
  assert.deepEqual(g.get("tile_size"), [10.0, 2.0]);
  assert.equal(g.get("items").length, NAMES.length);
});

test("omits tile_size when unset and defaults selected and focus", () => {
  const h = harness(new App(40, 12, { view: () => IconGrid(items(), { id: "grid" }) }));
  const g = grid(h);
  assert.equal(g.get("tile_size"), undefined);
  assert.equal(g.get("selected_idx"), 0);
  assert.equal(g.get("has_focus"), false);
});

test("scrollOffset reaches the descriptor and is omitted when unset", () => {
  const h = ui({ scrollOffset: 2 });
  assert.equal(grid(h).get("scroll_offset"), 2);
  assert.equal(grid(ui()).get("scroll_offset"), undefined);
});

test("wheel scroll reports the new offset and paints the row it reveals", () => {
  // 4 columns x 2 visible rows (a 40-wide/4-cell view over 10-wide tiles,
  // a 4-tall/2-cell view over 2-tall tiles) against 12 tiles -- one row
  // taller than the viewport, so a wheel notch has somewhere new to
  // scroll to.
  const gridItems = Array.from({ length: 12 }, (_, i) => tile(`item${i}`));
  const received: unknown[] = [];
  const h = harness(
    new App(40, 4, {
      view: () => IconGrid(gridItems, { id: "grid", tileSize: [10.0, 2.0] }),
      onEvent: (event: unknown) => received.push(event),
    }),
  );
  assert.ok(h.contains("item0"));
  assert.ok(!h.contains("item8"), "the third row starts below the 2-row viewport");

  h.scrollAt(1.0, 1.0, -1.0); // a forward/down notch over the grid's body
  // The event comes from the grid's own widget handling, so it carries
  // the `widget_body` hit every widget-emitted event does.
  const stripped = received.map((event) => {
    const { hit: _hit, ...rest } = event as Record<string, unknown>;
    return rest;
  });
  assert.deepEqual(stripped, [{ ScrollOffsetChanged: { widget: "grid", new_offset: 1 } }]);
  assert.ok(h.contains("item8"));
  assert.ok(!h.contains("item0"));
});

test("arrow keys move the selection in two dimensions", () => {
  const seen: number[] = [];
  const h = ui({ onSelect: (idx: number) => seen.push(idx) });
  h.press("Tab"); // focuses the grid -- the only tab stop in this view
  h.press("Down");
  h.press("Right");
  h.press("Down");
  assert.deepEqual(seen, [4, 5, 7]);
});

test("Enter fires onActivate on the selected tile", () => {
  const activated: number[] = [];
  const h = ui({ onActivate: (idx: number) => activated.push(idx) });
  h.press("Tab");
  h.press("Right");
  h.press("Right");
  h.press("Enter");
  assert.deepEqual(activated, [2]);
});

test("right click fires onContextMenu", () => {
  const seen: Array<[number, unknown]> = [];
  const h = ui({ onContextMenu: (idx: number, position: unknown) => seen.push([idx, position]) });
  const [[x, y]] = h.locateAll("bravo");
  const position = { x, y };
  h.dispatch({ MouseDown: { button: "Right", position, modifiers: {} } });
  h.dispatch({ MouseUp: { button: "Right", position } });
  assert.deepEqual(seen.map(([idx]) => idx), [1]);
  assert.ok("x" in (seen[0][1] as object) && "y" in (seen[0][1] as object));
});
