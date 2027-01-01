// Black-box coverage for `../js/testing.ts` on a `Tree` with `rowActions`,
// which renders as the `row_action_tree` wire kind: its rows, selection and
// row verbs read and act through the inner tree, and `Row.pressAction`
// delivers the row's action the way a click on the painted button does.

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Tree } = require("@quadraui/node/app");
const { WidgetNotFoundError, harness } = require("@quadraui/node/testing");

function line(text: string) {
  return { spans: [{ text, fg: null, bg: null }] };
}

function treeRow(path: number[], text: string, expanded = false) {
  return { path, indent: path.length - 1, icon: null, text: line(text), badge: null, is_expanded: expanded };
}

function action(id: string, glyph: string) {
  return { id, icon: { glyph, fallback: glyph }, visibility: "Always" };
}

/** A sidebar tree whose rows carry a pin/unpin button. */
class PinnedSidebar {
  log: unknown[] = [];
  pinned = new Set<string>(["veg"]);
  selected: number[] | null = [1];
  app: any;

  constructor() {
    this.app = new App(40, 8, { view: () => this.view() });
  }

  view() {
    const names = ["fruit", "veg", "grain"];
    return Tree(
      names.map((name, i) => treeRow([i], name, i === 0)),
      {
        id: "sidebar:tree",
        selectedPath: this.selected,
        rowActions: names.map((name, i) => ({
          path: [i],
          actions: [this.pinned.has(name) ? action("unpin", "U") : action("pin", "P")],
        })),
        onClick: (path: unknown) => this.log.push(["click", path]),
        onSelect: (path: unknown) => this.log.push(["select", path]),
        onActivate: (path: unknown) => this.log.push(["activate", path]),
        onToggleExpand: (path: unknown) => this.log.push(["toggle", path]),
        onRowAction: (path: number[], actionId: string) => {
          this.log.push(["action", path, actionId]);
          const name = names[path[0]];
          if (actionId === "pin") {
            this.pinned.add(name);
          } else {
            this.pinned.delete(name);
          }
        },
      },
    );
  }
}

test("a row_action_tree reports its inner tree's rows and selection", () => {
  const h = harness(new PinnedSidebar().app);
  const tree = h.find({ id: "sidebar:tree" });

  assert.equal(tree.role, "row_action_tree");
  assert.deepEqual(tree.rowTexts, ["fruit", "veg", "grain"]);
  assert.deepEqual(tree.row("grain").path, [2]);
  assert.equal(tree.row("fruit").expanded, true);
  assert.equal(tree.selectedRow?.text, "veg");
});

test("a row_action_tree's row verbs deliver the tree's events under its own id", () => {
  const sidebar = new PinnedSidebar();
  const h = harness(sidebar.app);
  const tree = h.find({ id: "sidebar:tree" });

  tree.row("fruit").activate();
  tree.row("fruit").toggle();
  tree.row("grain").click();
  tree.row("grain").select();

  assert.deepEqual(sidebar.log, [
    ["activate", [0]],
    ["toggle", [0]],
    ["click", [2]],
    ["select", [2]],
  ]);
});

test("Row.actions lists the row's action ids", () => {
  const h = harness(new PinnedSidebar().app);
  const tree = h.find({ id: "sidebar:tree" });

  assert.deepEqual(tree.row("fruit").actions, ["pin"]);
  assert.deepEqual(tree.row("veg").actions, ["unpin"]);
});

test("pressAction fires onRowAction and nothing else, and the re-render swaps the button", () => {
  const sidebar = new PinnedSidebar();
  const h = harness(sidebar.app);

  h.find({ id: "sidebar:tree" }).row("fruit").pressAction("pin");

  assert.deepEqual(sidebar.log, [["action", [0], "pin"]]);
  assert.deepEqual(h.find({ id: "sidebar:tree" }).row("fruit").actions, ["unpin"]);
});

test("pressAction on an action the row does not carry throws WidgetNotFoundError", () => {
  const sidebar = new PinnedSidebar();
  const h = harness(sidebar.app);

  assert.throws(() => h.find({ id: "sidebar:tree" }).row("fruit").pressAction("unpin"), WidgetNotFoundError);
  assert.deepEqual(sidebar.log, []);
});

test("a plain tree row carries no actions", () => {
  const app = new App(20, 4, { view: () => Tree([treeRow([0], "alpha")], { id: "plain" }) });
  const row = harness(app).find({ id: "plain" }).row("alpha");

  assert.deepEqual(row.actions, []);
  assert.throws(() => row.pressAction("pin"), WidgetNotFoundError);
});
