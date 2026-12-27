// `Text`/`TextDisplay` `padding` + `valign`, and `ComboBox` `paddingX`,
// asserted on the painted TUI screen -- the Node counterpart of
// `quadraui-py/tests/test_text_padding_valign.py`.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Column, ComboBox, Text, TextDisplay } = require("@quadraui/node/app");

function locate(app: any, needle: string): [number, number] {
  const lines = app.screen().split("\n");
  for (let row = 0; row < lines.length; row++) {
    const col = lines[row].indexOf(needle);
    if (col !== -1) return [row, col];
  }
  throw new Error(`${JSON.stringify(needle)} not on screen:\n${app.screen()}`);
}

test("padding x insets a Text label from its slot edge", () => {
  const app = new App(30, 8, { view: () => Column([Text("HDR", { padding: { x: 16 } }), Text("below")]) });
  assert.deepEqual(locate(app, "HDR"), [0, 2]);
  assert.deepEqual(locate(app, "below"), [1, 0]);
});

test("valign Center centres a Text label in a taller slot", () => {
  const app = new App(30, 10, {
    view: () => Column([Text("HDR", { padding: { x: 16 }, valign: "Center", size: 80 }), Text("below")]),
  });
  const [slotRows] = locate(app, "below");
  assert.equal(slotRows, 5);
  assert.deepEqual(locate(app, "HDR"), [Math.floor((slotRows - 1) / 2), 2]);
});

test("TextDisplay accepts padding and valign", () => {
  const lines = [{ spans: [{ text: "one" }] }, { spans: [{ text: "two" }] }];
  const app = new App(30, 10, {
    view: () => Column([TextDisplay(lines, { padding: { x: 8 }, valign: "Bottom", size: 96 }), Text("below")]),
  });
  const [slotRows] = locate(app, "below");
  assert.deepEqual(locate(app, "two"), [slotRows - 1, 1]);
  assert.deepEqual(locate(app, "one"), [slotRows - 2, 1]);
});

test("ComboBox paddingX insets its value inside the border", () => {
  const view = (paddingX?: number) => () =>
    Column([ComboBox(["Local Postgres"], "Local Postgres", { paddingX, size: "content" }), Text("x")]);
  const flush = new App(40, 6, { view: view(undefined) });
  const padded = new App(40, 6, { view: view(2) });
  assert.equal(locate(padded, "Local Postgres")[1], locate(flush, "Local Postgres")[1] + 2);
});
