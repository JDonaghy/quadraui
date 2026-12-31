// Black-box coverage for `App`'s `onWindowClose` veto: `AppOptions.onWindowClose`
// and `setOnWindowClose` let an app keep its window open on a `WindowClose`
// event, mirroring the raw `QuiApp.setHandler`/`window_close_reaction`
// contract `tests/callbacks.test.ts` already covers at the native layer --
// `true` vetoes the close, anything else (including no handler at all) lets
// it close exactly as before this option existed.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Text } = require("@quadraui/node/app");

test("WindowClose with no onWindowClose handler closes, same as before this option existed", () => {
  const app = new App(40, 6, { view: () => Text("x") });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});

test("onWindowClose returning true vetoes the close and keeps the window open", () => {
  let called = 0;
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => {
      called += 1;
      return true;
    },
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true);
  assert.equal(called, 1);
});

test("onWindowClose returning nothing lets the window close", () => {
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => {
      /* no return */
    },
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});

test("onWindowClose returning false lets the window close", () => {
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => false,
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});

test("quit() called later from an onWindowClose veto's own async follow-up still closes the window", async () => {
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => {
      Promise.resolve().then(() => app.quit());
      return true;
    },
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true, "the veto itself keeps the window open");
  await app.drain();
  assert.equal(app.step(), false, "the deferred quit() ends the run");
});

test("setOnWindowClose registers a handler alongside AppOptions.onWindowClose, in order; the first true wins", () => {
  const calls: string[] = [];
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => {
      calls.push("options");
      return false;
    },
  });
  app.setOnWindowClose(() => {
    calls.push("later");
    return true;
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true);
  assert.deepEqual(calls, ["options", "later"]);
});

test("the returned unsubscribe removes only its own registration", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x") });
  const handler = () => {
    calls.push("dup");
    return true;
  };
  const off = app.setOnWindowClose(handler);
  app.setOnWindowClose(handler);
  off();
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true);
  assert.deepEqual(calls, ["dup"]);
});

test("setOnWindowClose(undefined) clears every handler, AppOptions.onWindowClose included", () => {
  const app = new App(40, 6, {
    view: () => Text("x"),
    onWindowClose: () => true,
  });
  app.setOnWindowClose(() => true);
  app.setOnWindowClose(undefined);
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});
