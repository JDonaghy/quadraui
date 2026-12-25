// Black-box coverage for the `TreeTable` app-layer node, the Node twin of
// `quadraui-py/tests/test_app_tree_table_node.py`: the `TreeTableController`
// contract widget's lazy-children, selection, toggle and sort events reach
// the matching `on*` callback from the real event a user's gesture
// produces, with no raw `tree_table_controller` object. Multi-select,
// striping, a row window and the context-menu/column-resize callbacks
// mirror `Table`'s own coverage of the same `DataTable`-shaped behaviour.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Text, TreeTable } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

const COLUMNS = [{ title: "Name", width: { Flex: 1.0 } }];

function cell(text: string) {
  return { spans: [{ text, fg: null, bg: null }] };
}

function node(id: string, text: string, options: { hasChildren?: boolean; children?: unknown[] } = {}) {
  const { hasChildren, children } = options;
  const out: Record<string, unknown> = { id, cells: [cell(text)] };
  if (hasChildren) out.has_children = true;
  if (children !== undefined) out.children = children;
  return out;
}

/** A harness over an `App` whose whole view is one `TreeTable` node. */
function ui(nodes: unknown[], options: Record<string, unknown> = {}) {
  return harness(new App(40, 12, { view: () => TreeTable(COLUMNS, nodes, { id: "tt", ...options }) }));
}

function payload(h: any) {
  return h.find({ id: "tt", role: "tree_table_controller" });
}

test("every field reaches the descriptor", () => {
  const nodes = [node("dir", "dir", { hasChildren: true })];
  const h = ui(nodes, {
    selectedId: "dir",
    selectedIds: ["dir"],
    selectionMode: "Multi",
    expanded: ["dir"],
    foldersFirst: true,
    vimKeys: false,
    sort: [0, true],
    hasFocus: true,
    bordered: true,
    showScrollbar: false,
    minTotalWidth: 90,
    hScroll: 5,
    sortOverride: true,
    striped: true,
    window: { start: 0, total: 1 },
    scrollOffset: 0,
  });
  const p = payload(h);
  assert.equal(p.get("selected_id"), "dir");
  assert.deepEqual(p.get("selected_ids"), ["dir"]);
  assert.equal(p.get("selection_mode"), "Multi");
  assert.deepEqual(p.get("expanded"), ["dir"]);
  assert.equal(p.get("folders_first"), true);
  assert.equal(p.get("vim_keys"), false);
  assert.deepEqual(p.get("sort"), [0, "Ascending"]);
  assert.equal(p.get("has_focus"), true);
  assert.equal(p.get("bordered"), true);
  assert.equal(p.get("show_scrollbar"), false);
  assert.equal(p.get("min_total_width"), 90);
  assert.equal(p.get("h_scroll"), 5);
  assert.equal(p.get("sort_override"), true);
  assert.equal(p.get("striped"), true);
  assert.deepEqual(p.get("items_window"), { start: 0, total: 1 });
  assert.equal(p.get("scroll_offset"), 0);
  assert.deepEqual(p.get("nodes"), nodes);
});

test("expanded shows an already-loaded branch's children with no chevron click", () => {
  const nodes = [node("dir", "dir", { hasChildren: true, children: [node("child", "child item")] })];
  const h = ui(nodes, { expanded: ["dir"], hasFocus: true });
  assert.ok(h.contains("child item"));
});

test("the user's collapse stands until the app changes expanded", () => {
  const nodes = [node("dir", "dir", { hasChildren: true, children: [node("child", "child item")] })];
  const h = ui(nodes, { selectedId: "dir", expanded: ["dir"], hasFocus: true });
  assert.ok(h.contains("child item"));

  h.clickText("dir");
  h.press(" "); // collapses
  assert.ok(!h.contains("child item"));
});

