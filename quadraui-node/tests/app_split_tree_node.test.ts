// Black-box coverage for `SplitTree`/`SplitTreeLeaf`/`SplitTreeSplit` through
// the published `@quadraui/node/app` + `@quadraui/node/testing` surface:
// a recursive spec builds an N-pane `split_tree` wire node, every pane
// paints, and a divider drag reports which split moved. Also covers
// `Split`'s own `onResize`, wired through the same `SplitDividerDragged`
// event. Mirrors `quadraui-py/tests/test_app_typed_layer_parity.py`'s
// "Split / SplitTree on_resize" section.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Split, SplitTree, SplitTreeLeaf, SplitTreeSplit, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function closeTo(actual: number, expected: number): void {
  assert.ok(Math.abs(actual - expected) < 1e-4, `${actual} is not close to ${expected}`);
}

test("Split's onResize reports the dragged ratio", () => {
  const ratios: number[] = [];
  const h = harness(
    new App(40, 8, {
      view: () => Split(Text("left"), Text("right"), { id: "s", onResize: (ratio: number) => ratios.push(ratio) }),
    }),
  );

  h.find({ id: "s" }).dragDivider(0.25);

  assert.deepEqual(ratios, [0.25]);
  closeTo(h.find({ id: "s" }).ratio, 0.25);
});

test("SplitTree paints every pane and reports which divider moved", () => {
  const moves: Array<[number, number]> = [];
  const root = SplitTreeSplit(SplitTreeLeaf(Text("pane-a")), SplitTreeSplit(SplitTreeLeaf(Text("pane-b")), SplitTreeLeaf(Text("pane-c")), { orientation: "vertical" }), {
    ratio: 0.4,
  });
  const h = harness(
    new App(60, 10, { view: () => SplitTree(root, { id: "st", onResize: (splitIndex: number, ratio: number) => moves.push([splitIndex, ratio]) }) }),
  );

  h.assertText("pane-a", "pane-b", "pane-c");

  h.find({ id: "st" }).dragDivider(0.7, 1);

  assert.equal(moves.length, 1);
  assert.equal(moves[0][0], 1);
  closeTo(moves[0][1], 0.7);
});

test("a lone SplitTreeLeaf paints its one pane with no divider line", () => {
  const h = harness(new App(30, 4, { view: () => SplitTree(SplitTreeLeaf(Text("solo")), { id: "st" }) }));

  h.assertText("solo");
  assert.ok(!h.contains("│") && !h.contains("─"), h.screen());
});
