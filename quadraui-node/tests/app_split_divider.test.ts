// Black-box coverage for `Split`'s `divider` option through the published
// `@quadraui/node/app` + `@quadraui/node/testing` surface: the option
// reaches the wire as the split node's `"divider"` key and the TUI cell
// painter draws the divider in that line family.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Split, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function splitApp(options: Record<string, unknown>) {
  return harness(new App(40, 4, { view: () => Split(Text("L"), Text("R"), { id: "sp", ...options }) }));
}

test("Split paints a single-line divider by default", () => {
  const h = splitApp({});
  assert.ok(h.contains("│"), h.screen());
  assert.ok(!h.contains("║"), h.screen());
});

test("Split's divider: \"double\" paints a double-bar divider", () => {
  const h = splitApp({ divider: "double" });
  assert.ok(h.contains("║"), h.screen());
  assert.ok(!h.contains("│"), h.screen());
  assert.ok(h.contains("L") && h.contains("R"), h.screen());
});

test("Split's divider: \"heavy\" on a vertical split paints a heavy row", () => {
  const h = splitApp({ divider: "heavy", orientation: "vertical" });
  assert.ok(h.contains("━"), h.screen());
  assert.ok(!h.contains("─"), h.screen());
});

test("an unknown divider name is a decode error, not a silent fallback", () => {
  assert.throws(() => splitApp({ divider: "dotted" }), /"divider" must be one of/);
});
