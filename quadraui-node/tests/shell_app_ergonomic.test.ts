// `ShellApp`: the ergonomic `App` layer's node tree painted into the main
// content area of real shell chrome (activity bar, sidebar, bottom panel).
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { ShellApp, Button, Column, Row, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const SHELL_CONFIG = {
  title: "Demo",
  panels: [
    { id: "panel:files", icon: "F", tooltip: "Files", title: "FILES" },
    { id: "panel:search", icon: "S", tooltip: "Search", title: "SEARCH" },
  ],
  bottom_panel: {
    tabs: [
      { id: "bp:a", label: "ALPHA" },
      { id: "bp:b", label: "BETA" },
    ],
    active_tab_id: "bp:a",
  },
};

function newApp(extra: Record<string, unknown> = {}) {
  const state = { clicks: 0, shellEvents: [] as unknown[], bottomEvents: [] as unknown[] };
  const app = new ShellApp(100, 30, {
    view: () =>
      Column([
        Text("main content"),
        Button("Press me", { id: "main:btn", onClick: () => (state.clicks += 1) }),
      ]),
    shell: {
      config: SHELL_CONFIG,
      onShellEvent: (e: unknown) => state.shellEvents.push(e),
      onBottomPanelEvent: (e: unknown) => state.bottomEvents.push(e),
    },
    ...extra,
  });
  return { app, state };
}

test("the view paints beside the shell chrome", () => {
  const { app } = newApp();
  const h = harness(app);
  h.assertText("main content", "Press me", "FILES", "ALPHA", "BETA");
});

test("a button in the view still receives clicks inside the shell", () => {
  const { app, state } = newApp();
  const h = harness(app);
  h.clickText("Press me");
  assert.equal(state.clicks, 1);
});

test("a click on the bottom-panel tab strip reaches onBottomPanelEvent, not the view", () => {
  const { app, state } = newApp();
  const h = harness(app);
  h.clickText("BETA");
  assert.ok(state.bottomEvents.length > 0, "a bottom-panel event must fire");
  assert.equal(state.clicks, 0);
});

test("a plain App ignores the shell option's absence", () => {
  const { App } = require("@quadraui/node/app");
  const h = harness(new App({ view: () => Text("plain only") }));
  h.assertText("plain only");
  h.assertNotText("ALPHA");
});

test("a malformed shell config is rejected", () => {
  assert.throws(
    () => new ShellApp({ view: () => Text("x"), shell: { config: { panels: "nope" } } }),
  );
});

test("sidebarView and bottomPanelView paint their own trees and receive clicks", () => {
  const state = { side: 0, bottom: 0, main: 0 };
  const app = new ShellApp(100, 30, {
    view: () => Button("Main btn", { id: "main:btn", onClick: () => (state.main += 1) }),
    shell: {
      config: SHELL_CONFIG,
      sidebarView: () => Button("Side btn", { id: "side:btn", onClick: () => (state.side += 1) }),
      bottomPanelView: () => Button("Bottom btn", { id: "bottom:btn", onClick: () => (state.bottom += 1) }),
    },
  });
  const h = harness(app);
  h.assertText("Main btn", "Side btn", "Bottom btn", "FILES", "ALPHA");
  h.clickText("Side btn");
  h.clickText("Bottom btn");
  h.clickText("Main btn");
  assert.deepEqual(state, { side: 1, bottom: 1, main: 1 });
});

const FULL_CONFIG = { ...SHELL_CONFIG, has_title_bar: true, has_status_bar: true };

test("titleBarView and statusBarView paint into the title and status bars and receive clicks", () => {
  const state = { title: 0, status: 0 };
  const app = new ShellApp(100, 30, {
    view: () => Text("main content"),
    shell: {
      config: FULL_CONFIG,
      titleBarView: () => Button("Title btn", { id: "title:btn", onClick: () => (state.title += 1) }),
      statusBarView: () => Button("Status btn", { id: "status:btn", onClick: () => (state.status += 1) }),
    },
  });
  const h = harness(app);
  h.assertText("Title btn", "Status btn", "main content");
  const lines = h.screenLines();
  assert.ok(lines[0].includes("Title btn"), "title bar is the top row");
  assert.ok(lines[lines.length - 1].includes("Status btn") || lines[lines.length - 2].includes("Status btn"));
  h.clickText("Title btn");
  h.clickText("Status btn");
  assert.deepEqual(state, { title: 1, status: 1 });
});

test("the config title paints into the title bar when no titleBarView is given", () => {
  const app = new ShellApp(100, 30, {
    view: () => Text("main content"),
    shell: { config: FULL_CONFIG },
  });
  const h = harness(app);
  h.assertText(SHELL_CONFIG.title, "main content");
  const lines = h.screenLines();
  assert.ok(lines[0].includes(SHELL_CONFIG.title), "title bar is the top row");
});

test("a narrow titleBarView owns the whole band, and the config title does not bleed through", () => {
  const app = new ShellApp(100, 30, {
    view: () => Text("main content"),
    shell: {
      config: FULL_CONFIG,
      // A `Row` paints only the cells its children take, unlike a bare
      // `Text`, which fills its whole rect and would hide any bleed-through.
      titleBarView: () => Row([Text("ab")]),
    },
  });
  const h = harness(app);
  h.assertText("main content");
  assert.equal(h.screenLines()[0].trim(), "ab");
});

test("shell control shows, hides and toggles the sidebar and bottom panel", () => {
  const app = new ShellApp(100, 30, { view: () => Text("main content"), shell: { config: SHELL_CONFIG } });
  const h = harness(app);
  h.assertText("FILES", "ALPHA");
  app.shell.setSidebarVisible(false);
  h.refresh();
  app.qui.step();
  h.refresh();
  h.assertNotText("FILES");
  app.shell.toggleSidebar();
  app.qui.step();
  h.refresh();
  h.assertText("FILES");
  app.shell.toggleBottomPanel();
  app.qui.step();
  h.refresh();
  h.assertNotText("ALPHA");
  app.shell.setBottomPanelVisible(true);
  app.qui.step();
  h.refresh();
  h.assertText("ALPHA");
});

test("shell control switches the sidebar panel and the bottom-panel tab, notifying the callbacks", () => {
  const events: unknown[] = [];
  const bottom: unknown[] = [];
  const app = new ShellApp(100, 30, {
    view: () => Text("main content"),
    shell: { config: SHELL_CONFIG, onShellEvent: (e: unknown) => events.push(e), onBottomPanelEvent: (e: unknown) => bottom.push(e) },
  });
  const h = harness(app);
  app.shell.showPanel("panel:search");
  app.qui.step();
  h.refresh();
  h.assertText("SEARCH");
  assert.ok(events.some((e) => JSON.stringify(e).includes("panel:search")));
  app.shell.showBottomTab("bp:b");
  app.qui.step();
  assert.ok(bottom.some((e) => JSON.stringify(e).includes("bp:b")));
});

test("activity-bar panels are addressable by id and tooltip, with the active one flagged", () => {
  const { app } = newApp();
  const h = harness(app);
  const items = h.findAll({ role: "activity_item" });
  assert.equal(items.length, 2, "one activity_item per panel");

  const files = h.find({ id: "panel:files" });
  assert.equal(files.role, "activity_item");
  assert.ok(files.text.includes("Files"), "tooltip text is readable even though TUI paints only the glyph");
  assert.equal(files.get("is_active"), true, "the first panel is active by default");

  const search = h.find({ id: "panel:search" });
  assert.equal(search.get("is_active"), false);

  // Findable by its tooltip text too, not only by id.
  assert.equal(h.find({ role: "activity_item", text: "Search" }).id, "panel:search");
});

test("a plain App has no activity bar to query", () => {
  const { App } = require("@quadraui/node/app");
  const h = harness(new App({ view: () => Text("plain only") }));
  assert.equal(h.findAll({ role: "activity_item" }).length, 0);
});

test("h.clickPanel switches the sidebar panel through a real click, not a direct shell-control call", () => {
  const events: unknown[] = [];
  const app = new ShellApp(100, 30, {
    view: () => Text("main content"),
    shell: { config: SHELL_CONFIG, onShellEvent: (e: unknown) => events.push(e) },
  });
  const h = harness(app);
  h.assertText("FILES");
  h.clickPanel("panel:search");
  h.refresh();
  h.assertText("SEARCH");
  assert.ok(events.some((e) => JSON.stringify(e).includes("panel:search")));
  assert.equal(h.find({ id: "panel:search" }).get("is_active"), true);
  assert.equal(h.find({ id: "panel:files" }).get("is_active"), false);
});

test("h.clickPanel raises on an id with nothing painted", () => {
  const { app } = newApp();
  const h = harness(app);
  assert.throws(() => h.clickPanel("panel:does-not-exist"));
});

test("a short viewport that overflows the activity bar still resolves every row to its own panel, not a shifted neighbour", () => {
  // Three top panels and three bottom items, but a viewport short enough
  // that the rail has no room for the last panel: bottom items win the
  // collision and pin to the trailing edge in full, so "panel:c" is the
  // one row that doesn't fit and drops. A fixed `bottomItems.length + i`
  // offset would have pointed at this dropped row's old static index
  // regardless of what actually painted; resolving from the real
  // painted layout instead answers `null` for the row that isn't on
  // screen and the correct row for everything that is.
  const config = {
    title: "Overflow",
    panels: [
      { id: "panel:a", icon: "A", tooltip: "Alpha", title: "ALPHA" },
      { id: "panel:b", icon: "B", tooltip: "Bravo", title: "BRAVO" },
      { id: "panel:c", icon: "C", tooltip: "Charlie", title: "CHARLIE" },
    ],
    bottom_items: [
      { id: "bottom:x", icon: "X", tooltip: "X-ray" },
      { id: "bottom:y", icon: "Y", tooltip: "Yankee" },
      { id: "bottom:z", icon: "Z", tooltip: "Zulu" },
    ],
  };
  const events: unknown[] = [];
  const app = new ShellApp(80, 5, {
    view: () => Text("main"),
    shell: { config, onShellEvent: (e: unknown) => events.push(e) },
  });
  const h = harness(app);

  // The dropped row: no rect to click, and `find` must not pretend
  // otherwise -- `clickPanel` raises instead of landing on a neighbour.
  assert.throws(() => h.clickPanel("panel:c"));

  // The still-on-screen rows resolve to their own, distinct rects.
  const rectOf = (id: string) => app.qui.activityBarItemRect(id);
  const a = rectOf("panel:a");
  const bottomX = rectOf("bottom:x");
  const bottomY = rectOf("bottom:y");
  const bottomZ = rectOf("bottom:z");
  for (const rect of [a, bottomX, bottomY, bottomZ]) {
    assert.ok(rect, "every on-screen row must have a rect");
  }
  const ys = [a, bottomX, bottomY, bottomZ].map((r: { y: number }) => r.y);
  assert.equal(new Set(ys).size, ys.length, "every on-screen row paints at its own row");

  // Switching to a row that IS on screen reaches that row, not a
  // neighbour a stale static offset would have landed on instead.
  h.clickPanel("panel:b");
  h.refresh();
  assert.ok(events.some((e) => JSON.stringify(e).includes("panel:b")));
  assert.equal(h.find({ id: "panel:b" }).get("is_active"), true);
  assert.equal(h.find({ id: "panel:a" }).get("is_active"), false);
});

test("shell control can be driven from inside a callback", () => {
  let app: InstanceType<typeof ShellApp>;
  app = new ShellApp(100, 30, {
    view: () => Button("Hide sidebar", { id: "hide", onClick: () => app.shell.setSidebarVisible(false) }),
    shell: { config: SHELL_CONFIG },
  });
  const h = harness(app);
  h.assertText("FILES");
  h.clickText("Hide sidebar");
  h.refresh();
  h.assertNotText("FILES");
});
