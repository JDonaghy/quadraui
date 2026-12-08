"""`Tabs(..., on_reorder=...)`: fires once a tab drag completes
(`TabBarEvent::TabReordered`, forwarded by `quadraui-binding-core`'s engine
as `{"TabBar": [id, {"TabReordered": {"from_index": ..., "to_index": ...}}]}`),
the same `_CONTAINER_EVENT_MAP["TabBar"]` dispatch `on_close`/`on_activate`
already use -- see `test_tabs_closed_dispatches_on_close_with_the_index` in
`test_app_layer.py` for the sibling coverage this mirrors.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_tabs_on_reorder.py
"""

from quadraui.app import App, Tab, Tabs, TextDisplay


def test_dragging_tab_two_before_tab_one_dispatches_on_reorder_with_from_and_to_index():
    """Dragging the third tab ("tab 2", index 1 -- `Tab` is one-indexed in
    conversation, not in the wire) in front of the first ("tab 1", index 0)
    reports `on_reorder(1, 0)`: the drag's own starting index first, its
    landing index second -- matching `TabBarEvent::TabReordered`'s own
    `from_index`/`to_index` field order."""
    reordered = []

    def view():
        return Tabs(
            tabs=[
                Tab(TextDisplay([], id="t:c0"), title="one"),
                Tab(TextDisplay([], id="t:c1"), title="two"),
                Tab(TextDisplay([], id="t:c2"), title="three"),
            ],
            id="t:tabs",
            on_reorder=lambda from_index, to_index: reordered.append((from_index, to_index)),
        )

    app = App(20, 5, view=view)
    app.push_event({"TabBar": ["t:tabs", {"TabReordered": {"from_index": 1, "to_index": 0}}]})
    app.step()
    assert reordered == [(1, 0)]


def test_on_reorder_is_optional_and_other_tab_bar_events_still_fall_through():
    """Omitting `on_reorder` must not break `on_close`/`on_activate` for the
    same `Tabs` node -- `_CONTAINER_EVENT_MAP["TabBar"]` falls through to the
    next matching variant key, not the first one registered."""
    closed = []
    activated = []

    def view():
        return Tabs(
            tabs=[Tab(TextDisplay([], id="t:c0"), title="one"), Tab(TextDisplay([], id="t:c1"), title="two")],
            id="t:tabs",
            on_close=lambda idx: closed.append(idx),
            on_activate=lambda idx: activated.append(idx),
        )

    app = App(20, 5, view=view)
    app.push_event({"TabBar": ["t:tabs", {"TabReordered": {"from_index": 0, "to_index": 1}}]})
    app.step()
    assert closed == []
    assert activated == []

    app.push_event({"TabBar": ["t:tabs", {"TabClosed": {"index": 0}}]})
    app.step()
    assert closed == [0]
