// Black-box coverage for a built-in quit key (`q`/Escape/Ctrl-C, see
// `AppOptions.quitKeys`) running the same `onWindowClose` veto chain as a
// `WindowClose` event, instead of bypassing it -- see
// `app_on_window_close.test.ts` for the `WindowClose`-only coverage this
// mirrors, and `app_ergonomics.test.ts` for the quit keys' own behaviour
// with no `onWindowClose` handler at all.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Text } = require("@quadraui/node/app");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

function key(name: string, mods: Record<string, boolean> = {}) {
  const k = name.length > 1 ? { Named: name } : { Char: name };
  return { KeyPressed: { key: k, modifiers: { ...NO_MODS, ...mods }, repeat: false } };
}

const QUIT_KEY_EVENTS = [
  ["q", key("q")],
  ["Escape", key("Escape")],
  ["Ctrl-C", key("c", { ctrl: true })],
] as const;

for (const [label, event] of QUIT_KEY_EVENTS) {
  test(`${label}: an onWindowClose handler returning true vetoes it and runs the handler`, () => {
    let called = 0;
    const app = new App(20, 4, {
      view: () => Text("hi"),
      onWindowClose: () => {
        called += 1;
        return true;
      },
    });
    app.pushEvent(event);
    assert.equal(app.step(), true, "vetoed: the run keeps going");
    assert.equal(called, 1);
  });
}

for (const [label, event] of QUIT_KEY_EVENTS) {
  test(`${label}: with no onWindowClose handler, it still quits as before`, () => {
    const app = new App(20, 4, { view: () => Text("hi") });
    app.pushEvent(event);
    assert.equal(app.step(), false);
  });
}

for (const [label, event] of QUIT_KEY_EVENTS) {
  test(`${label}: an onWindowClose handler returning nothing still quits`, () => {
    const app = new App(20, 4, {
      view: () => Text("hi"),
      onWindowClose: () => {
        /* no return */
      },
    });
    app.pushEvent(event);
    assert.equal(app.step(), false);
  });
}

test("app.quit() ends the run even with a vetoing onWindowClose handler", () => {
  const app = new App(20, 4, {
    view: () => Text("hi"),
    onWindowClose: () => true,
  });
  app.quit();
  assert.equal(app.step(), false);
});

test("setOnWindowClose registrations also veto a quit key, in order, alongside AppOptions.onWindowClose", () => {
  const calls: string[] = [];
  const app = new App(20, 4, {
    view: () => Text("hi"),
    onWindowClose: () => {
      calls.push("options");
      return false;
    },
  });
  app.setOnWindowClose(() => {
    calls.push("later");
    return true;
  });
  app.pushEvent(key("q"));
  assert.equal(app.step(), true);
  assert.deepEqual(calls, ["options", "later"]);
});
