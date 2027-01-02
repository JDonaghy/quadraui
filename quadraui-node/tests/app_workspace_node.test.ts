// Black-box coverage for `Workspace`/`WorkspaceDoc` (the "workspace" wire
// kind, built on `quadraui::Workspace`): open two documents, activate one,
// close the active one, and confirm the app receives `onOpen`/`onActivate`/
// `onClose` with the payload `WorkspaceEvent` carries -- the neighbour
// becomes active because the host's `onClose` callback runs the closed
// event through `workspaceApply` (`quadraui::compose::Workspace::apply`),
// so the close-neighbour rule the module doc pins is the framework's own,
// not a copy held by the host (`Workspace` is a controlled-mode
// descriptor: the framework reports one event per click, the same as
// `TabBar`/`Tabs`, and never mutates `docs` itself). Mirrors
// `quadraui-py/tests/test_workspace_node.py` 1:1.
//
// Run with `npm run build:debug` (or `npm run build`) then `npm test`.
const { test } = require("node:test");
const assert = require("node:assert/strict");

const { App, Workspace, WorkspaceDoc } = require("@quadraui/node/app");
const { workspaceApply } = require("@quadraui/node");

interface Doc {
  id: string;
  label: string;
}

interface WorkspaceDescriptor {
  id: string;
  docs: Doc[];
  active: number | null;
}

/** A minimal host: keeps its `workspace` as the same wire descriptor
 * `Workspace`/`WorkspaceDoc` paint, and runs every `onClose` through
 * `workspaceApply` -- the library's own `Workspace::apply`/`close` -- so
 * the neighbour that becomes active is whatever the framework's own
 * close-neighbour rule picks, not a rule the host re-derives. */
class Host {
  workspace: WorkspaceDescriptor;
  opened: Array<[string, number]> = [];
  activated: Array<[string, number]> = [];
  closed: Array<[string, number]> = [];

  constructor(docs: Doc[], active: number | null) {
    this.workspace = { id: "panel:docs", docs, active };
  }

  view() {
    return Workspace(
      this.workspace.docs.map((d) => WorkspaceDoc({ id: d.id, label: d.label })),
      {
        id: this.workspace.id,
        activeIndex: this.workspace.active ?? undefined,
        onOpen: (id: string, index: number) => this.opened.push([id, index]),
        onActivate: (id: string, index: number) => this.activated.push([id, index]),
        onClose: (id: string, index: number) => {
          this.closed.push([id, index]);
          const [updated, followUp] = workspaceApply(this.workspace, { Closed: { id, index } });
          this.workspace = updated as WorkspaceDescriptor;
          for (const event of followUp as Array<Record<string, unknown>>) {
            if ("Activated" in event) {
              const activated = event.Activated as { id: string; index: number };
              this.activated.push([activated.id, activated.index]);
            }
          }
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

test("closing the active document reports onClose, and workspaceApply's own close rule activates its right-hand neighbour", () => {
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
    host.workspace.docs.map((d) => d.id),
    ["doc:b", "doc:c"],
  );
  // `doc:b` slid into the closed tab's index -- its right-hand neighbour --
  // becoming active, per `Workspace::close`'s own close-neighbour rule,
  // run through `workspaceApply` rather than re-derived by the host.
  assert.equal(host.workspace.active, 0);
  assert.equal(host.workspace.docs[host.workspace.active as number].id, "doc:b");
  assert.deepEqual(host.activated, [["doc:b", 0]]);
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
    host.workspace.docs.map((d) => d.id),
    ["doc:a"],
  );
  assert.equal(host.workspace.active, 0);
  assert.equal(host.workspace.docs[host.workspace.active as number].id, "doc:a");
  assert.deepEqual(host.activated, [["doc:a", 0]]);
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
