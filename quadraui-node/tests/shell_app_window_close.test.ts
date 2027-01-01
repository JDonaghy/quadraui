// Black-box coverage for a `ShellApp`'s `WindowClose` contract *through the
// Node testing harness*: `tests/app_on_window_close.test.ts` already covers
// `App` directly, and `tests/callbacks.test.ts` the raw native
// `QuiApp.setHandler`/`window_close_reaction` contract -- this file pins
// the same "an unvetoed close ends the run" behaviour for a `ShellApp`
// wrapped in `harness()`, the shape a consumer's headless test suite
// actually drives.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { ShellApp, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const SHELL_CONFIG = {
  title: "Demo",
  panels: [{ id: "panel:files", icon: "F", tooltip: "Files", title: "FILES" }],
};

function newHarness(extra: Record<string, unknown> = {}) {
  const app = new ShellApp(60, 20, {
    view: () => Text("main content"),
    shell: { config: SHELL_CONFIG },
    ...extra,
  });
  return harness(app);
}

test("ShellApp + harness: WindowClose with no onWindowClose handler ends the run", () => {
  const h = newHarness();
  h.qui.pushEvent("WindowClose");
  // `h.step()` just forwards to `h.qui.step()` -- assert on the underlying
  // native call too, pinning the exact contract a consumer's own harness
  // calls through.
  assert.equal(h.qui.step(), false);
});

test("ShellApp + harness: an onWindowClose handler returning true vetoes the close", () => {
  let called = 0;
  const h = newHarness({
    onWindowClose: () => {
      called += 1;
      return true;
    },
  });
  h.qui.pushEvent("WindowClose");
  assert.equal(h.step(), true);
  assert.equal(called, 1);
});

test("ShellApp + harness: an onWindowClose handler returning nothing ends the run", () => {
  let called = 0;
  const h = newHarness({
    onWindowClose: () => {
      called += 1;
      /* no return */
    },
  });
  h.qui.pushEvent("WindowClose");
  assert.equal(h.step(), false);
  assert.equal(called, 1);
});

// A shell op (`app.shell.showPanel`/`setSidebarVisible`/etc.) only queues a
// request, applied by the adapter on the next event or tick -- the same
// dispatch `WindowClose` itself rides through. An unvetoed close must still
// end the run even with one of these queued, never get turned back into a
// redraw by the panel/tab/shell-op application that happens after
// `onWindowClose` runs.
test("ShellApp + harness: a queued shell op does not turn an unvetoed WindowClose into a redraw", () => {
  const h = newHarness();
  h.app.shell.setSidebarVisible(false);
  h.qui.pushEvent("WindowClose");
  assert.equal(h.step(), false);
});

test("ShellApp + harness: a queued shell op still redraws when onWindowClose vetoes the close", () => {
  let called = 0;
  const h = newHarness({
    onWindowClose: () => {
      called += 1;
      return true;
    },
  });
  h.app.shell.setSidebarVisible(false);
  h.qui.pushEvent("WindowClose");
  assert.equal(h.step(), true);
  assert.equal(called, 1);
  h.refresh();
  h.assertNotText("FILES");
});
