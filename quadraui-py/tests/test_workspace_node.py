"""Black-box coverage for `Workspace`/`WorkspaceDoc` (the "workspace" wire
kind, built on `quadraui::Workspace`): open two documents, activate one,
close the active one, and confirm the app receives `on_open`/`on_activate`/
`on_close` with the payload `WorkspaceEvent` carries -- the neighbour
becomes active because the host's `on_close` callback runs the closed
event through `workspace_apply` (`quadraui::compose::Workspace::apply`),
so the close-neighbour rule the module doc pins is the framework's own,
not a copy held by the host (`Workspace` is a controlled-mode descriptor:
the framework reports one event per click, the same as `TabBar`/`Tabs`,
and never mutates `docs` itself). Mirrors
`quadraui-node/tests/app_workspace_node.test.ts` 1:1.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_workspace_node.py
"""

from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional, Tuple

from quadraui import workspace_apply
from quadraui.app import App, Workspace, WorkspaceDoc


@dataclass
class Doc:
    id: str
    label: str


@dataclass
class Host:
    """A minimal host: keeps its `workspace` as the same wire descriptor
    `Workspace`/`WorkspaceDoc` paint, and runs every `on_close` through
    `workspace_apply` -- the library's own `Workspace::apply`/`close` --
    so the neighbour that becomes active is whatever the framework's own
    close-neighbour rule picks, not a rule the host re-derives."""

    workspace: Dict[str, Any]
    opened: List[Tuple[str, int]] = field(default_factory=list)
    activated: List[Tuple[str, int]] = field(default_factory=list)
    closed: List[Tuple[str, int]] = field(default_factory=list)

    @classmethod
    def create(cls, docs: List[Doc], active: Optional[int]) -> "Host":
        workspace = {
            "id": "panel:docs",
            "docs": [{"id": d.id, "label": d.label} for d in docs],
            "active": active,
        }
        return cls(workspace=workspace)

    def view(self):
        return Workspace(
            [WorkspaceDoc(d["id"], d["label"]) for d in self.workspace["docs"]],
            id=self.workspace["id"],
            active_index=self.workspace["active"],
            on_open=lambda doc_id, index: self.opened.append((doc_id, index)),
            on_activate=lambda doc_id, index: self.activated.append((doc_id, index)),
            on_close=self._on_close,
        )

    def _on_close(self, doc_id: str, index: int) -> None:
        self.closed.append((doc_id, index))
        updated, follow_up = workspace_apply(
            self.workspace, {"Closed": {"id": doc_id, "index": index}}
        )
        self.workspace = updated
        for event in follow_up:
            if "Activated" in event:
                activated = event["Activated"]
                self.activated.append((activated["id"], activated["index"]))


def test_opening_two_documents_then_activating_the_first_dispatches_on_open_on_activate():
    host = Host.create([Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs")], active=1)
    app = App(20, 5, view=host.view)
    app.step()

    app.push_event({"Workspace": ["panel:docs", {"Opened": {"id": "doc:a", "index": 0}}]})
    app.step()
    assert host.opened == [("doc:a", 0)]

    app.push_event({"Workspace": ["panel:docs", {"Activated": {"id": "doc:a", "index": 0}}]})
    app.step()
    assert host.activated == [("doc:a", 0)]


def test_closing_the_active_document_activates_its_right_hand_neighbour():
    host = Host.create(
        [Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs"), Doc("doc:c", "gamma.rs")],
        active=0,
    )
    app = App(20, 5, view=host.view)
    app.step()

    # A close-glyph click on the active tab (index 0) reports exactly one
    # `WorkspaceEvent::Closed` -- the wire shape a real click on the
    # painted strip produces through `Workspace`'s own `Interactive::handle`.
    app.push_event({"Workspace": ["panel:docs", {"Closed": {"id": "doc:a", "index": 0}}]})
    app.step()

    assert host.closed == [("doc:a", 0)]
    assert [d["id"] for d in host.workspace["docs"]] == ["doc:b", "doc:c"]
    # `doc:b` slid into the closed tab's index -- its right-hand
    # neighbour -- becoming active, per `Workspace::close`'s own
    # close-neighbour rule, run through `workspace_apply` rather than
    # re-derived by the host.
    assert host.workspace["active"] == 0
    assert host.workspace["docs"][host.workspace["active"]]["id"] == "doc:b"
    assert host.activated == [("doc:b", 0)]


def test_closing_the_last_active_document_activates_its_left_hand_neighbour():
    host = Host.create([Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs")], active=1)
    app = App(20, 5, view=host.view)
    app.step()

    app.push_event({"Workspace": ["panel:docs", {"Closed": {"id": "doc:b", "index": 1}}]})
    app.step()

    assert host.closed == [("doc:b", 1)]
    assert [d["id"] for d in host.workspace["docs"]] == ["doc:a"]
    assert host.workspace["active"] == 0
    assert host.workspace["docs"][host.workspace["active"]]["id"] == "doc:a"
    assert host.activated == [("doc:a", 0)]


def test_reorder_and_promote_events_reach_on_reorder_on_promote():
    reordered = []
    promoted = []

    app = App(
        20,
        5,
        view=lambda: Workspace(
            [WorkspaceDoc("doc:a", "alpha.rs")],
            id="panel:docs",
            on_reorder=lambda doc_id, from_index, to_index: reordered.append(
                (doc_id, from_index, to_index)
            ),
            on_promote=lambda doc_id: promoted.append(doc_id),
        ),
    )
    app.step()

    app.push_event({"Workspace": ["panel:docs", {"Reordered": {"id": "doc:a", "from": 1, "to": 0}}]})
    app.step()
    assert reordered == [("doc:a", 1, 0)]

    app.push_event({"Workspace": ["panel:docs", {"Promoted": {"id": "doc:a"}}]})
    app.step()
    assert promoted == ["doc:a"]
