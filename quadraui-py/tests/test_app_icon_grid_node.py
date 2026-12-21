"""Black-box coverage for the `quadraui.app.IconGrid` node: the wire shape
it builds, arrow keys moving the 2D tile selection, and Enter/a right-click
firing `on_activate`/`on_context_menu` through the real
`event -> handle -> render` path -- the same contract
`quadraui-node/tests/app_icon_grid_node.test.ts` covers on the Node side.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_icon_grid_node.py
"""

from quadraui.app import App, IconGrid
from quadraui.testing import harness

_ICON = {"glyph": "\U0001f4c4", "fallback": "F", "color": None}

_NAMES = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"]


def _tile(name):
    return {
        "id": f"file:{name}",
        "icon": _ICON,
        "label": {"spans": [{"text": name, "fg": None, "bg": None}]},
    }


def _items(n=None):
    return [_tile(name) for name in _NAMES[: n if n is not None else len(_NAMES)]]


def _ui(**grid_kwargs):
    """A harness over an `App` whose whole view is one `IconGrid` node, laid
    out 4 tiles wide (40-cell-wide view, 10-cell-wide tiles) -- the same
    column count `widget_contract_icon_grid.rs`'s own `area()` picks, so
    `Down`/`Right` move the 2D selection the same way."""
    items = grid_kwargs.pop("items", _items())
    app = App(40, 12, view=lambda: IconGrid(items, id="grid", tile_size=(10.0, 2.0), **grid_kwargs))
    return harness(app)


def _payload(ui):
    return ui.find(id="grid", role="icon_grid")


def test_every_field_reaches_the_descriptor():
    ui = _ui(selected=3, has_focus=True)
    grid = _payload(ui)
    assert grid["selected_idx"] == 3
    assert grid["has_focus"] is True
    assert grid["tile_size"] == [10.0, 2.0]
    assert len(grid["items"]) == len(_NAMES)


def test_omits_tile_size_when_unset_and_defaults_selected_and_focus():
    app = App(40, 12, view=lambda: IconGrid(_items(), id="grid"))
    ui = harness(app)
    grid = _payload(ui)
    assert grid.get("tile_size") is None
    assert grid["selected_idx"] == 0
    assert grid["has_focus"] is False


def test_scroll_offset_reaches_the_descriptor_and_is_omitted_when_unset():
    ui = _ui(scroll_offset=2)
    assert _payload(ui)["scroll_offset"] == 2
    assert _payload(_ui()).get("scroll_offset") is None


def test_wheel_scroll_reports_the_new_offset_and_paints_the_row_it_reveals():
    # 4 columns x 2 visible rows (a 40-wide/4-cell view over 10-wide
    # tiles, a 4-tall/2-cell view over 2-tall tiles) against 12 tiles --
    # one row taller than the viewport, so a wheel notch has somewhere
    # new to scroll to.
    items = [_tile(f"item{i}") for i in range(12)]
    received = []
    app = App(
        40,
        4,
        view=lambda: IconGrid(items, id="grid", tile_size=(10.0, 2.0)),
        on_event=received.append,
    )
    ui = harness(app)
    assert ui.contains("item0")
    assert not ui.contains("item8"), "the third row starts below the 2-row viewport"

    ui.scroll_at(1.0, 1.0, -1.0)  # a forward/down notch over the grid's body
    # The event comes from the grid's own widget handling, so it carries
    # the `widget_body` hit every widget-emitted event does.
    assert [{k: v for k, v in event.items() if k != "hit"} for event in received] == [
        {"ScrollOffsetChanged": {"widget": "grid", "new_offset": 1}}
    ]
    assert ui.contains("item8")
    assert not ui.contains("item0")


def test_arrow_keys_move_the_selection_in_two_dimensions():
    seen = []
    ui = _ui(on_select=seen.append)
    ui.press("Tab")  # focuses the grid -- the only tab stop in this view
    ui.press("Down")
    ui.press("Right")
    ui.press("Down")
    assert seen == [4, 5, 7]


def test_enter_fires_on_activate_on_the_selected_tile():
    activated = []
    ui = _ui(on_activate=activated.append)
    ui.press("Tab")
    ui.press("Right")
    ui.press("Right")
    ui.press("Enter")
    assert activated == [2]


def test_right_click_fires_on_context_menu():
    seen = []
    ui = _ui(on_context_menu=lambda idx, position: seen.append((idx, position)))
    x, y = ui.locate_all("bravo")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    ui.dispatch({"MouseUp": {"button": "Right", "position": position}})
    assert [idx for idx, _ in seen] == [1]
    assert set(seen[0][1]) >= {"x", "y"}
