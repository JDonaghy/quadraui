// Black-box coverage for `App.setOnEvent`'s handler chain: a registration
// adds a global `onEvent` handler alongside `AppOptions.onEvent` and every
// earlier one instead of replacing it, handlers run in registration order,
// the first to return `true` claims the event, and the returned function
// removes exactly that registration.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

function key(name: string) {
  const k = name.length > 1 ? { Named: name } : { Char: name };
  return { KeyPressed: { key: k, modifiers: NO_MODS, repeat: false } };
}

test("setOnEvent composes with AppOptions.onEvent instead of replacing it", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x"), onEvent: () => (calls.push("options"), false) });
  app.setOnEvent(() => (calls.push("setOnEvent"), false));
  harness(app).press("a");
  assert.deepEqual(calls, ["options", "setOnEvent"]);
});

test("two setOnEvent registrations both run, in registration order", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x") });
  app.setOnEvent(() => (calls.push("first"), false));
  app.setOnEvent(() => (calls.push("second"), false));
  harness(app).press("a");
  assert.deepEqual(calls, ["first", "second"]);
});

test("a handler returning true claims the event: later handlers and the quit keys don't see it", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x"), onEvent: () => (calls.push("options"), true) });
  app.setOnEvent(() => (calls.push("later"), false));
  assert.equal(app.step(), true);
  app.pushEvent(key("q"));
  assert.equal(app.step(), true, "a claimed q still quit the app");
  assert.deepEqual(calls, ["options"]);
});

test("an unclaimed quit key still quits after every handler has run", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x"), onEvent: () => (calls.push("options"), false) });
  app.setOnEvent(() => (calls.push("later"), false));
  assert.equal(app.step(), true);
  app.pushEvent(key("q"));
  assert.equal(app.step(), false);
  assert.deepEqual(calls, ["options", "later"]);
});

test("the returned unsubscribe removes only its own registration", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x"), onEvent: () => (calls.push("options"), false) });
  const handler = () => (calls.push("dup"), false);
  const off = app.setOnEvent(handler);
  app.setOnEvent(handler);
  off();
  off();
  harness(app).press("a");
  assert.deepEqual(calls, ["options", "dup"]);
});

test("setOnEvent(undefined) clears every handler, AppOptions.onEvent included", () => {
  const calls: string[] = [];
  const app = new App(40, 6, { view: () => Text("x"), onEvent: () => (calls.push("options"), false) });
  app.setOnEvent(() => (calls.push("later"), false));
  const off = app.setOnEvent(undefined);
  assert.equal(typeof off, "function");
  harness(app).press("a");
  assert.deepEqual(calls, []);
});

test("a handler registered mid-event joins the chain from the next event on", () => {
  const calls: string[] = [];
  let added = false;
  const app = new App(40, 6, {
    view: () => Text("x"),
    onEvent: () => {
      calls.push("options");
      if (!added) {
        added = true;
        app.setOnEvent(() => (calls.push("added"), false));
      }
      return false;
    },
  });
  const h = harness(app);
  h.press("a");
  assert.deepEqual(calls, ["options"]);
  h.press("b");
  assert.deepEqual(calls, ["options", "options", "added"]);
});
