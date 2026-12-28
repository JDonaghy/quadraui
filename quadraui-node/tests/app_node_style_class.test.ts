// Black-box coverage for `LayoutOptions.style`/`LayoutOptions.class`
// (`js/app/nodes.ts`): every node constructor's shared options mixin
// now accepts the wire's own `"style"`/`"class"` sibling keys, carried
// through `sized()` into `Node.layout` and merged onto the built wire
// record the same way `size`/`min`/`max` already are.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test

const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Button, Column, Row, Text, Tree } = require("@quadraui/node/app");
const { harness } = require("@quadraui/node/testing");

test("Button's built wire record carries the style key", () => {
  const app = new App(10, 3, {
    view: () => Button("Go", { id: "btn", style: { accent_bg: "#e8e8e8" } }),
  });
  const wire = app._render() as Record<string, unknown>;
  assert.ok("button" in wire, "the button's own role key must still be present");
  assert.deepEqual(wire.style, { accent_bg: "#e8e8e8" });
});

test("Column's built wire record carries the class key", () => {
  const app = new App(10, 3, {
    view: () => Column([Text("x")], { class: "subtle" }),
  });
  const wire = app._render() as Record<string, unknown>;
  assert.ok("column" in wire, "the column's own role key must still be present");
  assert.equal(wire.class, "subtle");
});

test("Column's built wire record carries a class array", () => {
  const app = new App(10, 3, {
    view: () => Column([Text("x")], { class: ["subtle", "card"] }),
  });
  const wire = app._render() as Record<string, unknown>;
  assert.deepEqual(wire.class, ["subtle", "card"]);
});

test("Button given height (the insetLeaf path) still carries style/class on the outer wrapper", () => {
  // `Button`'s `height`/`valign`/`padding` wrap the leaf in a `Column` for
  // the slot (see `nodes.ts`'s own `insetLeaf`); `style`/`class` must
  // still reach the wire rather than get dropped on that wrapping path.
  const app = new App(10, 3, {
    view: () => Button("Go", { id: "btn", height: 16, style: { accent_bg: "#e8e8e8" }, class: "subtle" }),
  });
  const wire = app._render() as Record<string, unknown>;
  assert.ok("column" in wire, "height wraps the button leaf in an outer column");
  assert.deepEqual(wire.style, { accent_bg: "#e8e8e8" });
  assert.equal(wire.class, "subtle");
});

test("Tree keeps style as its own chrome and takes the override as styleOverride", () => {
  const chrome = { indent: 4, show_chevrons: true, chevron_expanded: "-", chevron_collapsed: "+" };
  const rows = [{ path: [0], indent: 0, text: { spans: [{ text: "root" }] }, is_expanded: false }];
  const build = (options: Record<string, unknown>) => {
    const app = new App(20, 3, { view: () => Tree(rows, { id: "t", style: chrome, ...options }) });
    return app._render() as Record<string, any>;
  };

  const plain = build({});
  assert.deepEqual(plain.tree.style, chrome);
  assert.ok(!("style" in plain), "a TreeStyle must not reach the node's style override key");

  const styled = build({ styleOverride: { fg: "#e8e8e8" }, class: "subtle" });
  assert.deepEqual(styled.tree.style, chrome);
  assert.deepEqual(styled.style, { fg: "#e8e8e8" });
  assert.equal(styled.class, "subtle");
});

test("render: a Button's inline style wins over the theme's own fill", () => {
  // A `Primary` variant fills with `Theme.accent_bg`
  // (`quadraui/src/primitives/button.rs`); an inline `style.accent_bg`
  // override on that same node repaints that fill.
  const h = harness(
    new App(40, 3, {
      view: () =>
        Row([
          Button("Plain", { id: "plain", variant: "Primary" }),
          Button("Styled", { id: "styled", variant: "Primary", style: { accent_bg: "#e8e8e8" } }),
        ]),
    }),
  );
  const [[px, py]] = h.locateAll("Plain");
  const [[sx, sy]] = h.locateAll("Styled");
  const defaultBg = h.qui.cellColors(Math.floor(px), Math.floor(py))[1];
  const styledBg = h.qui.cellColors(Math.floor(sx), Math.floor(sy))[1];
  assert.notDeepEqual(styledBg, defaultBg, "the styled button must not paint the theme's default accent fill");
  assert.deepEqual(styledBg, [232, 232, 232], '"#e8e8e8" as a TUI cell bg');
});

test("the harness still finds a node carrying a style/class override", () => {
  // Any sibling key `META_KEYS` doesn't list hides the whole node (and its
  // subtree) from `widgets()`/`find()`/`findAll()`. `style`/`class` must
  // stay listed there.
  const h = harness(
    new App(20, 3, {
      view: () => Button("Go", { id: "btn", style: { accent_bg: "#e8e8e8" }, class: "subtle" }),
    }),
  );
  const found = h.find({ id: "btn", role: "button" });
  assert.ok(found, "a style/class sibling key must not hide the button from find()");
});
