// Black-box coverage for `../js/testing.ts`, the app-author test harness:
// the query/act/assert API a consumer writes their own app's tests
// against. Mirrors `quadraui-py/tests/test_testing_harness.py`.
//
// Each test below drives a small real app through the harness and checks
// the harness reported what the app actually rendered -- the harness is
// only worth anything if a green assertion means the app really is in
// that state, so nothing here inspects the app object.

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { QuiApp } = require("@quadraui/node");
const {
  App,
  Button,
  Column,
  Row,
  SidebarPanel,
  Split,
  Tab,
  Table,
  Tabs,
  Text,
  TextDisplay,
  TextField,
  Toolbar,
  ToolbarStrip,
  Tree,
  TreeTable,
  keyName,
} = require("@quadraui/node/app");
const { Harness, WidgetNotFoundError, harness } = require("@quadraui/node/testing");

function line(text: string) {
  return { spans: [{ text, fg: null, bg: null }] };
}

function treeRow(path: number[], text: string, expanded = false) {
  return {
    path,
    indent: path.length - 1,
    icon: null,
    text: line(text),
    badge: null,
    is_expanded: expanded,
  };
}

function tableRow(...cells: string[]) {
  return { cells: cells.map(line) };
}

/** A tree over a table, a tab strip and a toolbar -- one of every shape the harness has a verb for. */
class Demo {
  log: unknown[] = [];
  keys: string[] = [];
  openTabs: string[] = ["one"];
  app: any;

  constructor(width = 70, height = 24) {
    this.app = new App(width, height, {
      view: () => this.view(),
      onEvent: (event: unknown) => {
        const name = keyName(event);
        if (name !== null) {
          this.keys.push(name);
        }
      },
    });
  }

  view(): unknown {
    return Split(
      Tree(
        [treeRow([0], "alpha", true), treeRow([0, 0], "alpha-child"), treeRow([1], "beta")],
        {
          id: "d:tree",
          selectedPath: [0],
          onClick: (path: number[]) => this.log.push(["click", path]),
          onSelect: (path: number[]) => this.log.push(["select", path]),
          onActivate: (path: number[]) => this.log.push(["activate", path]),
          onToggleExpand: (path: number[]) => this.log.push(["toggle", path]),
        },
      ),
      Tabs(
        this.openTabs.map((title, i) =>
          Tab(
            Table([{ title: "Name" }, { title: "Kind" }], [tableRow("a1.txt", "file"), tableRow("sub", "folder")], {
              id: `d:grid:${i}`,
              onSelect: (idx: number) => this.log.push(["row-select", idx]),
              onActivate: (idx: number) => this.log.push(["row-activate", idx]),
            }),
            { title },
          ),
        ),
        {
          id: "d:tabs",
          onActivate: (index: number) => this.log.push(["tab", index]),
          onClose: (index: number) => this.log.push(["close", index]),
        },
      ),
      { id: "d:split", orientation: "horizontal", ratio: 0.4 },
    );
  }
}

function demoHarness(): [Demo, any] {
  const demo = new Demo();
  return [demo, harness(demo.app)];
}

// --- querying ----------------------------------------------------------------

test("find locates a widget by id, role or text", () => {
  const [, h] = demoHarness();

  assert.equal(h.find({ id: "d:tree" }).role, "tree");
  assert.equal(h.find({ role: "data_table" }).id, "d:grid:0");
  assert.equal(h.find({ role: "tree", text: "beta" }).id, "d:tree");
  assert.equal(h.root.role, "split");
});

test("find throws a readable error when nothing matches", () => {
  const [, h] = demoHarness();

  assert.throws(() => h.find({ role: "combo_box" }), { name: "WidgetNotFoundError", message: /role="combo_box"/ });
  assert.equal(h.query({ role: "combo_box" }), null);
  assert.equal(h.exists({ role: "combo_box" }), false);
  assert.equal(h.exists({ role: "tree" }), true);
});

test("a widget's find searches only its own subtree", () => {
  const [, h] = demoHarness();
  const tabs = h.find({ role: "tabs" });

  assert.equal(tabs.find({ role: "data_table" }).id, "d:grid:0");
  assert.throws(() => tabs.find({ role: "tree" }), WidgetNotFoundError);
});

