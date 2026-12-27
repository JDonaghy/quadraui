// Black-box coverage for `TabOptions.icon`: the wire shape `Tab`/`Tabs`
// build for a per-tab leading icon, and that it actually paints -- the
// icon glyph ahead of its own tab's label, and no bleed onto a sibling
// plain tab.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Tabs, Tab, TextDisplay } = require("@quadraui/node/app");

const ICON = { glyph: "R", fallback: "R" };

function screen(app: any): string {
  return app.screen();
}

test("a tab's icon reaches the wire payload index-aligned with tabs; a tab with no icon omits the key", () => {
  const node = Tabs(
    [
      Tab(TextDisplay([], { id: "t:c0" }), { title: "One", icon: ICON }),
      Tab(TextDisplay([], { id: "t:c1" }), { title: "Two" }),
    ],
    { id: "t:tabs" },
  );
  const built = node.build("t:tabs", {
    tabs: [{ text_display: { id: "t:c0", lines: [] } }, { text_display: { id: "t:c1", lines: [] } }],
  }) as { tabs: { tabs: Array<Record<string, unknown>> } };

  assert.deepEqual(built.tabs.tabs[0].icon, ICON);
  assert.equal(built.tabs.tabs[1].icon, undefined, "a tab with no icon option never gets an icon wire key");
});

test("an iconed tab paints its glyph before its own label; a sibling plain tab paints none", () => {
  const app = new App(40, 6, {
    view: () =>
      Tabs(
        [Tab(TextDisplay([]), { title: "One", icon: ICON }), Tab(TextDisplay([]), { title: "Two" })],
        { id: "t:tabs" },
      ),
  });
  app.step();

  assert.ok(
    app.screenContains("R One"),
    `expected the icon glyph painted directly before its own tab's label:\n${screen(app)}`,
  );
  assert.ok(
    !app.screenContains("R Two"),
    `the plain tab must not inherit its sibling's icon:\n${screen(app)}`,
  );
});

test("a plain tab paints the same label/close text whether or not a sibling tab carries an icon", () => {
  const plainOnly = new App(40, 6, {
    view: () => Tabs([Tab(TextDisplay([]), { title: "Two" })], { id: "t:tabs" }),
  });
  plainOnly.step();

  const withIconedSibling = new App(40, 6, {
    view: () =>
      Tabs(
        [Tab(TextDisplay([]), { title: "One", icon: ICON }), Tab(TextDisplay([]), { title: "Two" })],
        { id: "t:tabs" },
      ),
  });
  withIconedSibling.step();

  // "Two"'s own painted text -- its label plus close glyph -- stays
  // identical; only its x-offset on the strip shifts to make room for
  // the iconed tab ahead of it, which this comparison never looks at.
  function tabCloseText(app: any): string {
    const lines = screen(app).split("\n");
    for (const line of lines) {
      const idx = line.indexOf("Two");
      if (idx !== -1) return line.slice(idx, idx + 4);
    }
    throw new Error(`"Two" not on screen:\n${screen(app)}`);
  }

  assert.equal(tabCloseText(plainOnly), tabCloseText(withIconedSibling));
});
