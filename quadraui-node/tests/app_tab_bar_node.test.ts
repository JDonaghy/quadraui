// Black-box coverage for the typed `TabBar` node constructor: a standalone
// `tab_bar` leaf (no per-tab content subtree, unlike `Tabs`) whose
// `onActivate`/`onClose`/`onReorder`/`onButtonClick`/`onContextMenu`/
// `onMiddleClick` answer the same `UiEvent::TabBar` shape `Tabs`' own strip
// does. Mirrors `quadraui-py/tests/test_app_typed_layer_parity.py`'s own
// `TabBar` coverage.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, TabBar } = require("@quadraui/node/app");

test("TabBar builds a raw tab_bar wire leaf with no content child", () => {
  const node = TabBar([{ label: "one" }, { label: "two", is_active: true }], { id: "bar" });
  const built = node.build("bar", {}) as { tab_bar: { id: string; tabs: unknown[] } };

  assert.deepEqual(built.tab_bar.tabs, [{ label: "one" }, { label: "two", is_active: true }]);
  assert.equal(built.tab_bar.id, "bar");
});

test("TabBar's activeAccent/compact/showTabClose/scrollOffset/rightSegments reach the payload, and are omitted when unset", () => {
  const segments = [{ id: "bar:add", text: "+", width_cells: 1 }];
  const withOptions = TabBar([{ label: "one" }], {
    id: "bar",
    activeAccent: { r: 1, g: 0, b: 0, a: 1 },
    compact: true,
    showTabClose: false,
    scrollOffset: 2,
    rightSegments: segments,
  }).build("bar", {}) as { tab_bar: Record<string, unknown> };

  assert.deepEqual(withOptions.tab_bar.active_accent, { r: 1, g: 0, b: 0, a: 1 });
  assert.equal(withOptions.tab_bar.compact, true);
  assert.equal(withOptions.tab_bar.show_tab_close, false);
  assert.equal(withOptions.tab_bar.scroll_offset, 2);
  assert.deepEqual(withOptions.tab_bar.right_segments, segments);

  const bare = TabBar([{ label: "one" }], { id: "bar" }).build("bar", {}) as { tab_bar: Record<string, unknown> };
  for (const key of ["active_accent", "compact", "show_tab_close", "scroll_offset", "right_segments"]) {
    assert.equal(bare.tab_bar[key], undefined, `${key} must be omitted when its own option is unset`);
  }
});

test("a TabActivated event dispatches onActivate with the index", () => {
  const activated: unknown[] = [];
  const app = new App(20, 5, {
    view: () =>
      TabBar([{ label: "one" }, { label: "two" }], {
        id: "bar",
        onActivate: (idx: unknown) => activated.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["bar", { TabActivated: { index: 1 } }] });
  app.step();
  assert.deepEqual(activated, [1]);
});

test("a TabClosed event dispatches onClose with the index; this node never removes the tab itself", () => {
  const closed: unknown[] = [];
  const tabs = [{ label: "one" }, { label: "two" }];
  const app = new App(20, 5, {
    view: () => TabBar(tabs, { id: "bar", onClose: (idx: unknown) => closed.push(idx) }),
  });

  app.pushEvent({ TabBar: ["bar", { TabClosed: { index: 0 } }] });
  app.step();
  assert.deepEqual(closed, [0]);
  assert.equal(tabs.length, 2, "TabBar's own onClose is an event, not a mutation -- the caller still owns tabs");
});

test("a TabReordered event dispatches onReorder with the from/to indices", () => {
  const reordered: unknown[][] = [];
  const app = new App(20, 5, {
    view: () =>
      TabBar([{ label: "one" }, { label: "two" }, { label: "three" }], {
        id: "bar",
        onReorder: (fromIndex: unknown, toIndex: unknown) => reordered.push([fromIndex, toIndex]),
      }),
  });

  app.pushEvent({ TabBar: ["bar", { TabReordered: { from_index: 2, to_index: 0 } }] });
  app.step();
  assert.deepEqual(reordered, [[2, 0]]);
});

test("a rightSegments button click dispatches onButtonClick with its own id, and never activates or closes a tab", () => {
  const clicked: unknown[] = [];
  const activated: unknown[] = [];
  const closed: unknown[] = [];
  const app = new App(20, 5, {
    view: () =>
      TabBar([{ label: "one" }], {
        id: "bar",
        rightSegments: [{ id: "bar:add", text: "+", width_cells: 1 }],
        onButtonClick: (id: unknown) => clicked.push(id),
        onActivate: (idx: unknown) => activated.push(idx),
        onClose: (idx: unknown) => closed.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["bar", { ButtonClicked: { id: "bar:add" } }] });
  app.step();
  assert.deepEqual(clicked, ["bar:add"]);
  assert.deepEqual(activated, []);
  assert.deepEqual(closed, []);
});

test("a tab right-click dispatches onContextMenu with the index and position, not onActivate", () => {
  const menu: unknown[][] = [];
  const activated: unknown[] = [];
  const app = new App(20, 5, {
    view: () =>
      TabBar([{ label: "one" }, { label: "two" }], {
        id: "bar",
        onContextMenu: (index: unknown, position: unknown) => menu.push([index, position]),
        onActivate: (idx: unknown) => activated.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["bar", { ContextMenuRequested: { index: 1, position: { x: 3, y: 0 } } }] });
  app.step();
  assert.deepEqual(menu, [[1, { x: 3, y: 0 }]]);
  assert.deepEqual(activated, [], "a right-click must not also activate the tab");
});

test("a tab middle-click dispatches onMiddleClick with the index, not onActivate or onClose", () => {
  const middle: unknown[] = [];
  const activated: unknown[] = [];
  const closed: unknown[] = [];
  const app = new App(20, 5, {
    view: () =>
      TabBar([{ label: "one" }], {
        id: "bar",
        onMiddleClick: (idx: unknown) => middle.push(idx),
        onActivate: (idx: unknown) => activated.push(idx),
        onClose: (idx: unknown) => closed.push(idx),
      }),
  });

  app.pushEvent({ TabBar: ["bar", { TabMiddleClicked: { index: 0 } }] });
  app.step();
  assert.deepEqual(middle, [0]);
  assert.deepEqual(activated, []);
  assert.deepEqual(closed, []);
});

test("TabBar's draggable/dropTarget and onDragStart/onDragOver/onDrop mix in the same DragRoleOptions surface Table uses", () => {
  const started: unknown[][] = [];
  const node = TabBar([{ label: "one" }], {
    id: "bar",
    draggable: true,
    dropTarget: "widget",
    dragPayloadKind: "tab",
    onDragStart: (indices: unknown) => started.push(indices as unknown[]),
  });
  const built = node.build("bar", {}) as Record<string, unknown>;

  assert.equal(built.draggable, true);
  assert.equal(built.drop_target, "widget");
  assert.equal(built.drag_payload_kind, "tab");
  assert.equal(typeof node.callbacks.on_drag_start, "function");
});
