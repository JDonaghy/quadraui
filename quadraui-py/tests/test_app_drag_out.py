"""Black-box coverage for a row drag leaving the window: an armed drag
gesture whose `MouseMoved` lands outside the viewport asks the handler for
the files to drag out with a `{"kind": "drag_out", "id", "indices"}` event,
and `quadraui.app`'s nodes answer it from `on_drag_out(indices)`.

The headless TUI backend has no OS drag session (`begin_drag_out` is
`Unsupported` there), so these tests pin the question and the answer, and
that the gesture survives to drop in-window. Starting the real OS drag is
macOS-only and checked by hand: drag a row out to Finder.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_drag_out.py
"""

import pytest

from quadraui import QuiApp
from quadraui.app import App, Column, Table

_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}
_COLUMNS = [{"title": "Name", "width": {"Native": 8.0}}]
_HELD = {"left": True, "right": False, "middle": False}

# The viewport below is 24x10 cells: x == 30.0 is past its right edge.
_OUTSIDE = {"x": 30.0, "y": 2.0}


def _row(name):
    return {"cells": [{"spans": [{"text": name, "fg": None, "bg": None}]}]}


def _move(app, position):
    app.push_event({"MouseMoved": {"position": position, "buttons": _HELD}})


def _table_app(handler):
    """Five rows, header on viewport row 0, so body row `i` is at
    `y == 1.0 + i` (row 1 at `y == 2.0`, row 4 at `y == 5.0`)."""
    app = QuiApp(24, 10)
    app.set_render(
        lambda: {
            "id": "table",
            "data_table": {
                "id": "table",
                "columns": _COLUMNS,
                "rows": [_row(f"row{i}") for i in range(5)],
            },
            "draggable": True,
            "drop_target": "rows",
        }
    )
    app.screen()
    app.set_handler(handler)
    return app


def test_dragging_a_row_out_of_the_window_asks_the_handler_for_drag_out_paths():
    received = []

    def handler(event):
        received.append(event)
        if isinstance(event, dict) and event.get("kind") == "drag_out":
            return ["/tmp/row1.txt"]
        return None

    app = _table_app(handler)
    app.push_event({"MouseDown": {"button": "Left", "position": {"x": 2.0, "y": 2.0}, "modifiers": _NO_MODS}})
    _move(app, _OUTSIDE)
    _move(app, {"x": 31.0, "y": 2.0})
    # Back in, onto row 4, and released there: TUI has no OS drag session,
    # so the gesture is still armed and drops in-window.
    _move(app, {"x": 2.0, "y": 5.0})
    app.push_event({"MouseUp": {"button": "Left", "position": {"x": 2.0, "y": 5.0}}})
    app.run(5)

    drag_outs = [e for e in received if isinstance(e, dict) and e.get("kind") == "drag_out"]
    assert drag_outs == [{"kind": "drag_out", "id": "table", "indices": [1]}]
    assert any(isinstance(e, dict) and e.get("kind") == "dropped" and e["target_idx"] == 4 for e in received)


def test_a_handler_returning_a_non_path_list_raises_type_error():
    def handler(event):
        if isinstance(event, dict) and event.get("kind") == "drag_out":
            return [object()]
        return None

    app = _table_app(handler)
    app.push_event({"MouseDown": {"button": "Left", "position": {"x": 2.0, "y": 2.0}, "modifiers": _NO_MODS}})
    _move(app, _OUTSIDE)
    with pytest.raises(TypeError):
        app.run(2)


def _app_with_on_drag_out(on_drag_out):
    def view():
        return Column(
            Table(
                _COLUMNS,
                [_row(f"row{i}") for i in range(5)],
                id="table",
                draggable=True,
                drop_target="rows",
                on_drag_out=on_drag_out,
            ),
        )

    app = App(24, 10, view=view)
    app.step()
    return app


def test_table_on_drag_out_gets_the_dragged_indices_and_answers_the_paths():
    asked = []

    def on_drag_out(indices):
        asked.append(indices)
        return ["/tmp/row1.txt"]

    app = _app_with_on_drag_out(on_drag_out)
    app.qui.push_event(
        {"MouseDown": {"button": "Left", "position": {"x": 2.0, "y": 2.0}, "modifiers": _NO_MODS}}
    )
    _move(app.qui, _OUTSIDE)
    app.qui.run(2)

    assert asked == [[1]]
    assert app._drag_out_paths({"kind": "drag_out", "id": "table", "indices": [1]}) == ["/tmp/row1.txt"]


def test_drag_out_with_no_on_drag_out_answers_no_paths():
    app = _app_with_on_drag_out(None)
    assert app._drag_out_paths({"kind": "drag_out", "id": "table", "indices": [1]}) == []


def test_async_on_drag_out_is_rejected():
    async def on_drag_out(indices):
        return ["/tmp/row1.txt"]

    app = _app_with_on_drag_out(on_drag_out)
    with pytest.raises(TypeError):
        app._drag_out_paths({"kind": "drag_out", "id": "table", "indices": [1]})