test("expanded names a lazy node and requests its children with no chevron click", () => {
  const requested: string[] = [];
  const nodes = [node("dir", "dir", { hasChildren: true })];
  const h = ui(nodes, {
    selectedId: "dir",
    expanded: ["dir"],
    hasFocus: true,
    onChildrenRequested: (id: string) => requested.push(id),
  });
  h.clickText("dir"); // any claimed event syncs `expanded` and asks for the children it names
  assert.deepEqual(requested, ["dir"]);
});

test("vimKeys false disables the j/k shortcuts", () => {
  const selected: string[] = [];
  const nodes = [node("a", "alpha"), node("b", "beta")];
  const h = ui(nodes, {
    selectedId: "a",
    vimKeys: false,
    hasFocus: true,
    onSelect: (id: string) => selected.push(id),
  });
  h.clickText("alpha");
  selected.length = 0;
  h.press("j");
  assert.deepEqual(selected, [], "vimKeys: false leaves j/k to the app's own shortcuts");
  h.press("Down");
  assert.deepEqual(selected, ["b"], "the arrow keys still navigate");
});

test("sort seeds the header's indicator and a header click wins over it", () => {
  const nodes = [node("b", "beta"), node("a", "alpha")];
  const clicked: number[] = [];
  const h = ui(nodes, { sort: [0, true], hasFocus: true, onHeaderClick: (col: number) => clicked.push(col) });
  const [[, alphaY]] = h.locateAll("alpha");
  const [[, betaY]] = h.locateAll("beta");
  assert.ok(alphaY < betaY, "seeded ascending sort puts alpha above beta");

  h.clickText("Name");
  assert.deepEqual(clicked, [0]);
});

test("expanding a lazy node fires onChildrenRequested and children render indented", () => {
  const requested: string[] = [];
  const state = { nodes: [node("dir", "dir folder", { hasChildren: true })] };

  const view = () =>
    TreeTable(COLUMNS, state.nodes, {
      id: "tt",
      selectedId: "dir",
      hasFocus: true,
      onChildrenRequested: (id: string) => requested.push(id),
    });

  const h = harness(new App(40, 12, { view }));
  h.clickText("dir folder"); // focus-click the row so the widget routes keys
  h.press(" ");
  assert.deepEqual(requested, ["dir"]);
  assert.ok(h.contains("…")); // the pending-children placeholder row

  state.nodes = [
    node("dir", "dir folder", { hasChildren: true, children: [node("child", "child item")] }),
  ];
  h.refresh();
  assert.ok(h.contains("child item"));
  const [[parentX]] = h.locateAll("dir folder");
  const [[childX]] = h.locateAll("child item");
  assert.ok(childX > parentX);
});

test("onActivate fires on Enter", () => {
  const activated: string[] = [];
  const nodes = [node("a", "alpha"), node("b", "beta")];
  const h = ui(nodes, { selectedId: "a", hasFocus: true, onActivate: (id: string) => activated.push(id) });
  h.clickText("alpha");
  h.press("Enter");
  assert.deepEqual(activated, ["a"]);
});

test("onToggleExpand fires with the new expand state", () => {
  const toggled: Array<[string, boolean]> = [];
  const nodes = [node("dir", "dir", { hasChildren: true, children: [node("child", "child")] })];
  const h = ui(nodes, {
    selectedId: "dir",
    hasFocus: true,
    onToggleExpand: (id: string, expand: boolean) => toggled.push([id, expand]),
  });
  h.clickText("dir");
  h.press(" ");
  assert.deepEqual(toggled, [["dir", true]]);
  h.press(" ");
  assert.deepEqual(toggled[toggled.length - 1], ["dir", false]);
});

test("onSelect fires on arrow navigation", () => {
  const selected: string[] = [];
  const nodes = [node("a", "alpha"), node("b", "beta")];
  const h = ui(nodes, { selectedId: "a", hasFocus: true, onSelect: (id: string) => selected.push(id) });
  h.clickText("alpha");
  selected.length = 0;
  h.press("Down");
  assert.deepEqual(selected, ["b"]);
});

