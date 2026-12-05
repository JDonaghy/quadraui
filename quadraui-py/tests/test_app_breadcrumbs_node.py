"""Black-box coverage for the `quadraui.app.Breadcrumbs` node: the wire shape
it builds, and clicking a crumb/the bar's own empty space firing
`on_click`/`on_edit_request` through the real `event -> handle -> render`
path -- the same contract `quadraui-node/tests/app_breadcrumbs_node.test.ts`
covers on the Node side.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_breadcrumbs_node.py
"""

from quadraui.app import App, Breadcrumbs
from quadraui.testing import harness

_CRUMBS = [{"text": "Users"}, {"text": "jane"}, {"text": "projects"}]


def _ui(**kwargs):
    """A harness over an `App` whose whole view is one `Breadcrumbs` node,
    40 cells wide -- wide enough that `_CRUMBS` never collapses and the bar
    has trailing empty space past the last crumb."""
    crumbs = kwargs.pop("crumbs", _CRUMBS)
    app = App(40, 5, view=lambda: Breadcrumbs(crumbs, id="path", **kwargs))
    return harness(app)


def _payload(ui):
    return ui.find(id="path", role="breadcrumbs")


def test_every_field_reaches_the_descriptor():
    ui = _ui(overflow="Middle", separator="/", has_focus=True, focused_index=1)
    bar = _payload(ui)
    assert bar["crumbs"] == _CRUMBS
    assert bar["overflow"] == "Middle"
    assert bar["separator"] == "/"
    assert bar["has_focus"] is True
    assert bar["focused_index"] == 1


def test_omits_optional_fields_when_unset():
    ui = _ui()
    bar = _payload(ui)
    assert bar.get("overflow") is None
    assert bar.get("separator") is None
    assert bar.get("has_focus") is None
    assert bar.get("focused_index") is None


def test_renders_every_crumb():
    ui = _ui()
    ui.assert_text("Users", "jane", "projects")


def test_clicking_a_crumb_fires_on_click_with_its_index():
    seen = []
    ui = _ui(on_click=seen.append)
    ui.click_text("jane")
    assert seen == [1]


def test_clicking_empty_bar_space_fires_on_edit_request():
    calls = []
    ui = _ui(on_edit_request=lambda: calls.append(True))
    # The three short crumbs leave plenty of empty bar space before column
    # 39 on a 40-cell-wide view.
    ui.click_at(39, 0)
    assert calls == [True]


def test_right_click_on_a_crumb_fires_on_crumb_menu():
    seen = []
    ui = _ui(on_crumb_menu=lambda idx, position: seen.append((idx, position)))
    x, y = ui.locate_all("jane")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    assert [idx for idx, _ in seen] == [1]
    assert set(seen[0][1]) >= {"x", "y"}