test("rows report their text, cells and expansion", () => {
  const [, h] = demoHarness();
  const tree = h.find({ role: "tree" });

  assert.deepEqual(tree.rowTexts, ["alpha", "alpha-child", "beta"]);
  assert.equal(tree.row("alpha").expanded, true);
  assert.equal(tree.row("beta").expanded, false);
  assert.deepEqual(tree.row("beta").path, [1]);
  assert.equal(tree.selectedRow.text, "alpha");

  const table = h.find({ role: "data_table" });
  assert.deepEqual(
    table.rows.map((row: any) => row.cells),
    [
      ["a1.txt", "file"],
      ["sub", "folder"],
    ],
  );
});

test("a tree_table_controller's rows flatten its expanded nodes", () => {
  const nodes = [
    {
      id: "s",
      has_children: true,
      cells: [line("Section")],
      children: [
        { id: "a", cells: [line("child-a")] },
        { id: "b", cells: [line("child-b")] },
      ],
    },
    {
      id: "collapsed",
      has_children: true,
      cells: [line("Collapsed")],
      children: [{ id: "hidden", cells: [line("hidden-child")] }],
    },
  ];
  const app = new App(30, 10, {
    view: () =>
      TreeTable([{ title: "A" }], nodes, {
        id: "tt",
        expanded: ["s"],
        selectedId: "b",
      }),
  });
  const h = harness(app);
  const tt = h.find({ id: "tt" });

  assert.deepEqual(tt.rowTexts, ["Section", "child-a", "child-b", "Collapsed"]);
  assert.equal(tt.row("child-a").text, "child-a");
  assert.equal(tt.row("Section").expanded, true);
  assert.equal(tt.row("Collapsed").expanded, false);
  assert.equal(tt.selectedRow.text, "child-b");
});

test("a windowed table's selectedRow resolves the absolute selection against the loaded slice", () => {
  const slice = Array.from({ length: 10 }, (_, i) => tableRow(`r${100 + i}`));
  const app = new App(20, 8, {
    view: () =>
      Table([{ title: "A" }], slice, {
        id: "t",
        selected: 105,
        window: { start: 100, total: 1000 },
      }),
  });
  const h = harness(app);
  const table = h.find({ id: "t" });

  assert.equal(table.selectedRow.text, "r105");
  assert.equal(table.row({ index: 5 }).text, "r105");
});

test("row lookup reports what is actually there", () => {
  const [, h] = demoHarness();
  const tree = h.find({ role: "tree" });

  assert.equal(tree.row({ index: 2 }).text, "beta");
  assert.equal(tree.row({ path: [0, 0] }).text, "alpha-child");
  assert.throws(() => tree.row("nonexistent"), /alpha-child/);
});

test("a hidden tab is invisible to a query until asked for", () => {
  const demo = new Demo();
  demo.openTabs = ["one", "two"];
  const h = harness(demo.app);

  assert.equal(h.findAll({ role: "data_table" }).length, 1);
  assert.equal(h.findAll({ role: "data_table", includeHidden: true }).length, 2);
  assert.equal(h.find({ role: "tabs" }).activeIndex, 0);
  assert.deepEqual(
    h.find({ role: "tabs" }).tabs.map((tab: any) => tab.title),
    ["one", "two"],
  );
});

// A raw `tab_bar` leaf (the wire-typed node, `TabBar.tabs` entries) carries
// its text in `label`, not `title` -- unlike a composed `Tabs`/`Tab` node,
// whose `TabItem` wire payload is keyed `title`. `Tab.title` falls back to
// `label` so a `tab_bar` leaf's titles are queryable the same way.
function rawTabBar(id: string, labels: string[], activeIndex: number) {
  return {
    kind: "tab_bar",
    id,
    callbacks: {},
    children: {},
    layout: { size: { Fixed: 16 } },
    build: (nodeId: string) => ({
      id: nodeId,
      tab_bar: {
        id: nodeId,
        tabs: labels.map((label, i) => ({ label, is_active: i === activeIndex, is_closable: true })),
      },
    }),
  };
}

