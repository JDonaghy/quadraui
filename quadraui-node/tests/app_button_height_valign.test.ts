// `Button` `height`/`valign`/`padding`, asserted on the painted TUI
// screen -- the Node counterpart of
// `quadraui-py/tests/test_button_height_valign.py`.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Button, Column, Text } = require("@quadraui/node/app");

function locate(app: any, needle: string): [number, number] {
  const lines = app.screen().split("\n");
  for (let row = 0; row < lines.length; row++) {
    const col = lines[row].indexOf(needle);
    if (col !== -1) return [row, col];
  }
  throw new Error(`${JSON.stringify(needle)} not on screen:\n${app.screen()}`);
}

test("an unsized Button still centres in a taller slot by default", () => {
  const app = new App(30, 10, { view: () => Column([Button("OK", { id: "btn", size: 80 }), Text("below")]) });
  const [slotRows] = locate(app, "below");
  assert.equal(slotRows, 5);
  assert.deepEqual(locate(app, "[ OK ]"), [Math.floor((slotRows - 1) / 2), 0]);
});

test("height and valign Top pins the pill to the slot's first row", () => {
  const app = new App(30, 10, {
    view: () => Column([Button("OK", { id: "btn", height: 16, valign: "Top", size: 80 }), Text("below")]),
  });
  const [slotRows] = locate(app, "below");
  assert.equal(slotRows, 5);
  assert.deepEqual(locate(app, "[ OK ]"), [0, 0]);
});

test("height and valign Bottom pins the pill to the slot's last row", () => {
  const app = new App(30, 10, {
    view: () => Column([Button("OK", { id: "btn", height: 16, valign: "Bottom", size: 80 }), Text("below")]),
  });
  const [slotRows] = locate(app, "below");
  assert.deepEqual(locate(app, "[ OK ]"), [slotRows - 1, 0]);
});

test("height and valign Center centres the fixed-height pill", () => {
  const app = new App(30, 10, {
    view: () => Column([Button("OK", { id: "btn", height: 16, valign: "Center", size: 80 }), Text("below")]),
  });
  const [slotRows] = locate(app, "below");
  assert.deepEqual(locate(app, "[ OK ]"), [Math.floor((slotRows - 1) / 2), 0]);
});

test("padding insets the Button leaf horizontally", () => {
  // 16 portable px is two 8px-wide cells.
  const app = new App(30, 6, {
    view: () => Column([Button("OK", { id: "btn", padding: { x: 16 }, size: "content" }), Text("below")]),
  });
  assert.equal(locate(app, "[ OK ]")[1], 2);
});

test("an unknown valign is rejected", () => {
  assert.throws(() => Button("OK", { id: "btn", valign: "Middle" as any }), /Top, Center, Bottom/);
});
