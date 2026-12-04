// Black-box coverage for the `Breadcrumbs` app-layer node, the Node twin of
// `quadraui-py/tests/test_app_breadcrumbs_node.py`: the wire shape it
// builds, and clicking a crumb/the bar's own empty space firing
// `onClick`/`onEditRequest` through the real `event -> handle -> render`
// path.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Breadcrumbs } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

const CRUMBS = [{ text: "Users" }, { text: "jane" }, { text: "projects" }];

/**
 * A harness over an `App` whose whole view is one `Breadcrumbs` node, 40
 * cells wide -- wide enough that `CRUMBS` never collapses and the bar has
 * trailing empty space past the last crumb.
 */
function ui(options: Record<string, unknown> = {}, crumbs = CRUMBS) {
  return harness(new App(40, 5, { view: () => Breadcrumbs(crumbs, { id: "path", ...options }) }));
}

function bar(h: any) {
  return h.find({ id: "path", role: "breadcrumbs" });
}

test("every field reaches the descriptor", () => {
  const h = ui({ overflow: "Middle", separator: "/", hasFocus: true, focusedIndex: 1 });
  const b = bar(h);
  assert.deepEqual(b.get("crumbs"), CRUMBS);
  assert.equal(b.get("overflow"), "Middle");
  assert.equal(b.get("separator"), "/");
  assert.equal(b.get("has_focus"), true);
  assert.equal(b.get("focused_index"), 1);
});

test("omits optional fields when unset", () => {
  const h = ui();
  const b = bar(h);
  assert.equal(b.get("overflow"), undefined);
  assert.equal(b.get("separator"), undefined);
  assert.equal(b.get("has_focus"), undefined);
  assert.equal(b.get("focused_index"), undefined);
});

test("renders every crumb", () => {
  const h = ui();
  h.assertText("Users", "jane", "projects");
});

test("clicking a crumb fires onClick with its index", () => {
  const seen: number[] = [];
  const h = ui({ onClick: (idx: number) => seen.push(idx) });
  h.clickText("jane");
  assert.deepEqual(seen, [1]);
});

test("clicking empty bar space fires onEditRequest", () => {
  let calls = 0;
  const h = ui({ onEditRequest: () => calls++ });
  // The three short crumbs leave plenty of empty bar space before column
  // 39 on a 40-cell-wide view.
  h.clickAt(39, 0);
  assert.equal(calls, 1);
});

test("right click on a crumb fires onCrumbMenu", () => {
  const seen: Array<[number, unknown]> = [];
  const h = ui({ onCrumbMenu: (idx: number, position: unknown) => seen.push([idx, position]) });
  const [[x, y]] = h.locateAll("jane");
  const position = { x, y };
  h.dispatch({ MouseDown: { button: "Right", position, modifiers: {} } });
  assert.deepEqual(seen.map(([idx]) => idx), [1]);
  assert.ok("x" in (seen[0][1] as object) && "y" in (seen[0][1] as object));
});
