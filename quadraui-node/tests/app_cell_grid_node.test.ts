// Black-box coverage for the `CellGrid` app-layer node's portable sizing
// options, the Node twin of
// `quadraui-py/tests/test_app_cell_grid_node.py`: `rowHeight`/`colWidth`
// reach the wire as the portable `row_height`/`col_width` fields (not the
// surface-native `default_row_height`/`default_col_width` a hand-built
// descriptor would use), `colWidths` turns a number/`"Nfr"`/`"auto"` into
// the wire `col_sizes` map, and `rowHeights` (also portable) turns into the
// wire `row_sizes` map.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, CellGrid } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function ui(cells: string[][], options: Record<string, unknown> = {}) {
  return harness(new App(40, 12, { view: () => CellGrid(cells, { id: "grid", ...options }) }));
}

function grid(h: any) {
  return h.find({ id: "grid", role: "cell_grid" });
}

test("default rowHeight/colWidth are portable, not surface-native", () => {
  const h = ui([["a1", "b1"]]);
  const g = grid(h);
  assert.equal(g.get("row_height"), 1);
  assert.equal(g.get("col_width"), 12);
  assert.equal(g.get("default_row_height"), undefined);
  assert.equal(g.get("default_col_width"), undefined);
});

test("rowHeight/colWidth can be overridden", () => {
  const h = ui([["a1"]], { rowHeight: 2, colWidth: 20 });
  const g = grid(h);
  assert.equal(g.get("row_height"), 2);
  assert.equal(g.get("col_width"), 20);
});

test("colWidths accepts a number, an fr string and auto", () => {
  const h = ui([["name", "value", "description", "extra"]], {
    colWidths: { 0: 8, 1: "1fr", 2: "2fr", 3: "auto" },
  });
  const sizes = grid(h).get("col_sizes");
  assert.deepEqual(sizes["0"], { Fixed: 8 });
  assert.deepEqual(sizes["1"], { Fr: 1 });
  assert.deepEqual(sizes["2"], { Fr: 2 });
  // "auto" means "use this column's own default" -- no entry at all,
  // rather than a `col_sizes` value nothing on the Rust side recognises.
  assert.equal("3" in sizes, false);
});

test("colWidths omitted means no col_sizes entry at all", () => {
  const h = ui([["a1"]]);
  assert.equal(grid(h).get("col_sizes"), undefined);
});

test("rowCount/colCount default to the cells shape", () => {
  const h = ui([
    ["a1", "b1", "c1"],
    ["a2", "b2"],
  ]);
  const g = grid(h);
  assert.equal(g.get("row_count"), 2);
  // The widest row, not the first one.
  assert.equal(g.get("col_count"), 3);
});

test("rowHeights reaches the wire as the portable row_sizes map, not a surface-native row_heights one", () => {
  const h = ui([["a1"], ["a2"]], { rowHeights: { 1: 3 } });
  const g = grid(h);
  assert.deepEqual(g.get("row_sizes"), { "1": 3 });
  assert.equal(g.get("row_heights"), undefined);
});

test("an arrow key fires onNavigate with the new cursor", () => {
  const seen: unknown[] = [];
  const state = { cursor: [0, 0] as [number, number] };
  const h = harness(
    new App(40, 12, {
      view: () =>
        CellGrid(
          [
            ["a1", "b1"],
            ["a2", "b2"],
          ],
          {
            id: "grid",
            cursor: state.cursor,
            hasFocus: true,
            onNavigate: (cursor: [number, number]) => {
              state.cursor = cursor;
              seen.push(cursor);
            },
          },
        ),
    }),
  );
  h.focus("grid");
  h.press("Right");
  assert.deepEqual(seen, [[0, 1]]);
});
