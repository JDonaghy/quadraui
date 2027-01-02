// Black-box coverage for the `MenuBar`/`Menu`/`MenuItem`/`MenuSeparator`
// app-layer nodes, the Node twin of
// `quadraui-py/tests/test_app_menu_bar_node.py`: the `menu_bar` leaf
// (`quadraui::compose::AppMenu`) built from these instead of a raw wire
// object, with `onActivate(itemId)` firing from both the in-window
// dropdown's own activation and a native menu install's bare
// `MenuActivated` (the same event either one reports), the
// `keyEquivalent` shortcut hint painting on the row and also activating
// its item on a raw Ctrl/Cmd key press with the dropdown closed, and the
// dropdown's own open/focus state round-tripping across renders with
// nothing in `view()` echoing it by hand.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Menu, MenuBar, MenuItem, MenuSeparator } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function defaultMenus() {
  return [
    Menu(
      "&File",
      [
        MenuItem("Save", { id: "menu:file:save", keyEquivalent: "Ctrl+S" }),
        MenuSeparator(),
        MenuItem("Quit", { id: "menu:file:quit", enabled: false }),
      ],
      { id: "menu:file" },
    ),
  ];
}

function ui(onActivate?: (itemId: string) => void, menus = defaultMenus()) {
  return harness(new App(60, 20, { view: () => MenuBar(menus, { id: "menubar:main", onActivate }) }));
}

/**
 * Focuses the bar (its only Tab stop), parks the cursor on the leading
 * item with F10, then opens it -- the keyboard route
 * `quadraui::primitives::menu_bar`'s own doc describes.
 */
function openFirstMenu(h: any): void {
  h.focus("menubar:main");
  h.press("F10");
  h.press("Enter");
}

test("renders the top-level label, and the key_equivalent hint only once open", () => {
  const h = ui();
  h.assertText("File");
  h.assertNotText("Save", "Ctrl+S");
  openFirstMenu(h);
  h.assertText("Save", "Ctrl+S", "Quit");
});

test("a raw Ctrl+S (or Cmd+S, folded the same way) fires onActivate with the dropdown closed", () => {
  const received: string[] = [];
  const h = ui((itemId: string) => received.push(itemId));
  h.assertNotText("Save");
  h.press("s", { ctrl: true });
  assert.deepEqual(received, ["menu:file:save"]);
  h.assertNotText("Save", "the dropdown never opened");

  received.length = 0;
  h.press("s", { meta: true }); // Cmd on macOS keyboards
  assert.deepEqual(received, ["menu:file:save"], "Cmd folds onto the same Ctrl+S key_equivalent");
});

test("F10 then Enter opens the first menu, and choosing an item activates it", () => {
  const received: string[] = [];
  const h = ui((itemId: string) => received.push(itemId));
  openFirstMenu(h);
  h.assertText("Save");
  h.press("Enter"); // the dropdown's own cursor starts on "Save"
  assert.deepEqual(received, ["menu:file:save"]);
  // The activation closes the dropdown -- the same contract a click on a
  // row documents.
  h.assertNotText("Save");
});

test("a disabled item does not activate", () => {
  const received: string[] = [];
  const h = ui((itemId: string) => received.push(itemId));
  openFirstMenu(h);
  h.clickText("Quit");
  assert.deepEqual(received, [], "a disabled item's own click must not activate it");
  h.clickText("Save");
  assert.deepEqual(received, ["menu:file:save"]);
});

test("view state round-trips with no echo in view()", () => {
  const h = ui();
  openFirstMenu(h);
  h.assertText("Save");
  h.press("Escape");
  h.assertNotText("Save");
  h.assertText("File");
});

test("a native MenuActivated event with no AppMenu change still fires onActivate", () => {
  // The event a native menu install (macOS NSMenu) reports: a bare
  // `UiEvent::MenuActivated`, with no accompanying `AppMenu` view change --
  // the shape `AppMenuEvent::intoUiEvent`'s own doc says both
  // presentations share, so `onActivate` must not require the in-window
  // dropdown's own `Changed` event to have run first.
  const received: string[] = [];
  const h = ui((itemId: string) => received.push(itemId));
  h.dispatch({ MenuActivated: "menu:file:save" });
  assert.deepEqual(received, ["menu:file:save"]);
});

test("a raw-object menu_bar still falls through to onEvent unclaimed", () => {
  // A `menu_bar` leaf built from a raw wire object (no `MenuBar` node) is
  // not one `App._dispatch` seeded a view store for, so its `AppMenu`
  // events must still reach the app's own `onEvent` -- `MenuBar`'s own
  // echo must not swallow a menu it never built.
  const claimed: unknown[] = [];

  function view() {
    return { menu_bar: { id: "bar:main", items: [{ id: "menu:file", label: "&File" }] } };
  }

  function onEvent(event: Record<string, unknown>): boolean {
    if ("AppMenu" in event) {
      claimed.push(event);
      return true;
    }
    return false;
  }

  const h = harness(new App(40, 12, { view, onEvent }));
  h.focus("bar:main");
  h.press("F10");
  assert.ok(claimed.length > 0, "an un-seeded menu_bar id's AppMenu event must still reach onEvent");
});
