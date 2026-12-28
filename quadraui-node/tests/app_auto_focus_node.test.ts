// Black-box coverage for `LayoutOptions.autoFocus` (`js/app/nodes.ts`):
// declarative initial focus, queued through `App._renderOnce` the same way
// any other `QuiAppActions` call is. Verifies the real end-to-end effect --
// a keystroke actually lands on the `autoFocus` field with no explicit
// `FocusChanged`/click -- not just that the option is accepted, since the
// gap this closes is specifically that `hasFocus` paints a cursor but
// never moves real keyboard focus.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Button, Column, TextDisplay, TextField } = require("@quadraui/node/app");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

function keyEvent(key: unknown) {
  return { KeyPressed: { key, modifiers: NO_MODS, repeat: false } };
}

function focus(app: InstanceType<typeof App>, widgetId: string) {
  app.pushEvent({ FocusChanged: widgetId });
  app.step();
}

test("autoFocus moves real keyboard focus to a TextField, not just its paint flag", () => {
  const changed: string[] = [];
  const app = new App(40, 20, {
    view: () => TextField("hi", { id: "tf:1", autoFocus: true, onChange: (v: string) => changed.push(v) }),
  });

  // The constructor's own priming `qui.screen()` call already rendered once
  // and queued the `setFocus`; a deferred action only applies once a
  // dispatch (handle/tick) returns, so one more step -- with nothing
  // pushed, so it ticks -- is what actually flushes it. No `FocusChanged`
  // is ever pushed by this test.
  app.step();

  app.pushEvent({ CharTyped: "!" });
  app.step();
  assert.deepEqual(changed, ["hi!"], "a keystroke must reach the autoFocus field with no explicit focus push");
});

test("autoFocus claims focus once, not on every re-render", () => {
  const changedA: string[] = [];
  const changedB: string[] = [];
  const app = new App(40, 20, {
    view: () =>
      Column([
        TextField("a", { id: "tf:a", autoFocus: true, onChange: (v: string) => changedA.push(v) }),
        TextField("b", { id: "tf:b", onChange: (v: string) => changedB.push(v) }),
      ]),
  });
  app.step(); // flush the initial autoFocus claim on "tf:a"

  // Move focus elsewhere by hand; `view()` keeps passing `autoFocus: true`
  // for "tf:a" on every later render, so this is the regression autoFocus
  // being "every render" instead of "first render" would cause.
  focus(app, "tf:b");

  app.pushEvent({ CharTyped: "x" });
  app.step();
  // `focus`'s own `step()` call already re-rendered once with "tf:a"
  // carrying `autoFocus: true` again; if that had re-claimed focus, this
  // keystroke would land on "tf:a" instead of "tf:b".
  assert.deepEqual(changedA, []);
  assert.deepEqual(changedB, ["bx"]);
});

test("autoFocus never leaks into the wire payload", () => {
  const app = new App(20, 5, { view: () => TextField("hi", { id: "tf:1", autoFocus: true }) });
  const payload = (app._render() as Record<string, Record<string, unknown>>).text_field;
  assert.deepEqual(payload, { id: "tf:1", value: "hi", placeholder: "", has_focus: false });
});

test("autoFocus still reaches a Button given height (the inset path)", () => {
  // `Button`'s `height`/`valign`/`padding` wrap the leaf in a `Column` for
  // the slot; `autoFocus` must land on the leaf itself so real focus (and
  // so the Enter that activates it) targets the button, not that wrapper.
  const clicks: number[] = [];
  const app = new App(20, 5, {
    view: () => Button("OK", { id: "btn", height: 16, autoFocus: true, onClick: () => clicks.push(1) }),
  });
  app.step(); // flush the initial autoFocus claim

  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  assert.deepEqual(clicks, [1], "Enter must activate the real-focused button with no explicit focus push");
});

test("autoFocus still reaches a TextDisplay given padding (the inset path)", () => {
  // `TextDisplay`'s `padding`/`valign` wrap the leaf in a `Column` for the
  // slot; `autoFocus` must land on the scrollable leaf itself, not that
  // wrapper (which has no tab stop). A key the leaf doesn't claim for
  // scrolling bubbles back scoped to the leaf's own id (`{TextDisplay:
  // [id, {KeyPressed}]}`) only when the engine's real focus is on it --
  // landed on the wrapper instead, nothing is focused and this never fires.
  const seen: unknown[] = [];
  const lines = [{ spans: [{ text: "one" }] }];
  const app = new App(20, 5, {
    view: () =>
      TextDisplay(lines, { id: "doc", showScrollbar: true, padding: { x: 2 }, autoFocus: true }),
    onEvent: (event: unknown) => seen.push(event),
  });
  app.step(); // flush the initial autoFocus claim

  app.pushEvent(keyEvent({ Char: "w" }));
  app.step();
  assert.equal(seen.length, 1);
  const event = seen[0] as Record<string, unknown>;
  assert.ok("TextDisplay" in event, `expected a TextDisplay-scoped event, got ${JSON.stringify(event)}`);
  assert.deepEqual((event.TextDisplay as unknown[])[0], "doc");
});
