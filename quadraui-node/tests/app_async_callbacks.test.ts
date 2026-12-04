// Unit tests for the three narrow async gaps `js/app/runtime.ts` closes on
// top of `../index.ts`'s existing background-work primitives (`run`,
// `armWakeNotify`/`disarmWakeNotify`, `QuiAppWaker`):
//
// - `App._invokeCallback` tracking an `async` on-node callback's (`onActivate`,
//   `onClick`, ...) returned promise instead of treating it like a plain
//   return value.
// - `App.drain(timeoutMs)`, the deterministic "wait for background work,
//   then check the screen" a headless test needs instead of a hand-rolled
//   retry loop around `step()`.
// - `progress(waker, cb)`, a coalescing, at-most-one-delivery-in-flight
//   reporter for a worker that posts many values in quick succession, and
//   that stopping the worker actually stops delivery.
//
// Mirrors `quadraui-py/tests/test_app_async_callbacks.py` 1:1.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Column, List, Text } = require("@quadraui/node/app");
const { progress } = require("@quadraui/node/app/runtime");

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

test("async onActivate renders its awaited result after drain", async () => {
  const state: { result: string | null } = { result: null };

  async function onActivate(_idx: number): Promise<void> {
    await sleep(5);
    state.result = "loaded";
  }

  function view() {
    return Column([
      List([{ text: { spans: [{ text: "a" }] } }], { id: "t:list", onActivate }),
      Text(state.result ?? "(pending)", { id: "t:result" }),
    ]);
  }

  const app = new App(20, 5, { view });
  app.pushEvent({ List: ["t:list", { ItemActivated: { idx: 0 } }] });
  assert.ok(app.screenContains("(pending)"));

  assert.equal(await app.drain(2000), true);
  assert.equal(state.result, "loaded");
  assert.ok(app.screenContains("loaded"));
});

test("async onActivate never runs without going through dispatch", async () => {
  const ran: number[] = [];

  async function onActivate(idx: number): Promise<void> {
    ran.push(idx);
  }

  function view() {
    return List([{ text: { spans: [{ text: "a" }] } }], { id: "t:list", onActivate });
  }

  const app = new App(20, 5, { view });
  app.pushEvent({ List: ["t:list", { ItemActivated: { idx: 0 } }] });
  assert.equal(await app.drain(2000), true);
  assert.deepEqual(ran, [0]);
});

test("drain times out and reports false for a callback that never settles", async () => {
  async function onActivate(_idx: number): Promise<void> {
    await new Promise(() => {
      /* never resolves */
    });
  }

  function view() {
    return List([{ text: { spans: [{ text: "a" }] } }], { id: "t:list", onActivate });
  }

  const app = new App(20, 5, { view });
  app.pushEvent({ List: ["t:list", { ItemActivated: { idx: 0 } }] });
  assert.equal(await app.drain(50), false);
});

test("progress coalesces a flood of values and ends on the final one", async () => {
  const delivered: number[] = [];

  function view() {
    return Text(delivered.length > 0 ? String(delivered[delivered.length - 1]) : "(none)", { id: "t:value" });
  }

  const app = new App(20, 5, { view });
  const report = progress(app.qui.waker(), (value: number) => {
    delivered.push(value);
  });

  for (let i = 0; i < 1000; i += 1) {
    report(i);
  }

  // Flushes whatever delivery the last `report()` call scheduled but the
  // event loop hadn't gotten to yet.
  await new Promise((resolve) => setImmediate(resolve));
  await new Promise((resolve) => setImmediate(resolve));
  app.step();

  assert.ok(delivered.length > 0 && delivered.length < 1000, `delivered.length was ${delivered.length}`);
  assert.equal(delivered[delivered.length - 1], 999);
  assert.ok(app.screenContains("999"));
});

test("stopping the worker stops further progress delivery", async () => {
  const delivered: number[] = [];

  function view() {
    return Text("", { id: "t:value" });
  }

  const app = new App(20, 5, { view });
  const report = progress(app.qui.waker(), (value: number) => {
    delivered.push(value);
  });

  let cancelled = false;
  const worker = (async () => {
    let i = 0;
    while (!cancelled) {
      report(i);
      i += 1;
      await new Promise((resolve) => setImmediate(resolve));
    }
  })();

  await sleep(10);
  cancelled = true;
  await worker;

  // Lets any single delivery the worker's last `report()` call before
  // stopping already scheduled actually run, so it isn't mistaken for
  // "delivery kept going after the worker stopped" below.
  await new Promise((resolve) => setImmediate(resolve));
  const countAtStop = delivered.length;

  await sleep(20);
  assert.equal(delivered.length, countAtStop);
});