test("a raw tab_bar leaf's tab titles read from its label, not title", () => {
  const app = new App(40, 4, { view: () => Column([rawTabBar("bar", ["aa", "bb"], 0), Text("BODY")]) });
  const h = harness(app);

  assert.deepEqual(
    h.find({ id: "bar" }).tabs.map((tab: any) => tab.title),
    ["aa", "bb"],
  );
});

// --- acting ------------------------------------------------------------------

test("row actions dispatch the event each gesture delivers", () => {
  const [demo, h] = demoHarness();
  const tree = h.find({ role: "tree" });

  tree.row("beta").click();
  tree.row("beta").select();
  tree.row("beta").doubleClick();
  tree.row("alpha").toggle();

  assert.deepEqual(demo.log, [
    ["click", [1]],
    ["select", [1]],
    ["activate", [1]],
    ["toggle", [0]],
  ]);
});

test("table row actions separate select from activate", () => {
  const [demo, h] = demoHarness();
  const table = h.find({ role: "data_table" });

  table.row("sub").click();
  table.row("sub").doubleClick();
  table.row("a1.txt").activate();

  assert.deepEqual(demo.log, [
    ["row-select", 1],
    ["row-activate", 1],
    ["row-activate", 0],
  ]);
});

test("tab click and close reach the tab strip callbacks", () => {
  const [demo, h] = demoHarness();
  const tabs = h.find({ role: "tabs" });

  tabs.tabs[0].click();
  tabs.tabs[0].close();

  assert.deepEqual(demo.log, [
    ["tab", 0],
    ["close", 0],
  ]);
});

test("press and type deliver plain top-level keys", () => {
  const [demo, h] = demoHarness();

  h.press("Down");
  h.press("F2");
  h.type("hi");

  assert.deepEqual(demo.keys, ["Down", "F2", "h", "i"]);
});

test("press rejects a name that is not a key", () => {
  const [, h] = demoHarness();

  assert.throws(() => h.press("Dowm"), /not a key name/);
});

test("a widget's press delivers the focus-scoped shape", () => {
  // A focused widget's keys arrive scoped to it on a real backend; the
  // harness sends that shape, and the app's own `keyName` still reads it.
  const [demo, h] = demoHarness();

  h.find({ role: "tree" }).press("Down");

  assert.deepEqual(demo.keys, ["Down"]);
});

test("every widget's focus-scoped KeyPressed reports the same key spelling for a plain character", () => {
  // `TabBar::handle` and `TextDisplay::handle` both hand an unclaimed key
  // back to the app as their own `KeyPressed`; `keyName` must read the same
  // name off either one, and `keyInfo` must report the same modifiers.
  const { keyInfo } = require("@quadraui/node/app");
  const seen: Record<string, { key: string | null; ctrl: boolean }> = {};
  let target = "tabs";
  const app = new App(40, 10, {
    view: () =>
      Column([
        Tabs([Tab(TextDisplay([line("t")], { id: "t:content" }), { title: "a" })], { id: "tabs" }),
        TextDisplay([line("doc")], { id: "doc", showScrollbar: true }),
      ]),
    onEvent: (event: unknown) => {
      const info = keyInfo(event);
      if (info !== null) {
        seen[target] = { key: info.key, ctrl: info.modifiers.ctrl };
      }
    },
  });
  const h = harness(app);

  h.focus("tabs");
  h.press("w", { ctrl: true });
  target = "doc";
  h.focus("doc");
  h.press("w", { ctrl: true });

  assert.deepEqual(seen.tabs, { key: "w", ctrl: true });
  assert.deepEqual(seen.doc, { key: "w", ctrl: true });
});

test("a button is clicked through the engine's own hit test", () => {
  const clicks: string[] = [];
  const app = new App(30, 6, {
    view: () =>
      Column([
        Button("Save", { id: "t:save", onClick: () => clicks.push("save") }),
        TextDisplay([line("idle")], { id: "t:out" }),
      ]),
  });
  const h = harness(app);

  h.find({ role: "button" }).click();

  assert.deepEqual(clicks, ["save"]);
});

