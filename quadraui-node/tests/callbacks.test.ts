// Black-box coverage for the callback bridge (`setHandler`/`setTickHandler`/
// `setRender`), the re-entrancy guard, and the `actions()` deferred-action
// queue -- ports the shape of `quadraui-py/src/lib.rs`'s
// `reaction_from_return_treats_only_explicit_false_as_exit`, its
// `native_app_logic_window_close_handler_*` cases, and
// `handler_queues_show_message_dialog_via_actions_handle_without_reentrant_borrow`:
// a handler calling back into `QuiApp` mid-dispatch must raise, not corrupt
// state. `tests/reentrant_call_guard.test.ts` covers the tagged
// `ReentrantCallError` message `js/index.ts`'s `wrapNativeErrors` raises
// for each restricted method instead of napi-rs's own generic rejection;
// `setRender` has no `actions()` counterpart, so the reentrant call below
// still surfaces that generic rejection unchanged.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { DecodeFailedError, InvalidDescriptorError, QuiApp } = require("@quadraui/node");

/** A bespoke layout validation failure: `DecodeFailedError`, still an `InvalidDescriptorError`. */
function isDecodeFailed(err: unknown): boolean {
  return err instanceof DecodeFailedError && err instanceof InvalidDescriptorError;
}

test("setHandler is called with the converted event payload", () => {
  const app = new QuiApp(10, 5);
  const received: unknown[] = [];
  app.setHandler((event: unknown) => {
    received.push(event);
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();
  assert.equal(received.length, 1);
});

test("a handler returning only an explicit false exits; true/undefined/non-boolean keep running", () => {
  const app = new QuiApp(10, 5);
  let nextReturn: unknown = undefined;
  app.setHandler(() => nextReturn);

  nextReturn = true;
  app.pushKeyEvent("a".codePointAt(0));
  assert.equal(app.step(), true, "an explicit true must keep running");

  nextReturn = undefined;
  app.pushKeyEvent("a".codePointAt(0));
  assert.equal(app.step(), true, "no explicit return must keep running");

  nextReturn = 0;
  app.pushKeyEvent("a".codePointAt(0));
  assert.equal(app.step(), true, "a falsy non-boolean must keep running");

  nextReturn = false;
  app.pushKeyEvent("a".codePointAt(0));
  assert.equal(app.step(), false, "only an explicit false must request exit");
});

test("WindowClose with no handler registered keeps running, same as any other unhandled event", () => {
  const app = new QuiApp(10, 5);
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true);
});

test("WindowClose: a handler returning true vetoes the close and stays open", () => {
  const app = new QuiApp(10, 5);
  app.setHandler(() => true);
  app.pushEvent("WindowClose");
  assert.equal(app.step(), true);
});

test("WindowClose: a handler returning false confirms the close and exits", () => {
  const app = new QuiApp(10, 5);
  app.setHandler(() => false);
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});

test("WindowClose: a handler with no explicit opinion (no return) confirms the close by default", () => {
  const app = new QuiApp(10, 5);
  app.setHandler(() => {
    /* no return */
  });
  app.pushEvent("WindowClose");
  assert.equal(app.step(), false);
});

test("setTickHandler is invoked whenever a step has no event queued", () => {
  const app = new QuiApp(10, 5);
  let ticks = 0;
  app.setTickHandler(() => {
    ticks += 1;
  });
  app.step();
  app.step();
  assert.equal(ticks, 2);
});

test("a tick handler returning false exits without raising", () => {
  const app = new QuiApp(10, 5);
  app.setTickHandler(() => false);
  assert.equal(app.step(), false);
});

test("setRender supplies the layout for every frame", () => {
  const app = new QuiApp(40, 5);
  app.setRender(() => ({
    button: { id: "demo:ok", label: "From render" },
  }));
  assert.ok(app.screenContains("From render"));
});

test("setRender honours a row's padding/gap spacing keys", () => {
  // `"padding"`/`"gap"` are siblings of the `"row"` key in the same node
  // dict. The value is a surface-native-pixel measurement, exactly like
  // `Style.padding` -- on a cell-grid backend (TUI) it converts into whole
  // cells via `ceil(px / nominal_cell_px)` (an 8px-wide, 16px-tall nominal
  // cell), not read as that many cells outright. `padding: 12` therefore
  // insets the leaf by `ceil(12 / 8) == 2` columns and `ceil(12 / 16) ==
  // 1` row from the top-left corner.
  const app = new QuiApp(20, 6);
  app.setRender(() => ({
    row: [{ id: "left", text_display: { id: "text:left", lines: [{ spans: [{ text: "L", fg: null, bg: null }] }] } }],
    padding: 12,
  }));
  const lines = app.screen().split("\n");
  assert.equal(lines[0].trim(), "", "the row above the padding inset stays blank");
  assert.equal(lines[1].slice(0, 2), "  ", "padding columns stay blank");
  assert.equal(lines[1].trim(), "L");
});

test("setRender rejects a gap key on a sidebar_panel node", () => {
  // `"gap"` has no meaning on a `"sidebar_panel"` node -- there's no second
  // sibling to space it from -- so it's a decode error.
  const app = new QuiApp(10, 5);
  app.setRender(() => ({
    sidebar_panel: {
      id: "sidebar:1",
      content: { id: "text:body", text_display: { id: "text:body", lines: [] } },
    },
    gap: 8,
  }));
  assert.throws(() => app.screen(), isDecodeFailed);
});

test("setRender rejects a gap key on a tabs node", () => {
  // `"gap"` has no meaning on a `"tabs"` node either.
  const app = new QuiApp(10, 8);
  app.setRender(() => ({
    tabs: { id: "tabbar:1", tabs: [] },
    gap: 8,
  }));
  assert.throws(() => app.screen(), isDecodeFailed);
});

test("setRender accepts an optional focused_index on a tabs node", () => {
  // "focused_index" marks a tab keyboard-focused (reverse video on
  // TUI; see `tui::tab_bar`'s own test for the pixel-level treatment).
  // Passing it must not raise and must not change which tab's content is
  // shown -- that's still "selected"'s job.
  const app = new QuiApp(10, 8);
  app.setRender(() => ({
    tabs: {
      id: "tabbar:1",
      selected: 0,
      focused_index: 1,
      tabs: [
        {
          id: "one",
          title: "One",
          content: {
            id: "text:one",
            text_display: {
              id: "text:one",
              lines: [{ spans: [{ text: "O", fg: null, bg: null }] }],
            },
          },
        },
        {
          id: "two",
          title: "Two",
          content: {
            id: "text:two",
            text_display: {
              id: "text:two",
              lines: [{ spans: [{ text: "T", fg: null, bg: null }] }],
            },
          },
        },
      ],
    },
  }));
  const lines = app.screen().split("\n");
  assert.match(lines[0], /One/);
  assert.match(lines[0], /Two/);
  // Excludes the strip row (`lines[0]`) — `"One"`'s own `O` would
  // trivially satisfy a screen-wide `/O/`, without proving the content
  // pane (tab 0's selected text, not tab 1's keyboard-focused one) ever
  // rendered. The Python twin
  // (`test_tabs_accepts_an_optional_focused_index`) asserts the same way.
  assert.match(lines.slice(1).join("\n"), /O/);
});

test("setRender rejects an out-of-range focused_index on a tabs node", () => {
  // Same out-of-range convention "selected" already uses.
  const app = new QuiApp(10, 8);
  app.setRender(() => ({
    tabs: {
      id: "tabbar:1",
      focused_index: 5,
      tabs: [
        {
          id: "one",
          title: "One",
          content: {
            id: "text:one",
            text_display: {
              id: "text:one",
              lines: [{ spans: [{ text: "O", fg: null, bg: null }] }],
            },
          },
        },
      ],
    },
  }));
  assert.throws(() => app.screen(), isDecodeFailed);
});

test("setRender honours a split's padding/margin/gap spacing keys", () => {
  // A `"split"` node's `"padding"`/`"margin"`/`"gap"` keys are siblings of
  // the `"split"` key -- `"gap"` is the one spacing key with a real
  // meaning here: extra blank space carved out between the divider and
  // the second pane, subtracted from the available width before
  // `first_min`/`second_min` are evaluated. `padding: 8` insets by one
  // column/row each (`ceil(8/8) == 1`, `ceil(8/16) == 1`); `gap: 16` then
  // inserts `ceil(16/8) == 2` blank columns after the 1-column divider.
  const app = new QuiApp(20, 4);
  app.setRender(() => ({
    split: {
      id: "split:1",
      orientation: "horizontal",
      ratio: 0.5,
      first: { id: "text:left", text_display: { id: "text:left", lines: [{ spans: [{ text: "L", fg: null, bg: null }] }] } },
      second: { id: "text:right", text_display: { id: "text:right", lines: [{ spans: [{ text: "R", fg: null, bg: null }] }] } },
    },
    padding: 8,
    gap: 16,
  }));
  const lines = app.screen().split("\n");
  assert.equal(lines[0].trim(), "", "no padding row stays blank");
  const contentLine = lines[1];
  assert.equal(contentLine[1], "L", "first pane starts right after the padding column");
  const dividerCol = contentLine.indexOf("│");
  const rightCol = contentLine.indexOf("R");
  assert.equal(
    rightCol - dividerCol,
    1 + 2,
    "second pane starts 1 divider column plus the 2-column gap past the divider",
  );
});

test("setRender honours first_min as a portable minimum pane size", () => {
  // `first_min`/`second_min` are in the same portable surface-native-pixel
  // unit `"padding"`/`"margin"`/`"gap"` use, not a backend-native one.
  // `80` quantises to `ceil(80 / 8) == 10` TUI columns.
  const divider = (firstMin: number) => {
    const app = new QuiApp(40, 10);
    app.setRender(() => ({
      split: {
        id: "split:1",
        orientation: "horizontal",
        ratio: 0.02,
        first_min: firstMin,
        first: { id: "text:left", text_display: { id: "text:left", lines: [{ spans: [{ text: "L", fg: null, bg: null }] }] } },
        second: { id: "text:right", text_display: { id: "text:right", lines: [{ spans: [{ text: "R", fg: null, bg: null }] }] } },
      },
    }));
    return app.screen().split("\n")[0].indexOf("│");
  };
  assert.ok(divider(0) < 5);
  assert.ok(divider(80) >= 10);
});

test("setRender: a row child's size/min/max keys build a sidebar(fixed) + content(weight) + inspector(percent) layout", () => {
  // The acceptance scenario: a sidebar (`"Fixed"`), a content pane
  // (`"Weight"`), and an inspector (`"Percent"`) sharing one row. `size`
  // is a sibling of whatever key names a child's own node kind -- here
  // that's the leaf dict's own `"id"`/`"text_display"` pair. `Fixed(80)`
  // quantises to `ceil(80 / 8) == 10` TUI columns; `Percent(0.2)` of the
  // 40-column screen is 8 columns; the only `Weight` child absorbs the
  // entire 22-column remainder.
  const app = new QuiApp(40, 1);
  const leaf = (id: string, text: string) => ({
    id,
    text_display: { id, lines: [{ spans: [{ text, fg: null, bg: null }] }] },
  });
  app.setRender(() => ({
    row: [
      { ...leaf("text:sidebar", "S"), size: { Fixed: 80 } },
      { ...leaf("text:content", "C"), size: { Weight: 1.0 } },
      { ...leaf("text:inspector", "I"), size: { Percent: 0.2 } },
    ],
  }));
  const line = app.screen().split("\n")[0];
  assert.equal(line.indexOf("S"), 0);
  assert.equal(line.indexOf("C"), 10);
  assert.equal(line.indexOf("I"), 32);
});

test("setRender: a row's justify/align keys are siblings of the row key", () => {
  // Two 80px (10-column) `Fixed` children in a 40-column row leave 20
  // columns of leftover; `"justify": "space_between"` puts all of it
  // between them rather than after the last one (the `"start"` default).
  const app = new QuiApp(40, 1);
  const leaf = (id: string, text: string) => ({
    id,
    text_display: { id, lines: [{ spans: [{ text, fg: null, bg: null }] }] },
  });
  app.setRender(() => ({
    row: [
      { ...leaf("text:left", "L"), size: { Fixed: 80 } },
      { ...leaf("text:right", "R"), size: { Fixed: 80 } },
    ],
    justify: "space_between",
  }));
  const line = app.screen().split("\n")[0];
  assert.equal(line.indexOf("L"), 0);
  assert.equal(line.indexOf("R"), 30);
});

test("setRender rejects an unknown justify value", () => {
  const app = new QuiApp(20, 3);
  app.setRender(() => ({
    row: [{ id: "a", text_display: { id: "a", lines: [] } }],
    justify: "spread",
  }));
  assert.throws(() => app.screen(), /UnknownVariantError/);
});

test("a handler calling back into QuiApp (e.g. setRender) mid-dispatch raises instead of corrupting state", () => {
  const app = new QuiApp(20, 5);
  let reentrantCallThrew = false;
  app.setHandler(() => {
    try {
      app.setRender(() => ({ button: { id: "demo:ok", label: "OK" } }));
    } catch {
      reentrantCallThrew = true;
    }
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();
  assert.ok(reentrantCallThrew, "a reentrant call into QuiApp must raise, not succeed");
  assert.ok(!app.screenContains("OK"), "the reentrant setRender call must not have applied");
});

test("actions().showOverlay queues a dialog a handler cannot open directly mid-dispatch", () => {
  const app = new QuiApp(40, 20);
  const actions = app.actions();
  app.setHandler(() => {
    actions.showOverlay(
      "message_dialog",
      { title: "Title", body: "Body", buttons: [{ id: "ok", label: "OK" }] },
      null,
    );
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();
  assert.ok(app.screenContains("Title"), "the deferred dialog must be painted once step applies the queue");
});

// `anchor`'s own `{rect, preferred, margin}` shape for a content-bearing
// `showOverlay("popover"/"layout_dialog", ...)` chrome -- mirrors
// `quadraui-py`'s own `_anchor` test helper.
function anchor(x: number, y: number, width = 1.0, height = 1.0, preferred = "Bottom") {
  return { rect: { x, y, width, height }, preferred, margin: 0.0 };
}

test("actions().showOverlay/dismissOverlay open and close every kind from a handler", () => {
  const app = new QuiApp(60, 30);
  const actions = app.actions();

  const cases: Array<[string, unknown, unknown, string | null]> = [
    [
      "context_menu",
      { items: [{ id: "a", label: { spans: [{ text: "A", fg: null, bg: null }] } }] },
      { x: 2.0, y: 2.0 },
      "A",
    ],
    [
      "message_dialog",
      { title: "Confirm", body: "Really?", buttons: [{ id: "ok", label: "OK" }] },
      null,
      "Confirm",
    ],
    ["toast", { id: "toast:1", title: "Saved", body: "" }, null, "Saved"],
    ["tooltip", { id: "tip:1", text: "Hint" }, { x: 0.0, y: 2.0, width: 10.0, height: 1.0 }, "Hint"],
    [
      "completions",
      {
        id: "comp:1",
        selected_idx: 0,
        items: [{ label: { spans: [{ text: "X", fg: null, bg: null }] } }],
      },
      { x: 0.0, y: 2.0 },
      "X",
    ],
    ["float", { id: "float:1", anchor: anchor(2.0, 2.0) }, { width: 10.0, height: 3.0 }, "┌"],
    [
      "rich_text_popup",
      {
        id: "rtp:1",
        lines: [{ spans: [{ text: "Rich", fg: null, bg: null }] }],
        line_text: ["Rich"],
        max_visible_rows: 3,
      },
      { x: 0.0, y: 2.0 },
      "Rich",
    ],
    [
      "popover",
      {
        float: { id: "popover:1", anchor: anchor(1.0, 2.0) },
        content: { id: "p-btn", button: { id: "p-btn", label: "PopBtn" } },
      },
      { width: 24.0, height: 8.0 },
      "PopBtn",
    ],
    [
      "layout_dialog",
      {
        dialog: { id: "dialog:1", title: "Prefs" },
        content: { id: "d-btn", button: { id: "d-btn", label: "DlgBtn" } },
      },
      { width: 40.0, height: 6.0 },
      "Prefs",
    ],
  ];

  for (const [kind, descriptor, overlayAnchor, needle] of cases) {
    // Queued from `setTickHandler` rather than `setHandler` +
    // `pushKeyEvent`: `"layout_dialog"`/`"popover"` seed keyboard focus
    // onto their own content and swallow an unmapped key before it ever
    // reaches a registered `UiEvent` handler -- an idle tick carries no
    // event at all, so it always runs regardless of what currently holds
    // focus (mirrors `quadraui-py`'s own version of this test).
    let queuedId = "";
    app.setTickHandler(() => {
      queuedId = actions.showOverlay(kind, descriptor, overlayAnchor as any);
    });
    app.step();

    if (needle !== null) {
      assert.ok(app.screenContains(needle), `${kind} overlay did not paint ${JSON.stringify(needle)}`);
    }

    // `dismissOverlay`'s own vocabulary: `kind` itself is the recognized
    // sentinel for every kind but `"toast"` (whose sentinel is the
    // toast's own returned id).
    const dismissId = kind === "toast" ? queuedId : kind;
    app.setTickHandler(() => {
      actions.dismissOverlay(dismissId);
    });
    app.step();

    if (needle !== null) {
      assert.ok(
        !app.screenContains(needle),
        `${kind} overlay still painted ${JSON.stringify(needle)} after dismissOverlay`,
      );
    }
  }
});

test("actions().setFocus moves real backend focus from inside a handler, live-session-safe", () => {
  // `pushEvent` itself raises `LiveRunnerActiveError` once `startTui`/
  // `startNative` is live, so `actions().setFocus` is the only way
  // application code reaches the same keyboard-focus move during a live
  // session -- see `quadraui-node/src/lib.rs`'s `QuiAppActions::set_focus`.
  // This test exercises the headless queue/apply path `startTui`/
  // `startNative` share; the live session itself is `tests/live_runner*`'s
  // own territory.
  const app = new QuiApp(30, 6);
  app.setRender(() => ({
    column: [
      { id: "btn:a", button: { id: "btn:a", label: "A" } },
      { id: "btn:b", button: { id: "btn:b", label: "B" } },
    ],
  }));
  // Force the first paint so both buttons are already tab stops before
  // `setFocus` below -- same reason `layout_containers.test.ts`'s own
  // scrollbar tests force one.
  app.screen();
  const actions = app.actions();
  const received: unknown[] = [];
  app.setHandler((event: unknown) => {
    received.push(event);
    const keyPressed = (event as Record<string, unknown> | null)?.KeyPressed as
      | { key?: { Char?: string } }
      | undefined;
    if (keyPressed?.key?.Char === "m") {
      actions.setFocus("btn:b");
    }
  });

  // Nothing is focused yet, so this raw `KeyPressed` reaches the handler
  // unclaimed -- exactly the "application code decides to move focus in
  // response to an event" shape `setFocus` exists for.
  app.pushKeyEvent("m".codePointAt(0)!);
  app.run(1);

  received.length = 0;
  app.pushEvent({ KeyPressed: { key: { Named: "Enter" }, modifiers: {}, repeat: false } });
  app.run(1);

  const activations = (received as any[])
    .filter((event) => typeof event === "object" && event !== null && "ButtonActivated" in event)
    .map((event) => (event as any).ButtonActivated);
  assert.ok(activations.length > 0, `Enter must activate the newly focused button: ${JSON.stringify(received)}`);
  assert.equal(activations[0].widget, "btn:b", JSON.stringify(received));
});

test("actions() raises if called re-entrantly from inside a handler", () => {
  const app = new QuiApp(10, 5);
  let threw = false;
  app.setHandler(() => {
    try {
      app.actions();
    } catch {
      threw = true;
    }
  });
  app.pushKeyEvent("a".codePointAt(0));
  app.step();
  assert.ok(threw, "calling actions() mid-dispatch must raise");
});
