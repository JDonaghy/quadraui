"""Black-box coverage for `Workspace`/`WorkspaceDoc` (the "workspace" wire
kind, built on `quadraui::Workspace`): open two documents, activate one,
close the active one, and confirm the app receives `on_open`/`on_activate`/
`on_close` with the payload `WorkspaceEvent` carries -- the neighbour
becomes active because the app's own `on_close` callback applies the same
close-neighbour rule `quadraui::compose::workspace`'s module doc pins
(`Workspace` is a controlled-mode descriptor: the framework reports one
event per click, the same as `TabBar`/`Tabs`, and never mutates `docs`
itself). Mirrors `quadraui-node/tests/app_workspace_node.test.ts` 1:1.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_workspace_node.py
"""

from dataclasses import dataclass, field
from typing import List, Optional, Tuple

from quadraui.app import App, Workspace, WorkspaceDoc


@dataclass
class Doc:
    id: str
    label: str


@dataclass
class Host:
    """A minimal host: owns `docs`/`active` the way a real app would, and
    applies `quadraui::Workspace::close`'s own right-neighbour-then-left
    rule from its `on_close` callback -- the policy this binding doesn't
    apply on the caller's behalf (see the module doc above)."""

    docs: List[Doc]
    active: Optional[int]
    opened: List[Tuple[str, int]] = field(default_factory=list)
    activated: List[Tuple[str, int]] = field(default_factory=list)
    closed: List[Tuple[str, int]] = field(default_factory=list)

    def close_neighbour_rule(self, index: int) -> None:
        was_active = self.active == index
        del self.docs[index]
        if not self.docs:
            self.active = None
        elif was_active:
            self.active = min(index, len(self.docs) - 1)
        elif self.active is not None and self.active > index:
            self.active -= 1

    def view(self):
        return Workspace(
            [WorkspaceDoc(d.id, d.label) for d in self.docs],
            id="panel:docs",
            active_index=self.active,
            on_open=lambda doc_id, index: self.opened.append((doc_id, index)),
            on_activate=lambda doc_id, index: self.activated.append((doc_id, index)),
            on_close=lambda doc_id, index: (
                self.closed.append((doc_id, index)),
                self.close_neighbour_rule(index),
            ),
        )


def test_opening_two_documents_then_activating_the_first_dispatches_on_open_on_activate():
    host = Host(docs=[Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs")], active=1)
    app = App(20, 5, view=host.view)
    app.step()

    app.push_event({"Workspace": ["panel:docs", {"Opened": {"id": "doc:a", "index": 0}}]})
    app.step()
    assert host.opened == [("doc:a", 0)]

    app.push_event({"Workspace": ["panel:docs", {"Activated": {"id": "doc:a", "index": 0}}]})
    app.step()
    assert host.activated == [("doc:a", 0)]


def test_closing_the_active_document_activates_its_right_hand_neighbour():
    host = Host(
        docs=[Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs"), Doc("doc:c", "gamma.rs")],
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
    assert [d.id for d in host.docs] == ["doc:b", "doc:c"]
    # `doc:b` slid into the closed tab's index -- its right-hand
    # neighbour -- becoming active, per the module doc's close-neighbour
    # rule.
    assert host.active == 0
    assert host.docs[host.active].id == "doc:b"


def test_closing_the_last_active_document_activates_its_left_hand_neighbour():
    host = Host(docs=[Doc("doc:a", "alpha.rs"), Doc("doc:b", "beta.rs")], active=1)
    app = App(20, 5, view=host.view)
    app.step()

    app.push_event({"Workspace": ["panel:docs", {"Closed": {"id": "doc:b", "index": 1}}]})
    app.step()

    assert host.closed == [("doc:b", 1)]
    assert [d.id for d in host.docs] == ["doc:a"]
    assert host.active == 0
    assert host.docs[host.active].id == "doc:a"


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