test("Widget.click() lands on the button even when its own label is a substring of text painted above it", () => {
  const clicks: string[] = [];
  const app = new App(40, 6, {
    view: () =>
      Column([
        Text("Connection Type"),
        Button("Connect", { id: "conn:connect", onClick: () => clicks.push("connect") }),
      ]),
  });
  const h = harness(app);

  // `clickText("Connect")` would land inside "Connection Type" (painted
  // first, above the button) rather than the button itself -- this must
  // go through the button's own painted rect instead.
  h.find({ id: "conn:connect" }).click();

  assert.deepEqual(clicks, ["connect"]);
});

test("Widget.click() is not fooled by a heading that repeats the button's own label", () => {
  const clicks: string[] = [];
  const app = new App(40, 6, {
    view: () =>
      Column([
        Text("Save Connection"),
        Button("Save", { id: "conn:save", onClick: () => clicks.push("save") }),
      ]),
  });
  const h = harness(app);

  h.find({ id: "conn:save" }).click();

  assert.deepEqual(clicks, ["save"]);
});

test("Widget.click() on a button with no id-addressable rect raises WidgetNotFoundError", () => {
  const clicks: string[] = [];
  const app = new App(40, 6, {
    view: () =>
      Tabs(
        [
          Tab(Text("one"), { title: "One" }),
          Tab(Button("Go", { id: "hidden:go", onClick: () => clicks.push("go") }), { title: "Two" }),
        ],
        { id: "t:tabs" },
      ),
  });
  const h = harness(app);

  // The second tab's button is in the decoded wire tree, so `find` (with
  // `includeHidden`) locates it -- but its tab isn't active, so it never
  // painted and has no rect to click by.
  const button = h.find({ id: "hidden:go", includeHidden: true });
  assert.equal(button.id, "hidden:go");
  assert.throws(() => button.click(), WidgetNotFoundError);
  assert.deepEqual(clicks, []);
});

test("a button with valign is still found and clicked, for every valign value", () => {
  for (const valign of [undefined, "Top", "Center", "Bottom"] as const) {
    const clicks: string[] = [];
    const app = new App(30, 6, {
      view: () => Column([Row([Button("Go", { id: "b", height: 16, valign, onClick: () => clicks.push("go") })])]),
    });
    const h = harness(app);

    // `Button(..., { valign })` wraps the leaf in a `column` carrying a
    // `justify` sibling key alongside it; that extra key must not hide the
    // button node (or its subtree) from `widgets()`/`find()`.
    assert.ok(
      h.widgets(true).some((w: any) => w.role === "button" && w.id === "b"),
      `button:b missing from widgets() for valign=${String(valign)}`,
    );
    assert.equal(h.find({ id: "b" }).role, "button");

    h.find({ id: "b" }).click();
    assert.deepEqual(clicks, ["go"]);
  }
});

test("a style/class sibling key does not hide the node it decorates", () => {
  const app = new QuiApp(20, 4);
  const h = harness(app, {
    render: () => ({
      column: [{ id: "styled-button", button: { id: "styled-button", label: "Go" }, style: { bg: "#00ff00" } }],
    }),
  });

  const found = h.widgets(true).find((w: any) => w.id === "styled-button");
  assert.ok(found, "a node with a style sibling key must still be listed");
  assert.equal(found.role, "button");
  assert.equal(h.find({ id: "styled-button" }).role, "button");
});

test("clickAt sends right, middle and double clicks at a cell", () => {
  const log: unknown[] = [];
  const app = new App(30, 6, {
    view: () =>
      Tree([treeRow([0], "alpha"), treeRow([1], "beta")], {
        id: "c:tree",
        onClick: (path: number[], button: unknown) => log.push(["click", path, button]),
        onActivate: (path: number[]) => log.push(["activate", path]),
        onContextMenu: (path: number[]) => log.push(["context", path]),
      }),
  });
  const h = harness(app);
  const [x, y] = h.locateAll("beta")[0];

  h.rightClickAt(x, y);
  assert.deepEqual(log, [["context", [1]]]);

  log.length = 0;
  h.middleClickAt(x, y);
  assert.deepEqual(log, [["click", [1], "Middle"]]);

  log.length = 0;
  h.doubleClickAt(x, y);
  assert.deepEqual(log.at(-1), ["activate", [1]]);

  log.length = 0;
  h.clickAt(x, y, { button: "Right" });
  h.rightClickText("alpha");
  assert.deepEqual(log, [
    ["context", [1]],
    ["context", [0]],
  ]);

  log.length = 0;
  h.doubleClickText("alpha");
  assert.deepEqual(log.at(-1), ["activate", [0]]);

  assert.throws(() => h.clickAt(x, y, { clicks: 3 }), /clicks must be 1 or 2/);
});

