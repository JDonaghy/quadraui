// Black-box coverage for `QuiApp`'s metrics/capabilities surface:
// `viewport`, `lineHeight`, `charWidth`,
// `chromeLineHeight`, `scalesTextRows`, `snapHeight`,
// `measureText`, `backendCaps`, and `cellColors` -- a port of
// `quadraui-py/tests/test_metrics.py`. All of these read the headless
// `TuiBackend` this `QuiApp` wraps, so the values asserted here are the
// fixed-cell-grid truth: a terminal cell is `1.0` wide and `1.0` tall by
// construction, no overlay scrollbar chrome, no per-row font scaling.
//
// Also covers `QuiAppActions.viewport`, the `actions()`-handle mirror of
// `viewport` a registered handler calls instead.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { QuiApp } = require("@quadraui/node");

test("viewport matches the constructor dimensions", () => {
  const app = new QuiApp(42, 17);
  assert.deepEqual(app.viewport(), [42, 17, 1]);
});

test("viewport follows a resize once rendered", () => {
  const app = new QuiApp(10, 10);
  app.resize(30, 8);
  app.screen();
  assert.deepEqual(app.viewport(), [30, 8, 1]);
});

test("actions().viewport() reads the viewport from inside a handler", () => {
  // `app.viewport()` itself needs this app's own `&mut self`, already held
  // for the whole dispatch that invoked the handler -- calling it here
  // would throw. `actions().viewport()` is the sanctioned way to read the
  // same value from inside one.
  const app = new QuiApp(40, 5);
  const actions = app.actions();
  let seen: unknown = null;
  let error: unknown = null;
  app.setHandler(() => {
    try {
      seen = actions.viewport();
    } catch (err) {
      error = err;
    }
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();

  assert.equal(error, null);
  assert.deepEqual(seen, [40, 5, 1]);
});

test("actions().viewport() stays current after a resize made from top-level script code", () => {
  const app = new QuiApp(10, 10);
  const actions = app.actions();
  app.resize(30, 8);
  assert.deepEqual(actions.viewport(), [30, 8, 1]);
});

test("actions().viewport() reads a WindowResized event's own reported size from inside the handler", () => {
  // A live `startTui`/`startNative` session never calls `QuiApp.resize` --
  // it reports a real terminal/window resize as a `WindowResized` event
  // instead, dispatched before the backend's own cached viewport has
  // caught up via the next render. `NodeAppLogic::handle` must read the
  // size this event itself carries for a `WindowResized`, not the (still
  // stale) `Backend::viewport`, so a handler centring an overlay off
  // `actions().viewport()` sees the new size immediately.
  const app = new QuiApp(10, 10);
  const actions = app.actions();
  let seen: unknown = null;
  app.setHandler(() => {
    seen = actions.viewport();
  });
  app.pushEvent({ WindowResized: { viewport: { width: 50, height: 15, scale: 1 } } });
  app.step();

  assert.deepEqual(seen, [50, 15, 1]);
});

test("actions().viewport() reads the backend's real size from inside a handler after a resize renders", () => {
  // Unlike the `WindowResized` case above, an ordinary event dispatched
  // after a `resize` + render must still see the correct size through the
  // generic `backend.viewport()` read `NodeAppLogic::handle` does for
  // every other event -- not just through `QuiApp.resize`'s own explicit
  // cache write.
  const app = new QuiApp(10, 10);
  const actions = app.actions();
  app.resize(30, 8);
  app.screen();
  let seen: unknown = null;
  app.setHandler(() => {
    seen = actions.viewport();
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();

  assert.deepEqual(seen, [30, 8, 1]);
});

test("lineHeight and charWidth are one terminal cell", () => {
  const app = new QuiApp(10, 10);
  assert.equal(app.lineHeight(), 1.0);
  assert.equal(app.charWidth(), 1.0);
  assert.equal(app.chromeLineHeight(), 1.0);
});

test("scalesTextRows is the tui default", () => {
  const app = new QuiApp(10, 10);
  assert.equal(app.scalesTextRows(), false);
});

test("listCharWidth and scrollbarReserve are removed", () => {
  const app = new QuiApp(10, 10) as unknown as Record<string, unknown>;
  assert.equal(app.listCharWidth, undefined);
  assert.equal(app.scrollbarReserve, undefined);
});

test("snapHeight rounds to a whole cell", () => {
  const app = new QuiApp(10, 10);
  assert.equal(app.snapHeight(2.3), 2.0);
  assert.equal(app.snapHeight(2.7), 3.0);
});

test("measureText counts display width in cells", () => {
  const app = new QuiApp(10, 10);
  const [width, height] = app.measureText("hello");
  assert.deepEqual([width, height], [5.0, 1.0]);
  // The default role ("chrome") and the explicit "editor" role measure the
  // same on a terminal, which has one font by definition.
  assert.deepEqual(app.measureText("hello", "editor"), [width, height]);
});

test("measureText rejects an unknown role", () => {
  const app = new QuiApp(10, 10);
  assert.throws(() => app.measureText("hello", "bogus"), /InvalidFontRoleError/);
});

test("backendCaps reports the headless tui vocabulary", () => {
  const app = new QuiApp(10, 10);
  const caps = app.backendCaps();
  // Input-delivery capabilities are real on the headless driver.
  assert.equal(caps.mouse, true);
  assert.equal(caps.scroll, true);
  assert.equal(caps.drag, true);
  // No OS chrome / native dialogs on a terminal.
  assert.equal(caps.native_menu, false);
  assert.equal(caps.window_chrome, false);
  assert.equal(caps.file_dialogs, false);
  // The three fields `BackendCaps::vocabulary` excludes are still present.
  assert.equal(typeof caps.kitty_keyboard, "boolean");
  assert.equal(typeof caps.sgr_pixel_mouse, "boolean");
  assert.ok(["ansi16", "indexed256", "true_color"].includes(caps.color_depth));
});

test("cellColors reads back the painted RGB colours at a cell", () => {
  const app = new QuiApp(10, 3);
  app.setRender(() => ({ button: { id: "ok", label: "OK" } }));
  // Outside the viewport -> null, not an error.
  assert.equal(app.cellColors(100, 100), null);
  // Inside the viewport -> a `[[r,g,b],[r,g,b]]` pair, not null.
  const colors = app.cellColors(0, 0);
  assert.ok(colors !== null);
  assert.equal(colors.length, 2);
});

test("cellStyle reads back glyph, colours and text modifiers at a cell", () => {
  // Mirrors `quadraui`'s own
  // `style_at_distinguishes_preview_tab_from_permanent_tab`: a preview tab
  // paints `Modifier::ITALIC` and a dimmer fg, neither of which `screen()`
  // can tell apart from the permanent tab beside it -- both stringify
  // identically.
  const app = new QuiApp(20, 1);
  app.setRender(() => ({
    tab_bar: {
      id: "tabbar:1",
      tabs: [
        { label: "perm", is_preview: false, is_closable: false },
        { label: "prev", is_preview: true, is_closable: false },
      ],
      show_tab_close: false,
    },
  }));
  const line = app.screen().split("\n")[0]!;
  assert.equal(line, "perm│prev│          ");

  // Outside the viewport -> null, not an error.
  assert.equal(app.cellStyle(100, 100), null);

  const permStyle = app.cellStyle(0, 0);
  const previewStyle = app.cellStyle(5, 0);
  assert.ok(permStyle !== null && previewStyle !== null);

  assert.equal(permStyle.ch, "p");
  assert.equal(permStyle.italic, false);
  assert.equal(previewStyle.ch, "p");
  assert.equal(previewStyle.italic, true);
  assert.notDeepEqual(permStyle.fg, previewStyle.fg);

  // Every colour/modifier field `cellColors` doesn't surface is present.
  assert.deepEqual(Object.keys(permStyle).sort(), [
    "bg",
    "bold",
    "ch",
    "crossedOut",
    "dim",
    "fg",
    "hidden",
    "italic",
    "rapidBlink",
    "reversed",
    "slowBlink",
    "underline",
  ]);
});

test("cellStyle reads bold back from a markdown `**bold**` span", () => {
  const app = new QuiApp(40, 1);
  app.setRender(() => ({ markdown: { id: "md:1", source: "**bold** plain" } }));
  const line = app.screen().split("\n")[0]!;

  const boldStyle = app.cellStyle(line.indexOf("bold"), 0);
  const plainStyle = app.cellStyle(line.indexOf("plain"), 0);
  assert.ok(boldStyle !== null && plainStyle !== null);
  assert.equal(boldStyle.ch, "b");
  assert.equal(boldStyle.bold, true);
  assert.equal(plainStyle.bold, false);
});
