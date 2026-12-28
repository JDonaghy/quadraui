// `js/app/runtime.ts` names only the `NativeApp`/`NativeAppActions`/
// `NativeAppWaker`/`NativeShellControl`/`NativeAppFactory` interfaces it
// exports, never the napi-generated `QuiApp` binding directly -- see that
// module's own "The native app seam" doc. This is the black-box proof: a
// stub implementation of those interfaces, registered via
// `setNativeAppFactory`, drives a full render + event round trip with the
// real napi addon (`../index.js`/`../*.node`) never `require()`d at all --
// the shape a future `quadraui-wasm` facade (see
// `quadraui/docs/WEB_GATEWAY_PROPOSAL.md` §6.3) needs to reuse this same
// runtime unmodified.
//
// Deliberately imports `@quadraui/node/app/runtime` and
// `@quadraui/node/app/nodes` directly (both already public subpaths under
// this package's own `"./app/*"` export), never `@quadraui/node` or
// `@quadraui/node/app` -- the latter's own `./index.ts` is what registers
// the real napi binding as a side effect of being imported at all (see its
// own doc), which is exactly what this file must not trigger.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");

const {
  App,
  setNativeAppFactory,
} = require("@quadraui/node/app/runtime") as typeof import("../js/app/runtime");
const { Button, Column } = require("@quadraui/node/app/nodes") as typeof import("../js/app/nodes");

/** True once any module whose path looks like the real napi binding has been `require()`d. */
function nativeAddonLoaded(): boolean {
  return Object.keys(require.cache).some(
    (file) =>
      file.endsWith(".node") ||
      file === path.join(__dirname, "..", "dist", "index.js") ||
      file === path.join(__dirname, "..", "index.js"),
  );
}

/**
 * A minimal stand-in for the napi-generated `QuiApp`: one render callback,
 * one event handler, and just enough bookkeeping to make `screen()`/
 * `screenContains()`/`step()`/`pushEvent()` behave the way `App` expects.
 * Not a faithful `QuiApp` (no live-run guards, no widget-state tracking) --
 * only what {@link NativeApp} actually declares.
 */
function makeStubNativeApp(): import("../js/app/runtime").NativeApp {
  let render: () => unknown = () => ({});
  let handler: (event: unknown) => false | undefined = () => undefined;
  let screenWire: unknown = null;

  const actions: import("../js/app/runtime").NativeAppActions = {
    showOverlay: () => "",
    dismissOverlay: () => {},
    setLayoutDialogContent: () => {},
    setFocus: () => {},
  };
  const waker: import("../js/app/runtime").NativeAppWaker = {
    post: () => {},
    postAfter: () => {},
  };
  const shellControl: import("../js/app/runtime").NativeShellControl = {
    showPanel: () => {},
    showBottomTab: () => {},
    toggleSidebar: () => {},
    setSidebarVisible: () => {},
    toggleBottomPanel: () => {},
    setBottomPanelVisible: () => {},
  };

  return {
    setOnShellEvent: () => {},
    setOnBottomPanelEvent: () => {},
    setRender: (callback) => {
      render = callback;
    },
    setSidebarRender: () => {},
    setBottomPanelRender: () => {},
    setTitleBarRender: () => {},
    setStatusBarRender: () => {},
    setHandler: (callback) => {
      handler = callback as (event: unknown) => false | undefined;
    },
    setTickHandler: () => {},
    setStrict: () => {},
    setOnUnknownKey: () => {},
    actions: () => actions,
    waker: () => waker,
    shellControl: () => shellControl,
    screen: () => JSON.stringify(screenWire),
    screenContains: (needle) => JSON.stringify(screenWire).includes(needle),
    step: () => {
      screenWire = render();
      return true;
    },
    run: (maxSteps) => {
      for (let i = 0; i < (maxSteps ?? 1); i++) {
        screenWire = render();
      }
      return true;
    },
    pushEvent: (descriptor) => {
      handler(descriptor);
      screenWire = render();
    },
    pushKeyEvent: () => {},
    widgetState: () => null,
    startTui: () => {},
    startNative: () => {},
    stopLive: () => true,
    armWakeNotify: () => {},
    disarmWakeNotify: () => {},
    resize: () => {},
  };
}

setNativeAppFactory({
  createApp: () => makeStubNativeApp(),
  getCurrentCtx: () => null,
  run: () => ({ stop: () => {} }),
  nativeInputPollMs: 16,
});

test("constructing and stepping an App via a stub NativeAppFactory never loads the napi addon", () => {
  assert.equal(nativeAddonLoaded(), false);

  let clicked = 0;
  const app = new App(20, 5, {
    view: () => Column([Button("Save", { id: "save", onClick: () => clicked++ })]),
  });
  app.step();
  assert.ok(app.screenContains("Save"));

  app.pushEvent({ ButtonActivated: { widget: "save" } });
  assert.equal(clicked, 1);

  assert.equal(nativeAddonLoaded(), false);
});

test("a stub-backed App dispatches a node callback the same way the real binding does", () => {
  const seen: unknown[] = [];
  const app = new App(20, 5, {
    view: () => Column([Button("Go", { id: "go", onClick: () => seen.push("clicked") })]),
    onEvent: (event) => {
      seen.push(event);
    },
  });
  app.step();
  app.pushEvent({ ButtonActivated: { widget: "go" } });
  assert.deepEqual(seen, ["clicked"]);

  // An id this app never registered falls through to the global `onEvent`
  // escape hatch, exactly like it does against the real napi binding.
  app.pushEvent({ ButtonActivated: { widget: "missing" } });
  assert.deepEqual(seen, ["clicked", { ButtonActivated: { widget: "missing" } }]);

  assert.equal(nativeAddonLoaded(), false);
});