test("onHeaderClick fires with the clicked column", () => {
  const clicked: number[] = [];
  const nodes = [node("a", "alpha"), node("b", "beta")];
  const h = ui(nodes, { hasFocus: true, onHeaderClick: (col: number) => clicked.push(col) });
  h.clickText("Name");
  assert.deepEqual(clicked, [0]);
});

test("an id-bearing node accepts an omitted id", () => {
  const h = ui([], { hasFocus: true });
  assert.ok(h.query({ role: "tree_table_controller" }) !== null);
});

test("striped rows alternate their background", () => {
  const nodes = [node("a", "alpha"), node("b", "beta"), node("c", "cleo")];

  function bg(h: any, text: string): number[] {
    const [[x, y]] = h.locateAll(text);
    const [, back] = h.qui.cellColors(Math.floor(x), Math.floor(y)) as [number[], number[]];
    return back;
  }

  const striped = ui(nodes, { striped: true });
  assert.deepEqual(bg(striped, "alpha"), bg(striped, "cleo"));
  assert.notDeepEqual(bg(striped, "alpha"), bg(striped, "beta"));

  const plain = ui(nodes, { striped: false });
  assert.deepEqual(bg(plain, "alpha"), bg(plain, "beta"));
});

test("a right-click fires onContextMenu", () => {
  const seen: Array<[string, unknown]> = [];
  const nodes = [node("a", "alpha"), node("b", "beta")];
  const h = ui(nodes, { onContextMenu: (id: string, position: unknown) => seen.push([id, position]) });
  const [x, y] = h.locateAll("beta")[0];
  const position = { x, y };
  h.dispatch({ MouseDown: { button: "Right", position, modifiers: NO_MODS } });
  h.dispatch({ MouseUp: { button: "Right", position } });
  assert.deepEqual(
    seen.map(([id]) => id),
    ["b"],
  );
  assert.ok("x" in (seen[0][1] as object) && "y" in (seen[0][1] as object));
});

test("onColumnResized fires on a divider drag", () => {
  const seen: Array<[number, (number | null)[]]> = [];
  const nodes = [node("a", "alpha")];
  const h = ui(nodes, { onColumnResized: (col: number, overrides: (number | null)[]) => seen.push([col, overrides]) });
  h.dispatch({ TreeTableController: ["tt", { ColumnResized: { col: 0, overrides: [14.0] } }] });
  assert.deepEqual(seen, [[0, [14]]]);
});

test("a Ctrl-click after arrow keys grows the selection and fires onSelection", () => {
  const picked: string[][] = [];
  const nodes = [node("a", "alpha"), node("b", "beta"), node("c", "cleo"), node("d", "dave")];
  const h = ui(nodes, {
    selectionMode: "Multi",
    hasFocus: true,
    onSelection: (ids: string[]) => picked.push(ids),
  });
  h.clickText("alpha");
  h.press("Down");
  h.press("Down");
  const [x, y] = h.locateAll("dave")[0];
  const position = { x, y };
  h.dispatch({ MouseDown: { button: "Left", position, modifiers: { ...NO_MODS, ctrl: true } } });
  h.dispatch({ MouseUp: { button: "Left", position } });
  assert.deepEqual(picked[picked.length - 1], ["c", "d"]);
});

test("a windowed tree table asks for rows through onRowsRequested", () => {
  const total = 10_000;
  const state = { start: 0, count: 10 };
  const requests: Array<[number, number]> = [];

  const view = () => {
    const start = state.start;
    const count = state.count;
    const rowNodes = [];
    for (let i = start; i < Math.min(total, start + count); i++) rowNodes.push(node(`n${i}`, `n${i}`));
    return TreeTable(COLUMNS, rowNodes, {
      id: "tt",
      window: { start, total },
      onRowsRequested: (s: number, c: number) => {
        requests.push([s, c]);
        state.start = s;
        state.count = c;
      },
    });
  };

  const h = harness(new App(40, 12, { view }));
  assert.deepEqual(payload(h).get("items_window"), { start: 0, total });
  h.press("Tab");
  h.press("End");
  h.step();
  assert.equal(requests.length, 1, JSON.stringify(requests));
  const [start, count] = requests[0];
  assert.ok(count > 10, "the widget asks for more than the originally loaded 10 rows");
  assert.deepEqual(payload(h).get("items_window"), { start, total });
  assert.equal(payload(h).get("nodes").length, count);
});

