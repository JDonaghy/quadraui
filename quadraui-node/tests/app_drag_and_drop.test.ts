// A `draggable`/`dropTarget` leaf's generic drag gesture
// (`DragGestureWireEvent`) round-trips through the real engine --
// `InteractionEngine::handle`'s `GestureDrag` arm/continue/clear -- not a
// synthetic event this layer invents itself. Mirrors
// `quadraui_binding_core::engine`'s own headless press/move/release tests
// (`drag_started_on_a_draggable_list_row_carries_its_own_row_index`,
// `drag_over_a_different_row_of_the_same_list_carries_its_own_row_index`)
// one layer up, through `App`'s typed `List` node and its
// `onDragStart`/`onDragOver`/`onDrop` callbacks.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { App, List } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function row(text: string) {
  return { text: { spans: [{ text, fg: null, bg: null }] } };
}

function build() {
  const started: unknown[] = [];
  const over: unknown[] = [];
  const dropped: unknown[] = [];
  const app = new App({
    view: () =>
      List([row("alpha"), row("beta"), row("gamma")], {
        id: "list",
        hasFocus: true,
        draggable: true,
        dropTarget: "rows",
        onDragStart: (indices: number[]) => started.push(indices),
        onDragOver: (targetIdx: number | null, modifiers: unknown) => over.push([targetIdx, modifiers]),
        onDrop: (sourceId: string, indices: number[], targetIdx: number | null, modifiers: unknown) =>
          dropped.push([sourceId, indices, targetIdx, modifiers]),
      }),
    width: 20,
    height: 8,
  });
  return { started, over, dropped, h: harness(app) };
}

test("a press-move-release on a draggable/drop_target list row fires onDragStart, onDragOver and onDrop", () => {
  const { started, over, dropped, h } = build();
  const [x0, y0] = h.locateAll("alpha")[0];
  const [x2, y2] = h.locateAll("gamma")[0];
  h.dragAt([x0, y0], [x2, y2]);

  assert.deepEqual(started, [[0]]);
  assert.equal(over.length, 1);
  const [overTargetIdx, overModifiers] = over[0] as [number | null, Record<string, boolean>];
  assert.equal(overTargetIdx, 2);
  assert.deepEqual(overModifiers, { shift: false, ctrl: false, alt: false, cmd: false });

  assert.equal(dropped.length, 1);
  const [sourceId, indices, targetIdx, dropModifiers] = dropped[0] as [
    string,
    number[],
    number | null,
    Record<string, boolean>,
  ];
  assert.equal(sourceId, "list");
  assert.deepEqual(indices, [0]);
  assert.equal(targetIdx, 2);
  assert.deepEqual(dropModifiers, { shift: false, ctrl: false, alt: false, cmd: false });
});

test("a press-move-release with no onDragStart/onDragOver/onDrop registered claims nothing, every step falls through to onEvent", () => {
  const fallenThrough: unknown[] = [];
  const app = new App({
    view: () => List([row("alpha"), row("beta")], { id: "list", hasFocus: true }),
    onEvent: (event: unknown) => fallenThrough.push(event),
    width: 20,
    height: 8,
  });
  const h = harness(app);
  const [x0, y0] = h.locateAll("alpha")[0];
  const [x1, y1] = h.locateAll("beta")[0];
  h.dragAt([x0, y0], [x1, y1]);

  // Neither row is `draggable` here, so the engine never arms a
  // `GestureDrag` at all -- no `DragGestureWireEvent` of any kind reaches
  // `onEvent` (unlike `SelectionChanged`, which this list's own built-in
  // click semantics still raises and which falls through unclaimed since
  // no `onSelect` is registered either).
  const kinds = fallenThrough
    .filter((event): event is Record<string, unknown> => typeof event === "object" && event !== null)
    .map((event) => event.kind)
    .filter((kind) => kind !== undefined);
  assert.deepEqual(kinds, []);
});
