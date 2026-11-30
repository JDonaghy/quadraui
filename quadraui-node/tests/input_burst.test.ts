// Black-box coverage for a burst of key events arriving before the host
// ever gets a chance to call `step()`/`run()` again -- fast typing, a
// paste, or key repeat, all of which hand a real terminal's crossterm
// reader several decoded events from one non-blocking read. The live
// `TuiRunner`'s own `run_one` (`quadraui/src/tui/run.rs`) drains every
// `UiEvent` one `Backend::poll_events()` batch produced, in order, inside
// one `step`/`pump` call -- this suite proves `QuiApp.step()`/`run()`'s
// headless `pushEvent`/`pushKeyEvent` queue now behaves the same way,
// instead of draining only its oldest entry per call
// (`quadraui_binding_core::host::step_driver`) and stranding the rest
// until some later call happens to find the queue still non-empty -- or
// losing them outright if none ever does.
//
// Every other `pushEvent`/`pushKeyEvent` test in this package pairs one
// push with one `step()`/`run(1)` call, so none of them would have caught
// a regression here -- see this suite's own name for why it exists
// separately.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { QuiApp } = require("@quadraui/node");

/**
 * A single-field `form` whose rendered `TextInput` value is read straight
 * from `state.value` on every render -- the same "controlled" shape a real
 * app's own `view()` uses, so a key event's effect is only visible once it
 * has round-tripped through the handler and back into the next render,
 * exactly as it would for a real filter box.
 */
function textInputApp(state: { value: string }) {
  const app = new QuiApp(40, 20);
  app.setRender(() => ({
    form: {
      id: "settings",
      fields: [
        {
          id: "filter",
          label: { spans: [{ text: "Filter", fg: null, bg: null }] },
          kind: { TextInput: { value: state.value } },
        },
      ],
    },
  }));
  // `setRender` itself never repaints -- force the first render so the
  // hit map reflects the field, and focus it, before any key arrives.
  app.screen();
  app.setHandler((event: any) => {
    if (!event.Form) return;
    const [, formEvent] = event.Form;
    if (formEvent.TextInputChanged) {
      state.value = formEvent.TextInputChanged.value;
    }
  });
  app.pushEvent({ KeyPressed: { key: { Named: "Tab" }, modifiers: {}, repeat: false } });
  app.run(1);
  app.pushEvent({ KeyPressed: { key: { Named: "Tab" }, modifiers: {}, repeat: false } });
  app.run(1);
  return app;
}

test("three KeyPressed('z') queued ahead of a single step() all reach the focused TextInput, in order", () => {
  const state = { value: "" };
  const app = textInputApp(state);

  const received: string[] = [];
  app.setHandler((event: any) => {
    if (!event.Form) return;
    const [, formEvent] = event.Form;
    if (formEvent.TextInputChanged) {
      state.value = formEvent.TextInputChanged.value;
      received.push(formEvent.TextInputChanged.value);
    }
  });

  // Three key events queued ahead of one single step() call -- exactly
  // what a real terminal hands the live runner's own `poll_events()` in
  // one non-blocking read when three keystrokes arrive close together.
  app.pushEvent({ KeyPressed: { key: { Char: "z" }, modifiers: {}, repeat: false } });
  app.pushEvent({ KeyPressed: { key: { Char: "z" }, modifiers: {}, repeat: false } });
  app.pushEvent({ KeyPressed: { key: { Char: "z" }, modifiers: {}, repeat: false } });
  app.step();

  assert.deepEqual(
    received,
    ["z", "zz", "zzz"],
    `all three queued key events must reach the handler in order within one step() call, got ${JSON.stringify(received)}`,
  );
  assert.equal(state.value, "zzz");
});

test("a four-key burst (pi split across two pushes) delivers every key, not just the last", () => {
  const state = { value: "" };
  const app = textInputApp(state);

  app.pushEvent({ KeyPressed: { key: { Char: "p" }, modifiers: {}, repeat: false } });
  app.pushEvent({ KeyPressed: { key: { Char: "i" }, modifiers: {}, repeat: false } });
  app.step();

  assert.equal(
    state.value,
    "pi",
    "the first key in a queued burst must not be dropped once a second follows it in the same step() call",
  );
});

test("four queued Backspace events delete four characters, not one", () => {
  const state = { value: "abcd" };
  const app = textInputApp(state);

  for (let i = 0; i < 4; i += 1) {
    app.pushEvent({ KeyPressed: { key: { Named: "Backspace" }, modifiers: {}, repeat: false } });
  }
  app.step();

  assert.equal(
    state.value,
    "",
    `all four queued Backspace events must apply within the one step() call that drains them, left: ${JSON.stringify(state.value)}`,
  );
});

test("run(1) with several queued events still drains every one of them, same as step()", () => {
  const state = { value: "" };
  const app = textInputApp(state);

  app.pushEvent({ KeyPressed: { key: { Char: "h" }, modifiers: {}, repeat: false } });
  app.pushEvent({ KeyPressed: { key: { Char: "i" }, modifiers: {}, repeat: false } });
  app.run(1);

  assert.equal(state.value, "hi");
});
