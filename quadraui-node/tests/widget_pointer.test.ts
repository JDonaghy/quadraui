// A `defineWidget` component receives raw pointer drags and wheel turns, so
// drag-to-pan and scroll-to-zoom are reachable from a script widget.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { defineWidget, App, Text, Column } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

interface Seen {
  events: any[];
  panX: number;
  zoom: number;
}

function build(grab = true) {
  const seen: Seen = { events: [], panX: 0, zoom: 1 };
  let anchor: number | null = null;
  const Canvasish = defineWidget({
    measure: () => ({ width: 20, height: 4 }),
    paint: () => ({
      ops: [{ TextRun: { rect: { x: 0, y: 0, width: 20, height: 1 }, text: `pan=${seen.panX} zoom=${seen.zoom}`, color: { r: 255, g: 255, b: 255, a: 255 } } }],
      regions: [],
    }),
    onEvent(event: any) {
      seen.events.push(event);
      if (event.Pointer) {
        const p = event.Pointer;
        if (p.phase === "Down") {
          anchor = p.x - seen.panX;
          return grab;
        }
        if (p.phase === "Move" && anchor !== null) seen.panX = p.x - anchor;
        if (p.phase === "Up") anchor = null;
        return true;
      }
      if (event.Wheel) {
        seen.zoom += event.Wheel.dy > 0 ? 1 : -1;
        return true;
      }
      return false;
    },
  });
  const app = new App({ view: () => Column([Canvasish({}), Text("below")]), width: 30, height: 8 });
  return { app, seen, h: harness(app) };
}

test("a consumed press starts a drag: moves and the release reach the widget", () => {
  const { seen, h } = build();
  h.dragAt([2, 1], [9, 1]);
  const phases = seen.events.filter((e) => e.Pointer).map((e) => e.Pointer.phase);
  assert.deepEqual(phases, ["Down", "Move", "Up"]);
  assert.equal(seen.panX, 7);
  h.assertText("pan=7 zoom=1");
});

test("pointer events carry widget-local coordinates, the button and modifiers", () => {
  const { seen, h } = build();
  h.dragAt([2, 1], [9, 1]);
  const down = seen.events.find((e) => e.Pointer).Pointer;
  assert.equal(down.x, 2);
  assert.equal(down.y, 1);
  assert.equal(down.button, "Left");
  assert.deepEqual(down.mods, { shift: false, ctrl: false, alt: false, cmd: false });
});

test("a drag keeps tracking when the pointer leaves the widget", () => {
  const { seen, h } = build();
  // Row 23 is the "below" text, outside the widget.
  h.dragAt([2, 1], [30, 23]);
  assert.equal(seen.events.filter((e) => e.Pointer && e.Pointer.phase === "Move").length, 1);
  assert.equal(seen.panX, 28);
});

test("a declined press starts no drag", () => {
  const { seen, h } = build(false);
  h.dragAt([2, 1], [9, 1]);
  assert.deepEqual(
    seen.events.filter((e) => e.Pointer).map((e) => e.Pointer.phase),
    ["Down"],
  );
  assert.equal(seen.panX, 0);
});

test("the scroll wheel over the widget reaches it with its delta and position", () => {
  const { seen, h } = build();
  h.scrollAt(4, 1, 1);
  h.assertText("zoom=2");
  h.scrollAt(4, 1, -1);
  h.scrollAt(4, 1, -1);
  h.assertText("zoom=0");
  const wheel = seen.events.find((e) => e.Wheel).Wheel;
  assert.equal(wheel.dy, 1);
  assert.equal(wheel.x, 4);
  assert.equal(wheel.y, 1);
});

test("a wheel turn outside the widget never reaches it", () => {
  const { seen, h } = build();
  h.scrollAt(4, 23, 1);
  assert.equal(seen.events.filter((e) => e.Wheel).length, 0);
});
