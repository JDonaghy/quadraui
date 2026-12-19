"""A `quadraui.app.widget.Widget` receives raw pointer drags and wheel
turns, so drag-to-pan and scroll-to-zoom are reachable from a script
widget."""

from quadraui.app import App, Column, Text
from quadraui.app.widget import Widget
from quadraui.testing import harness

_WHITE = {"r": 255, "g": 255, "b": 255, "a": 255}


def _build(grab=True):
    seen = {"events": [], "pan": 0.0, "zoom": 1, "anchor": None}

    class Canvasish(Widget):
        def measure(self, ctx, constraints):
            return {"width": 20.0, "height": 4.0}

        def paint(self, ctx, props, rect):
            label = f"pan={seen['pan']:g} zoom={seen['zoom']}"
            return {
                "ops": [{"TextRun": {"rect": {"x": 0.0, "y": 0.0, "width": 20.0, "height": 1.0}, "text": label, "color": _WHITE}}],
                "regions": [],
            }

        def on_event(self, event, props, state):
            seen["events"].append(event)
            pointer = event.get("Pointer")
            if pointer is not None:
                if pointer["phase"] == "Down":
                    seen["anchor"] = pointer["x"] - seen["pan"]
                    return grab
                if pointer["phase"] == "Move" and seen["anchor"] is not None:
                    seen["pan"] = pointer["x"] - seen["anchor"]
                if pointer["phase"] == "Up":
                    seen["anchor"] = None
                return True
            wheel = event.get("Wheel")
            if wheel is not None:
                seen["zoom"] += 1 if wheel["dy"] > 0 else -1
                return True
            return False

    app = App(view=lambda: Column(Canvasish(id="canvasish"), Text("below")))
    return seen, harness(app)


def _phases(seen):
    return [e["Pointer"]["phase"] for e in seen["events"] if "Pointer" in e]


def test_a_consumed_press_starts_a_drag_whose_moves_and_release_reach_the_widget():
    seen, h = _build()
    h.drag_at((2, 1), (9, 1))
    assert _phases(seen) == ["Down", "Move", "Up"]
    assert seen["pan"] == 7
    h.assert_text("pan=7 zoom=1")


def test_pointer_events_carry_widget_local_coordinates_button_and_modifiers():
    seen, h = _build()
    h.drag_at((2, 1), (9, 1))
    down = next(e["Pointer"] for e in seen["events"] if "Pointer" in e)
    assert (down["x"], down["y"], down["button"]) == (2, 1, "Left")
    assert down["mods"] == {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def test_a_drag_keeps_tracking_when_the_pointer_leaves_the_widget():
    seen, h = _build()
    # Row 23 is the "below" text, outside the widget.
    h.drag_at((2, 1), (30, 23))
    assert _phases(seen) == ["Down", "Move", "Up"]
    assert seen["pan"] == 28


def test_a_declined_press_starts_no_drag():
    seen, h = _build(grab=False)
    h.drag_at((2, 1), (9, 1))
    assert _phases(seen) == ["Down"]
    assert seen["pan"] == 0


def test_the_wheel_over_the_widget_reaches_it_with_its_delta_and_position():
    seen, h = _build()
    h.scroll_at(4, 1, 1)
    h.assert_text("zoom=2")
    wheel = next(e["Wheel"] for e in seen["events"] if "Wheel" in e)
    assert (wheel["dy"], wheel["x"], wheel["y"]) == (1, 4, 1)


def test_a_wheel_turn_outside_the_widget_never_reaches_it():
    seen, h = _build()
    h.scroll_at(4, 23, 1)
    assert not any("Wheel" in e for e in seen["events"])
