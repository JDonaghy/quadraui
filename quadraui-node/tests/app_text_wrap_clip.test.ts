// A wrapped `Text` in a `Column` paints only inside its own rect: the
// wrapped overflow never lands on the widget below it (here the shell's
// status bar). The Node counterpart of the TUI clip in `TextDisplay`'s painter.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { Column, ShellApp, Text } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const WHITE = { r: 255, g: 255, b: 255, a: 255 };
const BLACK = { r: 0, g: 0, b: 0, a: 255 };
const BAR = " STATUSBAR_ROW_0123456789ABCDEFGHIJ ";
const LONG = "undefined: not implemented yet and then some more words to wrap around the pane";

function shell(view: () => unknown) {
  return new ShellApp(40, 6, {
    view,
    shell: {
      config: { title: "t", has_title_bar: false, has_status_bar: true, panels: [{ id: "p:a", icon: "A", tooltip: "A", title: "A" }] },
      statusBarView: () => ({ id: "sb", status_bar: { id: "sb", left_segments: [{ text: BAR, fg: WHITE, bg: BLACK }], right_segments: [] } }),
    },
  });
}

function lines(app: any): string[] {
  const all: string[] = harness(app).screenLines();
  return all.at(-1) === "" ? all.slice(0, -1) : all;
}

test("wrapped Text in a Column does not paint over the status bar", () => {
  const screen = lines(shell(() => Column([Text(LONG)])));
  const last = screen.at(-1) ?? "";
  assert.ok(last.includes("STATUSBAR_ROW_0123456789ABCDEFGHIJ"), `status bar row intact, got ${JSON.stringify(screen)}`);
  assert.ok(screen[0].includes("undefined:"), `first wrapped row still painted, got ${JSON.stringify(screen)}`);
  assert.ok(!last.includes("↳"), `no wrapped row on the status bar, got ${JSON.stringify(last)}`);
});

test("wrapped Text as the view root does not paint over the status bar", () => {
  const screen = lines(shell(() => Text(LONG)));
  const last = screen.at(-1) ?? "";
  assert.ok(last.includes("STATUSBAR_ROW_0123456789ABCDEFGHIJ"), `status bar row intact, got ${JSON.stringify(screen)}`);
});
