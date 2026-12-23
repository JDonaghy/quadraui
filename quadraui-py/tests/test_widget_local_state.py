"""A `quadraui.app.widget.Widget`'s `state` is a live per-id slot `App`
keeps, like a `Component`'s: a mutation `on_event` makes is there on the
next event and on every later render, and the slot is dropped once the
widget stops being rendered."""

from quadraui.app import App, Column, Text
from quadraui.app.widget import Widget
from quadraui.testing import harness

_WHITE = {"r": 255, "g": 255, "b": 255, "a": 255}


class Dragger(Widget):
    """Remembers the previous pointer position in `state["last"]`, the
    way a drag that moves by deltas needs to, and paints how far it has
    been dragged in total from `state["moved"]`."""

    def __init__(self, seen, **kwargs):
        super().__init__(**kwargs)
        self.seen = seen

    def measure(self, ctx, constraints):
        return {"width": 20.0, "height": 4.0}

    def paint(self, ctx, props, rect):
        label = f"moved={self.state.get('moved', 0):g}"
        return {
            "ops": [{"TextRun": {"rect": {"x": 0.0, "y": 0.0, "width": 20.0, "height": 1.0}, "text": label, "color": _WHITE}}],
            "regions": [],
        }

    def on_event(self, event, props, state):
        pointer = event.get("Pointer")
        if pointer is None:
            return False
        self.seen.append((pointer["phase"], state.get("last")))
        if pointer["phase"] == "Down":
            state["last"] = pointer["x"]
            return True
        if pointer["phase"] == "Move":
            state["moved"] = state.get("moved", 0) + pointer["x"] - state["last"]
            state["last"] = pointer["x"]
            return True
        state["last"] = None
        return True


def _build(shown=None, initial=None):
    seen = []
    visible = {"on": True} if shown is None else shown

    def view():
        children = [Text("below")]
        if visible["on"]:
            children.insert(0, Dragger(seen, id="dragger", state=None if initial is None else dict(initial)))
        return Column(*children)

    return seen, harness(App(view=view))


def test_a_drag_sees_the_position_the_previous_event_stored():
    seen, h = _build()
    h.drag_at((2, 1), (9, 1))
    assert seen == [("Down", None), ("Move", 2), ("Up", 9)]
    h.assert_text("moved=7")


def test_state_survives_across_renders_and_gestures():
    seen, h = _build()
    h.drag_at((2, 1), (9, 1))
    h.drag_at((5, 1), (8, 1))
    assert seen[3:] == [("Down", None), ("Move", 5), ("Up", 8)]
    h.assert_text("moved=10")


def test_the_constructor_state_seeds_the_slot_only_once():
    seen, h = _build(initial={"moved": 100})
    h.assert_text("moved=100")
    h.drag_at((2, 1), (4, 1))
    # Every render rebuilds the widget with `state={"moved": 100}`; the
    # slot keeps the dragged value rather than being reset to it.
    h.assert_text("moved=102")


def test_a_widget_that_stops_rendering_drops_its_state():
    shown = {"on": True}
    seen, h = _build(shown=shown)
    h.drag_at((2, 1), (9, 1))
    h.assert_text("moved=7")
    shown["on"] = False
    h.refresh()
    h.assert_not_text("moved=")
    shown["on"] = True
    h.refresh()
    h.assert_text("moved=0")


def test_two_apps_with_the_same_widget_id_keep_separate_state():
    _, first = _build()
    _, second = _build()
    first.drag_at((2, 1), (9, 1))
    first.assert_text("moved=7")
    second.assert_text("moved=0")
