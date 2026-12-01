// Black-box coverage for the `TreeTable` app-layer node, the Node twin of
// `quadraui-py/tests/test_app_tree_table_node.py`: the `TreeTableController`
// contract widget's lazy-children, selection, toggle and sort events reach
// the matching `on*` callback from the real event a user's gesture
// produces, with no raw `tree_table_controller` object.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, TreeTable } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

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
    expanded: ["dir"],
    foldersFirst: true,
    vimKeys: false,
    sort: [0, true],
    hasFocus: true,
    bordered: true,
    showScrollbar: false,
    sortOverride: true,
  });
  const p = payload(h);
  assert.equal(p.get("selected_id"), "dir");
  assert.deepEqual(p.get("expanded"), ["dir"]);
  assert.equal(p.get("folders_first"), true);
  assert.equal(p.get("vim_keys"), false);
  assert.deepEqual(p.get("sort"), [0, "Ascending"]);
  assert.equal(p.get("has_focus"), true);
  assert.equal(p.get("bordered"), true);
  assert.equal(p.get("show_scrollbar"), false);
  assert.equal(p.get("sort_override"), true);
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
