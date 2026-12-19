"""Black-box coverage for `draggable=`/`drop_target=`/`drag_payload_kind=` and
`on_drag_start`/`on_drag_over`/`on_drop` (plus the `on_drag_started`/
`on_dropped` aliases) on `quadraui.app`'s `Table`, `TreeTable`, `List`,
`IconGrid`, `Tree` and `TabBar` node constructors: the three kwargs reach
the wire dict as `LeafCommon`'s own sibling keys (never nested inside the
widget-kind payload), and the three callbacks register under the node's own
id the same way every other `on_*` keyword here does -- `App._dispatch`
routes `DragGestureWireEvent`'s own `kind`-tagged wire shape to them.

No `ui.dispatch(...)`/`push_event` round trip here: `DragGestureWireEvent`
is not a `UiEvent` variant (`InteractionEngine::handle` dispatches it
through its own `EventSink::dispatch_drag_gesture` seam, from the raw
`MouseDown`/`MouseMoved`/`MouseUp` lifecycle directly, with no "push a
pre-resolved drag event" shortcut the way every `_CONTAINER_EVENT_MAP`
entry has) -- so these tests call the already-rendered `App._dispatch`
directly with a dict shaped the way that event's `#[serde(tag = "kind")]`
`Serialize` produces, exactly as `App._handle` would receive it once a
binding's own `EventSink` impl forwards it. `test_app_drag_and_drop.py`
covers the real `MouseDown`/`MouseMoved`/`MouseUp` round trip end to end,
through the native binding itself.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_drag_gesture_kwargs.py
"""

import pytest

from quadraui.app import App, Column, IconGrid, List, SidebarPanel, Table, TabBar, Tree, TreeTable, Text

_COLUMNS = [{"title": "Name", "width": {"Flex": 1.0}}]
_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def test_table_omits_drag_keys_by_default():
    built = Table(_COLUMNS, [], id="t").build("t", {})
    assert "draggable" not in built
    assert "drop_target" not in built
    assert "drag_payload_kind" not in built


@pytest.mark.parametrize(
    "factory",
    [
        lambda **kw: Table(_COLUMNS, [], id="n", **kw),
        lambda **kw: TreeTable(_COLUMNS, [], id="n", **kw),
        lambda **kw: List([], id="n", **kw),
        lambda **kw: IconGrid([], id="n", **kw),
        lambda **kw: Tree([], id="n", **kw),
        lambda **kw: TabBar([], id="n", **kw),
    ],
    ids=["Table", "TreeTable", "List", "IconGrid", "Tree", "TabBar"],
)
def test_draggable_and_drop_target_reach_the_wire_dict_as_sibling_keys(factory):
    node = factory(draggable=True, drop_target="rows", drag_payload_kind="rows")
    built = node.build("n", {})
    # Sibling keys of `id` and the one widget-kind key -- never nested
    # inside that kind's own payload.
    assert built["id"] == "n"
    assert built["draggable"] is True
    assert built["drop_target"] == "rows"
    assert built["drag_payload_kind"] == "rows"
    (kind_key,) = (k for k in built if k not in ("id", "draggable", "drop_target", "drag_payload_kind"))
    assert "draggable" not in built[kind_key]
    assert "drop_target" not in built[kind_key]
    assert "drag_payload_kind" not in built[kind_key]


@pytest.mark.parametrize(
    "factory",
    [
        lambda **kw: Table(_COLUMNS, [], id="n", **kw),
        lambda **kw: TreeTable(_COLUMNS, [], id="n", **kw),
        lambda **kw: List([], id="n", **kw),
        lambda **kw: IconGrid([], id="n", **kw),
        lambda **kw: Tree([], id="n", **kw),
        lambda **kw: TabBar([], id="n", **kw),
    ],
    ids=["Table", "TreeTable", "List", "IconGrid", "Tree", "TabBar"],
)
def test_drag_callbacks_register_under_the_nodes_own_id(factory):
    node = factory(
        on_drag_start=lambda indices: None,
        on_drag_over=lambda target_idx, modifiers: None,
        on_drop=lambda source_id, indices, target_idx, modifiers: None,
    )
    assert set(node.callbacks) == {"on_drag_start", "on_drag_over", "on_drop"}