test("clickText reports where a label is not on screen", () => {
  const h = harness(new App(30, 6, { view: () => TextDisplay([line("hello")], { id: "t:out" }) }));

  assert.deepEqual(h.locateAll("hello"), [[2.5, 0]]);
  assert.throws(() => h.clickText("goodbye"), /appears 0 time/);
});

test("a split divider drag persists in the store, not the descriptor", () => {
  const [, h] = demoHarness();
  assert.ok(Math.abs((h.find({ id: "d:split" }).get("ratio") as number) - 0.4) < 1e-6);

  h.find({ id: "d:split" }).dragDivider(0.75);

  assert.ok(Math.abs(h.find({ id: "d:split" }).ratio - 0.75) < 1e-4);
  // The app keeps declaring its own literal; the store holds the drag.
  assert.ok(Math.abs((h.find({ id: "d:split" }).get("ratio") as number) - 0.4) < 1e-6);
});

test("actions on the wrong role say so", () => {
  const [, h] = demoHarness();

  assert.throws(() => h.find({ role: "tabs" }).rows, /has no rows/);
  assert.throws(() => h.find({ role: "tree" }).dragDivider(0.5), /has no divider/);
  assert.throws(() => h.find({ role: "data_table" }).row({ index: 0 }).toggle(), /no "toggle" action/);
  assert.throws(() => h.find({ role: "tree" }).click(), /not clicked as a whole/);
});

// --- asserting ----------------------------------------------------------------

test("assertText prints the frame when it fails", () => {
  const [, h] = demoHarness();

  h.assertText("alpha", "beta", "a1.txt");
  h.assertNotText("gamma");

  assert.throws(
    () => h.assertText("gamma"),
    (error: Error) => error.message.includes("gamma") && error.message.includes("alpha"),
  );
  assert.throws(() => h.assertNotText("alpha"), /unexpectedly on screen/);
});

test("screen and contains read the rendered frame", () => {
  const [, h] = demoHarness();

  assert.equal(h.contains("alpha"), true);
  assert.equal(h.contains("gamma"), false);
  assert.ok(h.screen().includes("alpha"));
  assert.ok(h.screenLines().some((line_: string) => line_.includes("alpha")));
});

test("cellStyle and styleOf read colours and modifiers screen() can't tell apart", () => {
  // A preview tab paints `italic: true` and a dimmer `fg` than the
  // permanent tab beside it; both stringify identically, so only a style
  // read -- not `screen()`/`contains()` -- can tell them apart.
  const app = new App(20, 3, {
    view: () =>
      Tabs(
        [
          Tab(TextDisplay([], { id: "t:c0" }), { title: "perm", id: "t:tab0" }),
          Tab(TextDisplay([], { id: "t:c1" }), { title: "prev", id: "t:tab1", isPreview: true }),
        ],
        { id: "t:tabs", showTabClose: false },
      ),
  });
  const h = harness(app);
  assert.equal(h.screenLines()[0], "perm│prev│          ");

  // Outside the viewport -> null, not an error.
  assert.equal(h.cellStyle(100, 100), null);

  const permStyle = h.cellStyle(0, 0);
  const previewStyle = h.cellStyle(5, 0);
  assert.ok(permStyle !== null && previewStyle !== null);
  assert.equal(permStyle.italic, false);
  assert.equal(previewStyle.italic, true);
  assert.notDeepEqual(permStyle.fg, previewStyle.fg);

  // `styleOf` is the same read, found by the tab's own label instead of a
  // coordinate -- `ch` differs (it lands mid-label, not on "p"), but the
  // colours/modifiers painted across the whole label agree.
  const { ch: _ch, ...previewStyleRest } = previewStyle;
  assert.deepEqual(h.styleOf("prev"), { ...previewStyleRest, ch: "e" });
  assert.throws(() => h.styleOf("nope"), WidgetNotFoundError);
});

