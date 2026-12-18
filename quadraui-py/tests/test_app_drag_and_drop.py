"""Black-box coverage for the real `MouseDown`/`MouseMoved`/`MouseUp`
drag-gesture round trip: `QuiApp::render_in` calls `InteractionEngine::
set_drag_roles` after every render decode (`crate::hit::drag_roles_by_widget_id`
over `DecodeDiagnostics::drag_roles`), so a leaf the render callback marked
`draggable`/`drop_target` arms a `GestureDrag` on `MouseDown` and reports it
through `PyEventSink::dispatch_drag_gesture` -- the typed
`DragGestureWireEvent::DragStarted`/`DragOver`/`Dropped` reaching the
registered Python handler exactly as `#[serde(tag = "kind")]` shapes them,
with no `UiEvent::push_event` shortcut (see `test_app_drag_gesture_kwargs.py`'s
own doc for why).

This is the acceptance test for quadraui-files#3501: press row 1, move,
release on row 4 of a draggable, drop-target table emits
`DragStarted{indices: [1]}`, `DragOver{target_idx: 4}`,
`Dropped{target_idx: 4}`, and holding Alt sets `modifiers.alt`.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_drag_and_drop.py
"""

from quadraui import QuiApp
from quadraui.app import App, Column, List, Table

_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}
_ALT = dict(_NO_MODS, alt=True)

_COLUMNS = [{"title": "Name", "width": {"Native": 8.0}}]


def _row(name):
    return {"cells": [{"spans": [{"text": name, "fg": None, "bg": None}]}]}


def _draggable_drop_target_table_app():
    """A five-row table, `draggable=True`/`drop_target="rows"` so a drop
    resolves `target_idx` to a row rather than `None` (see
    `crate::wire::value::drag_role_from_leaf_value`'s own doc: a bare
    `drop_target=True` means `"widget"`, which never reports a row).
    The header occupies viewport row 0 (TUI header height is one cell);
    body row `i` sits at `y == 1.0 + i` -- row 1 at `y == 2.0`, row 4 at
    `y == 5.0`, the same geometry `test_data_table_interactions.py`
    already establishes for this column shape."""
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
    # Forces the first paint so the table's hit-test layout -- and this
    # frame's `set_drag_roles` call -- are on record before any
    # interaction below; `push_event`/`run` only ever re-render on a
    # handler-returned `Reaction::Redraw`, never on their own.
    app.screen()
    received = []
    app.set_handler(lambda event: received.append(event))
    return app, received


def _press_move_release(app, press_mods=_NO_MODS):
    app.push_event(
        {"MouseDown": {"button": "Left", "position": {"x": 2.0, "y": 2.0}, "modifiers": press_mods}}
    )
    app.push_event(
        {
            "MouseMoved": {
                "position": {"x": 2.0, "y": 5.0},
                "buttons": {"left": True, "right": False, "middle": False},
            }
        }
    )
    app.push_event({"MouseUp": {"button": "Left", "position": {"x": 2.0, "y": 5.0}}})
    app.run(3)


def test_press_row_1_move_release_row_4_emits_drag_started_drag_over_dropped():
    app, received = _draggable_drop_target_table_app()
    _press_move_release(app)

    drag_events = [e for e in received if isinstance(e, dict) and "kind" in e]
    assert {"kind": "drag_started", "id": "table", "indices": [1]} in drag_events
    assert {"kind": "drag_over", "id": "table", "target_idx": 4, "modifiers": _NO_MODS} in drag_events
    assert {
        "kind": "dropped",
        "source_id": "table",
        "indices": [1],
        "target_id": "table",
        "target_idx": 4,
        "modifiers": _NO_MODS,
    } in drag_events


def test_alt_held_on_the_arming_press_sets_modifiers_alt_on_every_later_drag_event():
    """`modifiers` is frozen from the arming `MouseDown` (see
    `GestureDrag::modifiers`'s own doc) -- held alongside the drag's own
    `MouseMoved`/`MouseUp`, which carry no modifiers of their own, Alt
    still reaches `DragOver`/`Dropped`."""
    app, received = _draggable_drop_target_table_app()
    _press_move_release(app, press_mods=_ALT)

    drag_over = next(e for e in received if isinstance(e, dict) and e.get("kind") == "drag_over")
    dropped = next(e for e in received if isinstance(e, dict) and e.get("kind") == "dropped")
    assert drag_over["modifiers"]["alt"] is True
    assert dropped["modifiers"]["alt"] is True


def test_quadraui_app_table_node_round_trips_the_same_gesture_through_on_drag_callbacks():
    """The same press/move/release through `quadraui.app`'s own `Table`
    node, with `on_drag_start`/`on_drag_over`/`on_drop` -- exercises
    `nodes.py`'s typed `drop_target="rows"` kwarg and `runtime.py`'s
    `_dispatch_drag_gesture` routing on top of the native round trip the
    tests above already cover directly."""
    started = []
    over = []
    dropped = []

    def view():
        return Column(
            Table(
                _COLUMNS,
                [_row(f"row{i}") for i in range(5)],
                id="table",
                draggable=True,
                drop_target="rows",
                on_drag_start=lambda indices: started.append(indices),
                on_drag_over=lambda target_idx, modifiers: over.append((target_idx, modifiers)),
                on_drop=lambda source_id, indices, target_idx, modifiers: dropped.append(
                    (source_id, indices, target_idx, modifiers)
                ),
            ),
        )

    app = App(24, 10, view=view)
    app.step()
    _press_move_release(app.qui)

    assert started == [[1]]
    assert over == [(4, _NO_MODS)]
    assert dropped == [("table", [1], 4, _NO_MODS)]


def test_drag_from_a_draggable_table_onto_a_separate_drop_target_list():
    """A cross-widget drop: `source_id` names the table the gesture
    started on, `target_id` the list it ended over -- distinct ids,
    unlike the self-drop case above."""
    app = QuiApp(24, 12)
    app.set_render(
        lambda: {
            "column": [
                {
                    "id": "table",
                    "data_table": {
                        "id": "table",
                        "columns": _COLUMNS,
                        "rows": [_row(f"row{i}") for i in range(3)],
                    },
                    "draggable": True,
                },
                {
                    "id": "list",
                    "list": {
                        "id": "list",
                        "items": [
                            {"text": {"spans": [{"text": f"item{i}", "fg": None, "bg": None}]}}
                            for i in range(3)
                        ],
                        "selected_idx": 0,
                    },
                    "drop_target": "rows",
                },
            ]
        }
    )
    app.screen()
    received = []
    app.set_handler(lambda event: received.append(event))

    # An unsized `Column` child splits the 12-cell viewport into two equal
    # 6-cell shares: the table owns y in [0.0, 6.0) (header + 3 rows, then
    # blank fill), the list y in [6.0, 12.0), its own row 1 at y == 7.0.
    app.push_event({"MouseDown": {"button": "Left", "position": {"x": 2.0, "y": 1.0}, "modifiers": _NO_MODS}})
    app.push_event(
        {
            "MouseMoved": {
                "position": {"x": 2.0, "y": 7.0},
                "buttons": {"left": True, "right": False, "middle": False},
            }
        }
    )
    app.push_event({"MouseUp": {"button": "Left", "position": {"x": 2.0, "y": 7.0}}})
    app.run(3)

    dropped = next(e for e in received if isinstance(e, dict) and e.get("kind") == "dropped")
    assert dropped["source_id"] == "table"
    assert dropped["target_id"] == "list"
    assert dropped["indices"] == [0]
    assert dropped["target_idx"] == 1