@pytest.mark.parametrize(
    "factory",
    [
        lambda **kw: Table(_COLUMNS, [], id="n", **kw),
        lambda **kw: List([], id="n", **kw),
    ],
    ids=["Table", "List"],
)
def test_drag_started_and_dropped_aliases_register_under_the_new_names(factory):
    """`on_drag_started`/`on_dropped` are the pre-reshape spelling, kept
    working as aliases -- registering under them still lands in the
    `on_drag_start`/`on_drop` registry slot `_dispatch_drag_gesture` reads,
    not a separate one."""
    node = factory(
        on_drag_started=lambda indices: None,
        on_dropped=lambda source_id, indices, target_idx, modifiers: None,
    )
    assert set(node.callbacks) == {"on_drag_start", "on_drop"}


def test_sidebar_panel_takes_no_drag_kwargs():
    """`sidebar_panel` is a container, and the wire decoder's drag-role
    keys are leaf-only -- `SidebarPanel` never offers them, rather than
    building a node that would decode-error every time a caller sets one."""
    with pytest.raises(TypeError):
        SidebarPanel(Text(""), draggable=True)
    with pytest.raises(TypeError):
        SidebarPanel(Text(""), drop_target=True)


def _ui_with_source_and_target(**extra_source_kwargs):
    started = []
    over = []
    dropped = []

    def view():
        return Column(
            Table(
                _COLUMNS,
                [],
                id="src",
                draggable=True,
                on_drag_start=lambda indices: started.append(indices),
                **extra_source_kwargs,
            ),
            List(
                [],
                id="tgt",
                drop_target=True,
                on_drag_over=lambda target_idx, modifiers: over.append((target_idx, modifiers)),
                on_drop=lambda source_id, indices, target_idx, modifiers: dropped.append(
                    (source_id, indices, target_idx, modifiers)
                ),
            ),
        )

    app = App(40, 12, view=view)
    app.step()  # renders once, populating the callback registry `_dispatch` reads
    return app, started, over, dropped


def test_drag_started_fires_on_the_source_nodes_own_callback():
    app, started, _over, _dropped = _ui_with_source_and_target()
    claimed = app._dispatch({"kind": "drag_started", "id": "src", "indices": [1]})
    assert claimed is True
    assert started == [[1]]


def test_drag_over_and_dropped_fire_on_the_target_nodes_own_callback_with_the_source():
    app, _started, over, dropped = _ui_with_source_and_target()

    claimed = app._dispatch({"kind": "drag_over", "id": "tgt", "target_idx": 3, "modifiers": _NO_MODS})
    assert claimed is True
    assert over == [(3, _NO_MODS)]

    claimed = app._dispatch(
        {
            "kind": "dropped",
            "source_id": "src",
            "indices": [1],
            "target_id": "tgt",
            "target_idx": 3,
            "modifiers": _NO_MODS,
        }
    )
    assert claimed is True
    assert dropped == [("src", [1], 3, _NO_MODS)]


def test_an_unregistered_drag_gesture_event_is_unclaimed():
    """No `on_drag_start`/`on_drag_over`/`on_drop` registered under the
    named id -- e.g. a leaf whose own node never set the matching kwarg --
    falls through unclaimed, the same as any other event `_dispatch` has no
    callback for, so `on_event` still sees it."""
    app, *_ = _ui_with_source_and_target()
    assert app._dispatch({"kind": "drag_started", "id": "tgt", "indices": []}) is False
    assert app._dispatch({"kind": "drag_over", "id": "src", "target_idx": None, "modifiers": _NO_MODS}) is False


def test_drag_cancelled_is_always_unclaimed():
    """`DragCancelled` has no registered callback of its own yet -- always
    falls through to `on_event`, regardless of which leaf it names."""
    app, *_ = _ui_with_source_and_target()
    assert app._dispatch({"kind": "drag_cancelled", "id": "src"}) is False
