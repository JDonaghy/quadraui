// Black-box coverage for `Workspace`/`WorkspaceDoc` (the "workspace" wire
// kind, built on `quadraui::Workspace`): open two documents, activate one,
// close the active one, and confirm the app receives `onOpen`/`onActivate`/
// `onClose` with the payload `WorkspaceEvent` carries -- the neighbour
// becomes active because the app's own `onClose` callback applies the same
// close-neighbour rule `quadraui::compose::workspace`'s module doc pins
// (`Workspace` is a controlled-mode descriptor: the framework reports one
// event per click, the same as `TabBar`/`Tabs`, and never mutates `docs`
// itself). Mirrors `quadraui-py/tests/test_workspace_node.py` 1:1.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Workspace, WorkspaceDoc } = require("@quadraui/node/app");

interface Doc {
  id: string;
  label: string;
}

/** A minimal host: owns `docs`/`active` the way a real app would, and
 * applies `quadraui::Workspace::close`'s own right-neighbour-then-left
 * rule from its `onClose` callback -- the policy this binding doesn't
 * apply on the caller's behalf (see the module doc above). */
class Host {
  docs: Doc[];
  active: number | null;
  opened: Array<[string, number]> = [];
  activated: Array<[string, number]> = [];
  closed: Array<[string, number]> = [];

  constructor(docs: Doc[], active: number | null) {
    this.docs = docs;
    this.active = active;
  }

  closeNeighbourRule(index: number): void {
    const wasActive = this.active === index;
    this.docs.splice(index, 1);
    if (this.docs.length === 0) {
      this.active = null;
    } else if (wasActive) {
      this.active = Math.min(index, this.docs.length - 1);
    } else if (this.active !== null && this.active > index) {
      this.active -= 1;
    }
  }

  view() {
    return Workspace(
      this.docs.map((d) => WorkspaceDoc({ id: d.id, label: d.label })),
      {
        id: "panel:docs",
        activeIndex: this.active ?? undefined,
        onOpen: (id: string, index: number) => this.opened.push([id, index]),
        onActivate: (id: string, index: number) => this.activated.push([id, index]),
        onClose: (id: string, index: number) => {
          this.closed.push([id, index]);
          this.closeNeighbourRule(index);
        },
      },
    );
  }
}

test("opening two documents then activating the first dispatches onOpen/onActivate with their ids and indices", () => {
  const host = new Host(
    [
      { id: "doc:a", label: "alpha.rs" },
      { id: "doc:b", label: "beta.rs" },
    ],
    1,
  );
  const app = new App(20, 5, { view: () => host.view() });
  app.step();

  app.pushEvent({ Workspace: ["panel:docs", { Opened: { id: "doc:a", index: 0 } }] });
  app.step();
  assert.deepEqual(host.opened, [["doc:a", 0]]);

  app.pushEvent({ Workspace: ["panel:docs", { Activated: { id: "doc:a", index: 0 } }] });
  app.step();
  assert.deepEqual(host.activated, [["doc:a", 0]]);
});

test("closing the active document reports onClose, and the host's own close-neighbour rule activates its right-hand neighbour", () => {
  const host = new Host(
    [
      { id: "doc:a", label: "alpha.rs" },
      { id: "doc:b", label: "beta.rs" },
      { id: "doc:c", label: "gamma.rs" },
    ],
    0,
  );
  const app = new App(20, 5, { view: () => host.view() });
  app.step();

  // A close-glyph click on the active tab (index 0) reports exactly one
  // `WorkspaceEvent::Closed` -- the wire shape a real click on the painted
  // strip produces through `Workspace`'s own `Interactive::handle`.
  app.pushEvent({ Workspace: ["panel:docs", { Closed: { id: "doc:a", index: 0 } }] });
  app.step();

  assert.deepEqual(host.closed, [["doc:a", 0]]);
  assert.deepEqual(
    host.docs.map((d) => d.id),
    ["doc:b", "doc:c"],
  );
  // `doc:b` slid into the closed tab's index -- its right-hand neighbour --
  // becoming active, per the module doc's close-neighbour rule.
  assert.equal(host.active, 0);
  assert.equal(host.docs[host.active as number].id, "doc:b");
});

test("closing the last (rightmost) active document activates its left-hand neighbour instead", () => {
  const host = new Host(
    [
      { id: "doc:a", label: "alpha.rs" },
      { id: "doc:b", label: "beta.rs" },
    ],
    1,
  );
  const app = new App(20, 5, { view: () => host.view() });
  app.step();

  app.pushEvent({ Workspace: ["panel:docs", { Closed: { id: "doc:b", index: 1 } }] });
  app.step();

  assert.deepEqual(host.closed, [["doc:b", 1]]);
  assert.deepEqual(
    host.docs.map((d) => d.id),
    ["doc:a"],
  );
  assert.equal(host.active, 0);
  assert.equal(host.docs[host.active as number].id, "doc:a");
});

test("reorder and promote events reach onReorder/onPromote with the fields WorkspaceEvent carries", () => {
  const reordered: unknown[][] = [];
  const promoted: unknown[] = [];

  const app = new App(20, 5, {
    view: () =>
      Workspace([WorkspaceDoc({ id: "doc:a", label: "alpha.rs" })], {
        id: "panel:docs",
        onReorder: (id: string, fromIndex: number, toIndex: number) => reordered.push([id, fromIndex, toIndex]),
        onPromote: (id: string) => promoted.push(id),
      }),
  });
  app.step();

  app.pushEvent({ Workspace: ["panel:docs", { Reordered: { id: "doc:a", from: 1, to: 0 } }] });
  app.step();
  assert.deepEqual(reordered, [["doc:a", 1, 0]]);

  app.pushEvent({ Workspace: ["panel:docs", { Promoted: { id: "doc:a" } }] });
  app.step();
  assert.deepEqual(promoted, ["doc:a"]);
});
