// Black-box coverage for `List` and `Tree`'s `window`/`onRowsRequested`
// option -- the same virtualised-collection protocol `Table`'s own
// `window` follows (`tests/app_table_node.test.ts`), wired through to the
// already-windowable `ListView`/`TreeView` the Rust side carries.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, List, Tree } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

function line(text: string) {
  return { spans: [{ text }] };
}

function listWidget(h: any) {
  return h.find({ id: "l", role: "list" });
}

function treeWidget(h: any) {
  return h.find({ id: "t", role: "tree" });
}

test("a windowed List asks for rows through onRowsRequested", () => {
  const total = 10_000;
  const state = { start: 0 };
  const requests: Array<[number, number]> = [];
  const view = () => {
    const items = [];
    for (let i = state.start; i < Math.min(total, state.start + 50); i++) items.push({ text: line(`r${i}`) });
    return List(items, {
      id: "l",
      window: { start: state.start, total },
      onRowsRequested: (start: number, count: number) => {
        requests.push([start, count]);
        state.start = start;
      },
    });
  };
  const h = harness(new App(24, 12, { view }));
  assert.deepEqual(listWidget(h).get("items_window"), { start: 0, total });
  h.press("Tab");
  h.press("End");
  h.step();
  assert.equal(requests.length, 1, JSON.stringify(requests));
  const [start, count] = requests[0];
  assert.ok(start + count >= total);
  assert.deepEqual(listWidget(h).get("items_window"), { start, total });
  h.assertText(`r${total - 1}`);
});

test("a List with no window omits items_window from the descriptor", () => {
  const h = harness(new App(24, 12, { view: () => List([{ text: line("a") }], { id: "l" }) }));
  assert.equal(listWidget(h).get("items_window") ?? undefined, undefined);
});

test("RowsRequested for a List with no onRowsRequested falls through to onEvent", () => {
  const unclaimed: unknown[] = [];
  const app = new App(24, 12, {
    view: () => List([{ text: line("a") }], { id: "l" }),
    onEvent: (event: unknown) => {
      unclaimed.push(event);
    },
  });
  const h = harness(app);
  const event = { RowsRequested: { id: "l", start: 5, count: 5 } };
  h.dispatch(event);
  assert.deepEqual(unclaimed, [event]);
});

test("a windowed Tree asks for rows through onRowsRequested", () => {
  const total = 10_000;
  const state = { start: 0 };
  const requests: Array<[number, number]> = [];
  const view = () => {
    const rows = [];
    for (let i = state.start; i < Math.min(total, state.start + 50); i++) {
      rows.push({ path: [i], indent: 0, icon: null, text: line(`r${i}`), badge: null, is_expanded: null });
    }
    return Tree(rows, {
      id: "t",
      window: { start: state.start, total },
      onRowsRequested: (start: number, count: number) => {
        requests.push([start, count]);
        state.start = start;
      },
    });
  };
  const h = harness(new App(24, 12, { view }));
  assert.deepEqual(treeWidget(h).get("items_window"), { start: 0, total });
  h.press("Tab");
  h.press("End");
  h.step();
  assert.equal(requests.length, 1, JSON.stringify(requests));
  const [start, count] = requests[0];
  assert.ok(start + count >= total);
  assert.deepEqual(treeWidget(h).get("items_window"), { start, total });
  h.assertText(`r${total - 1}`);
});

test("a Tree with no window omits items_window from the descriptor", () => {
  const row = { path: [0], indent: 0, icon: null, text: line("a"), badge: null, is_expanded: null };
  const h = harness(new App(24, 12, { view: () => Tree([row], { id: "t" }) }));
  assert.equal(treeWidget(h).get("items_window") ?? undefined, undefined);
});

test("RowsRequested for a Tree with no onRowsRequested falls through to onEvent", () => {
  const row = { path: [0], indent: 0, icon: null, text: line("a"), badge: null, is_expanded: null };
  const unclaimed: unknown[] = [];
  const app = new App(24, 12, {
    view: () => Tree([row], { id: "t" }),
    onEvent: (event: unknown) => {
      unclaimed.push(event);
    },
  });
  const h = harness(app);
  const event = { RowsRequested: { id: "t", start: 5, count: 5 } };
  h.dispatch(event);
  assert.deepEqual(unclaimed, [event]);
});
