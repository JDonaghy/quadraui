// `ShellApp`: the ergonomic `App` layer's node tree painted into the main
// content area of real shell chrome (activity bar, sidebar, bottom panel).
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { ShellApp, Button, Column, Text } = require("@quadraui/node/app");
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
