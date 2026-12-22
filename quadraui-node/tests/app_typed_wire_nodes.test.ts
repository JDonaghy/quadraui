// Black-box coverage for the six typed `nodes.ts` constructors that used to
// be reachable only through a hand-built `rawLeaf`: `CommandCenter`,
// `Palette`, `Terminal`, `Chart`, `DiffView` and `Progress`. The Node twin
// of `quadraui-py/tests/test_app_typed_wire_nodes.py`. Each case renders
// the node and checks its fields reach the painted descriptor; every
// interactive one also fires a real event through `App`'s own
// `event -> handle -> render` dispatch and checks it reaches the node's
// own `on*` callback. `Progress` is `non_interactive!` (see
// `quadraui::ProgressBar`'s own doc) -- it gets no event case, the same as
// this suite's `Image` precedent in `tests/app_textfield_image_nodes.test.ts`.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, CommandCenter, Palette, Terminal, Chart, DiffView, Progress } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

// --- CommandCenter -----------------------------------------------------------

test("CommandCenter renders its fields and onSearch fires on a click on the search box", () => {
  const seen: string[] = [];
  const h = harness(
    new App(40, 3, {
      view: () =>
        CommandCenter({
          id: "cc",
          backEnabled: true,
          forwardEnabled: false,
          searchLabel: "my-project",
          onBack: () => seen.push("back"),
          onSearch: () => seen.push("search"),
        }),
    }),
  );
  const cc = h.find({ id: "cc", role: "command_center" });
  assert.equal(cc.get("back_enabled"), true);
  assert.equal(cc.get("forward_enabled"), false);
  assert.equal(cc.get("search_label"), "my-project");
  h.clickText("my-project");
  assert.deepEqual(seen, ["search"]);
});

// --- Palette -----------------------------------------------------------------

test("Palette renders its items and onQueryChange/onConfirm fire from typing and Enter", () => {
  const events: string[] = [];
  let query = "";
  const items = [{ text: { spans: [{ text: "Save File", fg: null, bg: null }] } }];
  const h = harness(
    new App(40, 8, {
      view: () =>
        Palette(items, {
          id: "pal",
          title: "Commands",
          hasFocus: true,
          query,
          onQueryChange: (value: string) => {
            query = value;
            events.push(`query:${value}`);
          },
          onConfirm: (idx: number) => events.push(`confirm:${idx}`),
        }),
    }),
  );
  const pal = h.find({ id: "pal", role: "palette" });
  assert.equal(pal.get("title"), "Commands");
  assert.deepEqual(pal.get("items"), items);
  h.assertText("Save File");
  h.focus("pal");
  h.type("sav");
  assert.deepEqual(events, ["query:s", "query:sa", "query:sav"]);
  h.press("Enter");
  assert.deepEqual(events.at(-1), "confirm:0");
});

// --- Terminal ------------------------------------------------------------------

test("Terminal renders its cells and onScroll fires on a real Scroll event", () => {
  const seen: number[] = [];
  const row = [{ text: "$", fg: { r: 255, g: 255, b: 255, a: 255 }, bg: { r: 0, g: 0, b: 0, a: 255 } }];
  const h = harness(
    new App(10, 4, {
      view: () => Terminal([row], { id: "term", onScroll: (delta: number) => seen.push(delta) }),
    }),
  );
  const term = h.find({ id: "term", role: "terminal" });
  assert.deepEqual(term.get("cells"), [row]);
  h.assertText("$");
  h.dispatch({ Terminal: ["term", { Scroll: { delta: 1 } }] });
  assert.deepEqual(seen, [1]);
});

// --- Chart -----------------------------------------------------------------

test("Chart renders its series/labels and onPointClick fires on a real DataPointClicked event", () => {
  const seen: [number, number][] = [];
  const h = harness(
    new App(40, 10, {
      view: () =>
        Chart("Bar", [{ label: "Query timing", data: [10, 20, 30] }], {
          id: "chart",
          xLabel: "Run",
          yLabel: "ms",
          onPointClick: (seriesIdx: number, dataIdx: number) => seen.push([seriesIdx, dataIdx]),
        }),
    }),
  );
  const chart = h.find({ id: "chart", role: "chart" });
  assert.equal(chart.get("kind"), "Bar");
  assert.deepEqual(chart.get("series"), [{ label: "Query timing", data: [10, 20, 30] }]);
  h.assertText("Run", "ms");
  h.dispatch({ Chart: ["chart", { DataPointClicked: { id: "chart", series_idx: 0, data_idx: 2 } }] });
  assert.deepEqual(seen, [[0, 2]]);
});

// --- DiffView --------------------------------------------------------------

test("DiffView renders its hunks and onScroll/onPaneFocus fire on real DiffView events", () => {
  const scrolls: number[] = [];
  const panes: string[] = [];
  const hunks = [{ left_start: 1, right_start: 1, rows: [{ kind: "Changed", left: "old", right: "new" }] }];
  const h = harness(
    new App(40, 8, {
      view: () =>
        DiffView("old", "new", hunks, {
          id: "diff",
          leftLabel: "before",
          rightLabel: "after",
          onScroll: (scrollOffset: number) => scrolls.push(scrollOffset),
          onPaneFocus: (pane: string) => panes.push(pane),
        }),
    }),
  );
  const diff = h.find({ id: "diff", role: "diff_view" });
  assert.deepEqual(diff.get("hunks"), hunks);
  h.assertText("before", "after", "old", "new");
  h.dispatch({ DiffView: ["diff", { Scrolled: { scroll_offset: 1 } }] });
  assert.deepEqual(scrolls, [1]);
  h.dispatch({ DiffView: ["diff", { PaneFocused: { pane: "Right" } }] });
  assert.deepEqual(panes, ["Right"]);
});

// --- Progress ----------------------------------------------------------------

test("Progress renders its value/label/cancellable fields, with no events of its own", () => {
  const h = harness(
    new App(20, 3, {
      view: () => Progress(0.5, { id: "prog", label: "Exporting...", cancellable: true }),
    }),
  );
  const prog = h.find({ id: "prog", role: "progress" });
  assert.equal(prog.get("value"), 0.5);
  assert.equal(prog.get("label"), "Exporting...");
  assert.equal(prog.get("cancellable"), true);
  h.assertText("Exporting...");
});

test("Progress omits value when indeterminate", () => {
  const h = harness(new App(20, 3, { view: () => Progress(null, { id: "prog" }) }));
  const prog = h.find({ id: "prog", role: "progress" });
  assert.equal(prog.get("value"), undefined);
});
