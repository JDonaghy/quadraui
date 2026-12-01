// Black-box coverage for the standalone `TextField`/`Image` app-layer
// nodes (`js/app/nodes.ts`'s `TextField`/`Image`): the wire shape each
// builds, and -- for `TextField` -- the real end-to-end callback wiring
// (`onChange`/`onSubmit` through the engine's own focus and typing, and
// `onCancel` through this layer's own `App._dispatch` Escape claim, since
// `quadraui::TextField` itself has no Escape behaviour of its own). Mirrors
// `quadraui-py/tests/test_app_textfield_image_nodes.py` 1:1.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Image, TextField } = require("@quadraui/node/app");

const NO_MODS = { shift: false, ctrl: false, alt: false, cmd: false };

function keyEvent(key: unknown) {
  return { KeyPressed: { key, modifiers: NO_MODS, repeat: false } };
}

function focus(app: InstanceType<typeof App>, widgetId: string) {
  app.pushEvent({ FocusChanged: widgetId });
  app.step();
}

// --- wire shape --------------------------------------------------------

test("TextField builds the expected wire object", () => {
  const node = TextField("hi", {
    id: "tf:1",
    placeholder: "search",
    selection: [1, null],
    hasFocus: true,
    clearable: true,
  });
  const app = new App(20, 5, { view: () => node });
  const payload = (app._render() as Record<string, Record<string, unknown>>).text_field;
  assert.deepEqual(payload, {
    id: "tf:1",
    value: "hi",
    placeholder: "search",
    has_focus: true,
    cursor: 1,
    selection_anchor: null,
    clearable: true,
  });
});

test("TextField omits unset optional fields", () => {
  const app = new App(20, 5, { view: () => TextField("", { id: "tf:1" }) });
  const payload = (app._render() as Record<string, Record<string, unknown>>).text_field;
  assert.deepEqual(payload, { id: "tf:1", value: "", placeholder: "", has_focus: false });
});

test("Image builds the expected wire object from a plain path", () => {
  const app = new App(20, 5, { view: () => Image("assets/logo.png", { id: "img:1", fallbackText: "[LOGO]" }) });
  const payload = (app._render() as Record<string, Record<string, unknown>>).image;
  assert.deepEqual(payload, {
    id: "img:1",
    source: { Path: "assets/logo.png" },
    fit: "Contain",
    fallback_text: "[LOGO]",
  });
});

test("Image accepts raw bytes and an intrinsic size", () => {
  const bytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47]);
  const app = new App(20, 5, {
    view: () => Image(bytes, { id: "img:1", fit: "Cover", fallbackText: "[X]", intrinsicSize: [32, 16] }),
  });
  const payload = (app._render() as Record<string, Record<string, unknown>>).image;
  assert.deepEqual(payload.source, { Bytes: Array.from(bytes) });
  assert.equal(payload.fit, "Cover");
  assert.deepEqual(payload.intrinsic_size, [32, 16]);
});

test("Image passes through an already-tagged source object", () => {
  const app = new App(20, 5, { view: () => Image({ Path: "logo.png" }, { id: "img:1", fallbackText: "[LOGO]" }) });
  const payload = (app._render() as Record<string, Record<string, unknown>>).image;
  assert.deepEqual(payload.source, { Path: "logo.png" });
});

test("Image fallback text renders when no real pixels are available", () => {
  // The headless test backend never confirms Kitty-protocol graphics
  // support, so an `Image` always paints `fallbackText` here -- the same
  // forced-legacy-caps path a real terminal falls back to.
  const app = new App(40, 20, { view: () => Image("assets/logo.png", { id: "img:1", fallbackText: "[LOGO]" }) });
  assert.ok(app.screenContains("[LOGO]"));
});

// --- real end-to-end dispatch, through the engine's own focus/typing ----

test("typing into a TextField fires onChange and Enter fires onSubmit", () => {
  const changed: string[] = [];
  const submitted: string[] = [];

  const app = new App(40, 20, {
    view: () =>
      TextField("hi", {
        id: "tf:1",
        onChange: (v: string) => changed.push(v),
        onSubmit: (v: string) => submitted.push(v),
      }),
  });
  focus(app, "tf:1");

  app.pushEvent({ CharTyped: "!" });
  app.step();
  assert.deepEqual(changed, ["hi!"]);
  assert.deepEqual(submitted, []);

  app.pushEvent(keyEvent({ Named: "Enter" }));
  app.step();
  // `view()` never fed the `onChange` edit back into `value` (a
  // controlled field with no app-side state update), so Enter still
  // commits the descriptor's own stale "hi" rather than the live "hi!".
  assert.deepEqual(submitted, ["hi"]);
});

test("Escape while a TextField is focused fires onCancel instead of quitting", () => {
  const cancelled: number[] = [];

  const app = new App(40, 20, {
    view: () => TextField("hi", { id: "tf:1", onCancel: () => cancelled.push(1) }),
  });
  focus(app, "tf:1");

  app.pushEvent(keyEvent({ Named: "Escape" }));
  assert.equal(app.step(), true, "a claimed Escape must not also trigger the default quit keys");
  assert.deepEqual(cancelled, [1]);
});

test("Escape with no onCancel still falls through to the default quit keys", () => {
  const app = new App(40, 20, { view: () => TextField("hi", { id: "tf:1" }) });
  focus(app, "tf:1");

  app.pushEvent(keyEvent({ Named: "Escape" }));
  assert.equal(app.step(), false, "with no onCancel registered, Escape must still quit as before");
});