test("a toolbar reports its buttons", () => {
  const app = new App(30, 6, {
    view: () =>
      SidebarPanel(TextDisplay([line("body")], { id: "t:body" }), {
        id: "t:chrome",
        toolbar: Toolbar([{ Action: { id: "t:open", label: "Open" } }, "Separator"], { id: "t:bar" }),
      }),
  });
  const h = harness(app);
  const toolbar = h.find({ role: "toolbar" });

  assert.deepEqual(toolbar.buttonLabels, ["Open"]);
  assert.equal(toolbar.button("Open").id, "t:open");
  assert.throws(() => toolbar.button("Close"), /no toolbar button/);
});

test("ToolbarButton.click() clicks a top-level action by its own painted slot", () => {
  const clicks: Array<[string, boolean]> = [];
  const app = new App(40, 4, {
    view: () =>
      ToolbarStrip([{ Action: { id: "t:open", label: "Open" } }, { Action: { id: "t:save", label: "Save" } }], {
        id: "t:bar",
        onClick: (id: string, isActive: boolean) => clicks.push([id, isActive]),
      }),
  });
  const h = harness(app);
  const toolbar = h.find({ role: "toolbar" });

  toolbar.button("Save").click();

  assert.deepEqual(clicks, [["t:save", true]]);
});

test("ToolbarButton.click() clicks the right child of a Group, not a sibling sharing its own top-level slot", () => {
  const selected: string[] = [];
  const app = new App(40, 4, {
    view: () =>
      ToolbarStrip(
        [
          {
            Group: {
              id: "view_switch",
              exclusive: true,
              items: [
                { Action: { id: "icons", label: "Icons" } },
                { Action: { id: "list", label: "List" } },
                { Action: { id: "columns", label: "Columns" } },
              ],
            },
          },
        ],
        { id: "t:bar", onGroupSelect: (_group: string, id: string) => selected.push(id) },
      ),
  });
  const h = harness(app);
  const toolbar = h.find({ role: "toolbar" });

  toolbar.button("Columns").click();

  assert.deepEqual(selected, ["columns"]);
});

// --- resizing ------------------------------------------------------------------

test("Harness.resize reflows the grid to the new size", () => {
  const app = new App(40, 6, { view: () => TextDisplay([line("hello")], { id: "t:out" }) });
  const h = harness(app);

  assert.equal(h.screenLines()[0]?.length, 40);
  assert.equal(h.screenLines().length, 7); // 6 rows, plus the trailing empty `screen()`'s own newline splits off
  h.resize(20, 3);
  assert.equal(h.screenLines()[0]?.length, 20);
  assert.equal(h.screenLines().length, 4);
  assert.equal(h.contains("hello"), true);
});

test("App.resize reflows the grid the same way Harness.resize does", () => {
  const app = new App(40, 6, { view: () => TextDisplay([line("hello")], { id: "t:out" }) });
  const h = harness(app);

  app.resize(20, 3);
  h.refresh();
  assert.equal(h.screenLines()[0]?.length, 20);
  assert.equal(h.screenLines().length, 4);
});

test("Harness.resize works on a plain QuiApp too", () => {
  const render = () => ({ id: "q:out", text_display: { id: "q:out", lines: [line("hello")] } });
  const app = new QuiApp(40, 6);
  app.setRender(render);
  const h = harness(app, { render });

  h.resize(20, 3);
  assert.equal(h.screenLines()[0]?.length, 20);
  assert.equal(h.screenLines().length, 4);
});

test("Harness.resize raises for a zero dimension, like QuiApp.resize does", () => {
  const app = new App(40, 6, { view: () => TextDisplay([line("hello")], { id: "t:out" }) });
  const h = harness(app);
  assert.throws(() => h.resize(0, 3));
});

// --- timing ------------------------------------------------------------------

test("Harness.tick advances time-driven state with no real sleep", () => {
  // `h.tick(n)` fires `onTick` exactly `n` times by advancing a virtual
  // clock, not by sleeping -- a toast-style countdown reaches zero after
  // enough ticks, deterministically.
  const state = { remaining: 3 };
  const app = new App(30, 4, {
    view: () => TextDisplay([line(`remaining ${state.remaining}`)], { id: "t:out" }),
    onTick: () => {
      if (state.remaining > 0) {
        state.remaining -= 1;
      }
    },
    tickInterval: 0.1,
  });
  const h = harness(app);
  h.assertText("remaining 3");
  h.tick(3);
  h.assertText("remaining 0");
});

