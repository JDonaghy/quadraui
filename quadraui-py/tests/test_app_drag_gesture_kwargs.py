"""Black-box coverage for `draggable=`/`drop_target=` and
`on_drag_started`/`on_drag_over`/`on_dropped` on `quadraui.app`'s `Table`,
`TreeTable`, `List` and `IconGrid` node constructors: the two kwargs reach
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
binding's own `EventSink` impl forwards it.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_drag_gesture_kwargs.py
"""

import pytest

from quadraui.app import App, Column, IconGrid, List, SidebarPanel, Table, TreeTable, Text

_COLUMNS = [{"title": "Name", "width": {"Flex": 1.0}}]


def test_table_omits_drag_keys_by_default():
    built = Table(_COLUMNS, [], id="t").build("t", {})
    assert "draggable" not in built
    assert "drop_target" not in built


@pytest.mark.parametrize(
    "factory",
    [
        lambda **kw: Table(_COLUMNS, [], id="n", **kw),
        lambda **kw: TreeTable(_COLUMNS, [], id="n", **kw),
        lambda **kw: List([], id="n", **kw),
        lambda **kw: IconGrid([], id="n", **kw),
    ],
    ids=["Table", "TreeTable", "List", "IconGrid"],
)
def test_draggable_and_drop_target_reach_the_wire_dict_as_sibling_keys(factory):
    node = factory(draggable=True, drop_target=True)
    built = node.build("n", {})
    # Sibling keys of `id` and the one widget-kind key -- never nested
    # inside that kind's own payload.
    assert built["id"] == "n"
    assert built["draggable"] is True
    assert built["drop_target"] is True
    (kind_key,) = (k for k in built if k not in ("id", "draggable", "drop_target"))
    assert "draggable" not in built[kind_key]
    assert "drop_target" not in built[kind_key]


@pytest.mark.parametrize(
    "factory",
    [
        lambda **kw: Table(_COLUMNS, [], id="n", **kw),
        lambda **kw: TreeTable(_COLUMNS, [], id="n", **kw),
        lambda **kw: List([], id="n", **kw),
        lambda **kw: IconGrid([], id="n", **kw),
    ],
    ids=["Table", "TreeTable", "List", "IconGrid"],
)
def test_drag_callbacks_register_under_the_nodes_own_id(factory):
    node = factory(
        on_drag_started=lambda detail: None,
        on_drag_over=lambda source, source_detail, target_detail: None,
        on_dropped=lambda source, source_detail, target_detail: None,
    )
    assert set(node.callbacks) == {"on_drag_started", "on_drag_over", "on_dropped"}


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
                on_drag_started=lambda detail: started.append(detail),
                **extra_source_kwargs,
            ),
            List(
                [],
                id="tgt",
                drop_target=True,
                on_drag_over=lambda source, source_detail, target_detail: over.append(
                    (source, source_detail, target_detail)
                ),
                on_dropped=lambda source, source_detail, target_detail: dropped.append(
                    (source, source_detail, target_detail)
                ),
            ),
        )

    app = App(40, 12, view=view)
    app.step()  # renders once, populating the callback registry `_dispatch` reads
    return app, started, over, dropped


def test_drag_started_fires_on_the_source_nodes_own_callback():
    app, started, _over, _dropped = _ui_with_source_and_target()
    detail = {"WidgetBody": None}
    claimed = app._dispatch({"kind": "drag_started", "source": "src", "source_detail": detail})
    assert claimed is True
    assert started == [detail]


def test_drag_over_and_dropped_fire_on_the_target_nodes_own_callback_with_the_source():
    app, _started, over, dropped = _ui_with_source_and_target()
    # Deliberately different from each other, so a test that only checks
    # `source_detail` came through can't pass by accident on `target_detail`'s
    # value (or vice versa).
    source_detail = {"WidgetBody": None}
    target_detail = {"ListRow": {"index": 3}}

    claimed = app._dispatch(
        {
            "kind": "drag_over",
            "source": "src",
            "source_detail": source_detail,
            "target": "tgt",
            "target_detail": target_detail,
        }
    )
    assert claimed is True
    assert over == [("src", source_detail, target_detail)]

    claimed = app._dispatch(
        {
            "kind": "dropped",
            "source": "src",
            "source_detail": source_detail,
            "target": "tgt",
            "target_detail": target_detail,
        }
    )
    assert claimed is True
    assert dropped == [("src", source_detail, target_detail)]


def test_an_unregistered_drag_gesture_event_is_unclaimed():
    """No `on_drag_started`/`on_drag_over`/`on_dropped` registered under the
    named id -- e.g. a leaf whose own node never set the matching kwarg --
    falls through unclaimed, the same as any other event `_dispatch` has no
    callback for, so `on_event` still sees it."""
    app, *_ = _ui_with_source_and_target()
    assert app._dispatch({"kind": "drag_started", "source": "tgt", "source_detail": {}}) is False
    assert (
        app._dispatch(
            {"kind": "drag_over", "source": "tgt", "source_detail": {}, "target": "src", "target_detail": {}}
        )
        is False
    )
