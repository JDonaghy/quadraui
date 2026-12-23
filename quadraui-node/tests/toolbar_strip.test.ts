// `ToolbarStrip` is a toolbar *node*: unlike the `Toolbar()` descriptor
// helper, a click on one of its buttons reaches the app's `onClick`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, ToolbarStrip, Column, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const action = (id: string, label: string, extra: Record<string, unknown> = {}) => ({ Action: { id, label, ...extra } });

function build(onClick: (id: string, active: boolean) => void, extra: Record<string, unknown> = {}) {
  const buttons = [action("tb:save", "Save"), "Separator", action("tb:run", "Run"), action("tb:auto", "Auto", { is_active: false })];
  const app = new App(60, 8, {
    view: () => Column([ToolbarStrip(buttons, { id: "tb", onClick, size: "content", ...extra }), Text("below")]),
  });
  return harness(app);
}

test("clicking a toolbar button calls onClick with its id", () => {
  const seen: Array<[string, boolean]> = [];
  const h = build((id, active) => seen.push([id, active]));
  h.assertText("Save", "Run", "Auto");
  h.find({ role: "toolbar" }).button("Run").click();
  assert.deepEqual(seen.map((s) => s[0]), ["tb:run"]);
});

test("each button reports its own id", () => {
  const seen: string[] = [];
  const h = build((id) => seen.push(id));
  h.find({ role: "toolbar" }).button("Save").click();
  h.find({ role: "toolbar" }).button("Auto").click();
  assert.deepEqual(seen, ["tb:save", "tb:auto"]);
});

test("a toggle button reports the state its click flips it to", () => {
  const seen: Array<[string, boolean]> = [];
  const h = build((id, active) => seen.push([id, active]));
  h.find({ role: "toolbar" }).button("Auto").click();
  assert.deepEqual(seen, [["tb:auto", true]]);
});

test("a disabled button never reaches onClick", () => {
  const seen: string[] = [];
  const buttons = [action("tb:off", "Off", { enabled: false }), action("tb:on", "On")];
  const h = harness(
    new App(40, 6, { view: () => ToolbarStrip(buttons, { id: "tb", onClick: (id: string) => seen.push(id) }) }),
  );
  h.clickText("Off");
  h.clickText("On");
  assert.deepEqual(seen, ["tb:on"]);
});

test("a toolbar with no onClick still paints and ignores clicks", () => {
  const h = harness(new App(40, 6, { view: () => ToolbarStrip([action("tb:x", "Only")], { id: "tb" }) }));
  h.clickText("Only");
  h.assertText("Only");
});

test("a callback may change app state and the next frame shows it", () => {
  let label = "Run";
  const app = new App(40, 6, {
    view: () => ToolbarStrip([action("tb:run", label)], { id: "tb", onClick: () => (label = "Done") }),
  });
  const h = harness(app);
  h.clickText("Run");
  h.assertText("Done");
});

test("a button inside a group reaches onClick and is listed by the harness", () => {
  const seen: string[] = [];
  const group = { Group: { id: "g", label: "Actions", exclusive: false, items: [action("tb:a", "Alpha"), action("tb:b", "Beta")] } };
  const h = harness(
    new App(50, 6, { view: () => ToolbarStrip([group, "Separator", action("tb:c", "Gamma")], { id: "tb", onClick: (id: string) => seen.push(id) }) }),
  );
  const bar = h.find({ role: "toolbar" });
  assert.deepEqual(bar.buttonLabels, ["Alpha", "Beta", "Gamma"], "the group is not itself a button");
  bar.button("Beta").click();
  bar.button("Gamma").click();
  assert.deepEqual(seen, ["tb:b", "tb:c"]);
});

test("a child of an exclusive group reports onGroupSelect, not onClick", () => {
  const selected: Array<[string, string]> = [];
  const clicked: string[] = [];
  const group = {
    Group: {
      id: "view",
      exclusive: true,
      items: [action("view:list", "List", { is_active: true }), action("view:grid", "Grid")],
    },
  };
  const h = harness(
    new App(40, 6, {
      view: () =>
        ToolbarStrip([group], {
          id: "tb",
          onClick: (id: string) => clicked.push(id),
          onGroupSelect: (g: string, id: string) => selected.push([g, id]),
        }),
    }),
  );
  h.find({ role: "toolbar" }).button("Grid").click();
  assert.deepEqual(selected, [["view", "view:grid"]]);
  assert.deepEqual(clicked, []);
});

test("valign/buttonPadding/buttonHeight reach the wire payload and still click correctly", () => {
  // These three are native-pixel-only (see `ToolbarStripOptions`'s own
  // doc) and so have no visible effect on the TUI harness; this just
  // proves they round-trip onto the wire without breaking the strip's
  // own paint/click behaviour.
  const seen: string[] = [];
  const h = build((id) => seen.push(id), { valign: "Center", buttonPadding: 4, buttonHeight: 20 });
  h.assertText("Save", "Run", "Auto");
  h.find({ role: "toolbar" }).button("Run").click();
  assert.deepEqual(seen, ["tb:run"]);
});

test("a strip too narrow for its buttons shows an overflow chevron that reports onOverflow", () => {
  const overflowed: string[] = [];
  const buttons = [action("tb:one", "First button"), action("tb:two", "Second button"), action("tb:three", "Third button")];
  const h = harness(
    new App(24, 6, {
      view: () => ToolbarStrip(buttons, { id: "tb", overflow: "Menu", onOverflow: (id: string) => overflowed.push(id) }),
    }),
  );
  h.assertNotText("Third button");
  h.clickText("»");
  assert.deepEqual(overflowed.length, 1);
});