test("a windowed branch asks for more children through onChildrenWindowRequested", () => {
  const total = 10_000;
  const state = { start: 0, count: 10 };
  const requests: Array<[string, number, number]> = [];

  const view = () => {
    const start = state.start;
    const count = state.count;
    const children = [];
    for (let i = start; i < Math.min(total, start + count); i++) children.push(node(`c${i}`, `c${i}`));
    const section = {
      id: "section",
      cells: [cell("section")],
      has_children: true,
      children,
      children_window: { start, total },
    };
    return TreeTable(COLUMNS, [section], {
      id: "tt",
      expanded: ["section"],
      onChildrenWindowRequested: (id: string, s: number, c: number) => {
        requests.push([id, s, c]);
        state.start = s;
        state.count = c;
      },
    });
  };

  const h = harness(new App(40, 12, { view }));
  assert.deepEqual(payload(h).get("nodes")[0].children_window, { start: 0, total });
  h.press("Tab");
  h.press("End");
  h.step();
  assert.equal(requests.length, 1, JSON.stringify(requests));
  const [id, start, count] = requests[0];
  assert.equal(id, "section");
  assert.ok(count > 10, "the widget asks for more than the originally loaded 10 children");
  assert.deepEqual(payload(h).get("nodes")[0].children_window, { start, total });
  // The branch's own row plus the newly loaded slice -- never the
  // 10,000-child real total.
  assert.equal(payload(h).get("nodes")[0].children.length, count);
});

function manyNodes(n: number): unknown[] {
  return Array.from({ length: n }, (_, i) => node(`n${i}`, `n${i}`));
}

test("wheel scroll fires onScroll with the new offset and reveals the row it scrolled to", () => {
  const seen: number[] = [];
  const h = harness(
    new App(40, 12, {
      view: () => TreeTable(COLUMNS, manyNodes(20), { id: "tt", onScroll: (offset: number) => seen.push(offset) }),
    }),
  );
  assert.ok(h.contains("n0"));
  assert.ok(!h.contains("n19"));
  h.scrollAt(1, 2, -1); // a forward/down notch over the body (row 0, below the header)
  assert.deepEqual(seen, [1]);
  assert.ok(!h.contains("n0"), "the first loaded row scrolled out of view");
});

test("a TreeTable whose onScroll pins scrollOffset keeps its position across a remount", () => {
  const nodes = manyNodes(20);
  const state: { scrollOffset: number | undefined; show: boolean } = { scrollOffset: undefined, show: true };
  const view = () =>
    state.show
      ? TreeTable(COLUMNS, nodes, {
          id: "tt",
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
  assert.equal(payload(h).get("scroll_offset"), scrolled);
});

test("ScrollChanged for a tree table with no onScroll falls through to onEvent", () => {
  const unclaimed: unknown[] = [];
  const h = harness(
    new App(40, 12, {
      view: () => TreeTable(COLUMNS, manyNodes(20), { id: "tt" }),
      onEvent: (event: unknown) => unclaimed.push(event),
    }),
  );
  h.scrollAt(1, 2, -1);
  assert.ok(
    unclaimed.some((event) => {
      const obj = event as Record<string, unknown>;
      const inner = obj.TreeTableController as [string, Record<string, unknown>] | undefined;
      return inner !== undefined && inner[0] === "tt" && "ScrollChanged" in inner[1];
    }),
  );
});