test("Harness.tick on an app with no onTick is refused", () => {
  const app = new App(30, 4, { view: () => TextDisplay([line("hi")], { id: "t:out" }) });
  const h = harness(app);
  assert.throws(() => h.tick(1), /onTick/);
});

// --- autoFocus ------------------------------------------------------------

test("an autoFocus field receives its very first keystroke, with no explicit settle", () => {
  // `App._renderOnce` queues the `autoFocus` move on the first render
  // (the constructor's own priming one); only an idle tick actually
  // applies a queued `QuiAppActions` move. A live session gets that tick
  // for free in the background before any real key can arrive -- this
  // harness must settle the same way before its own first dispatch, or
  // this first `type` call would lose its first character to nothing
  // being focused yet.
  let value = "";
  const app = new App(40, 5, {
    view: () => TextField(value, { id: "f", autoFocus: true, onChange: (v: string) => (value = v) }),
  });
  const h = harness(app);
  h.type("abc");
  assert.equal(value, "abc");
});

test("Harness.settle flushes a focus move queued by a later render, same as the constructor's own first one", () => {
  const state = { showB: false, lastA: "", lastB: "" };
  const app = new App(40, 5, {
    view: () =>
      Column([
        TextField("a", { id: "f:a", autoFocus: !state.showB, onChange: (v: string) => (state.lastA = v) }),
        TextField("b", { id: "f:b", autoFocus: state.showB, onChange: (v: string) => (state.lastB = v) }),
      ]),
  });
  const h = harness(app);
  h.type("x");
  assert.equal(state.lastA, "ax");

  // Switching the view's own `autoFocus` target and resizing (which
  // re-renders with nothing queued otherwise) leaves the new move queued
  // exactly like the constructor's first render did -- `settle` applies it
  // without needing a throwaway key first.
  state.showB = true;
  h.resize(40, 6);
  h.settle();
  h.type("y");
  assert.equal(state.lastB, "by");
});

// --- wrapping a plain QuiApp ---------------------------------------------------

test("a plain QuiApp is driven through the same API", () => {
  // The harness is not tied to the app layer: a raw `QuiApp` works too,
  // given the same render callable the app was built with.
  const state = { count: 0 };
  const render = () => ({ id: "q:out", text_display: { id: "q:out", lines: [line(`count ${state.count}`)] } });

  const app = new QuiApp(30, 4);
  app.setRender(render);
  app.setHandler((event: unknown) => {
    if (keyName(event) === "Up") {
      state.count += 1;
    }
  });
  const h = harness(app, { render });

  assert.equal(h.find({ role: "text_display" }).text, "count 0");
  h.press("Up");
  assert.equal(h.find({ role: "text_display" }).text, "count 1");
  h.assertText("count 1");
});

test("wrapping a plain QuiApp without its render is refused", () => {
  assert.throws(() => new Harness(new QuiApp(10, 3)), /render/);
});

// --- a `defineWidget` script widget ---------------------------------------

test("find(role: scripted_widget).press() sends the plain unscoped key a focused script widget actually receives", () => {
  // `../examples/rating.ts`'s `RatingControl` -- a real `defineWidget`
  // widget, not a stub, since `press`'s own special case
  // (`../js/testing.ts`) is specifically about how a `scripted_widget`
  // role differs from every `EVENT_SCOPES` role already covered above.
  const rating = require("../examples/rating.ts");
  const demo = new rating.RatingDemo();
  const h = harness(demo.app);

  const widget = h.find({ role: "scripted_widget" });
  assert.equal(widget.id, "rating:stars");

  // Clicking star index 2 focuses the control (its only tab stop)
  // without changing the rating (index 2 is already the current value,
  // 3) -- `.focus()`'s own `FocusChanged` dispatch only notifies the
  // engine's side effects, not a real backend's own focus state; see
  // `press`'s own doc (`../js/testing.ts`) for why a click is needed here.
  h.clickText("★", 2);
  widget.press("Right");
  assert.equal(demo.rating, 4);
});
