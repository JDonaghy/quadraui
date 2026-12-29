"""`ShellApp`: the ergonomic `App` layer's node trees painted into real shell
chrome (activity bar, sidebar, bottom panel).

`quadraui-node/tests/shell_app_ergonomic.test.ts` covers the same behaviour
for the Node app layer, case for case."""

import pytest

from quadraui.app import App, Button, Column, Row, ShellApp, Text
from quadraui.testing import harness

SHELL_CONFIG = {
    "title": "Demo",
    "panels": [
        {"id": "panel:files", "icon": "F", "tooltip": "Files", "title": "FILES"},
        {"id": "panel:search", "icon": "S", "tooltip": "Search", "title": "SEARCH"},
    ],
    "bottom_panel": {
        "tabs": [{"id": "bp:a", "label": "ALPHA"}, {"id": "bp:b", "label": "BETA"}],
        "active_tab_id": "bp:a",
    },
}


def _new_app(**shell_extra):
    state = {"clicks": 0, "shell_events": [], "bottom_events": []}

    def view():
        return Column(
            Text("main content"),
            Button("Press me", id="main:btn", on_click=lambda: state.__setitem__("clicks", state["clicks"] + 1)),
        )

    app = ShellApp(
        100,
        30,
        view=view,
        shell={
            "config": SHELL_CONFIG,
            "on_shell_event": state["shell_events"].append,
            "on_bottom_panel_event": state["bottom_events"].append,
            **shell_extra,
        },
    )
    return app, state


def test_the_view_paints_beside_the_shell_chrome():
    app, _ = _new_app()
    harness(app).assert_text("main content", "Press me", "FILES", "ALPHA", "BETA")


def test_a_button_in_the_view_still_receives_clicks_inside_the_shell():
    app, state = _new_app()
    harness(app).click_text("Press me")
    assert state["clicks"] == 1


def test_a_click_on_the_bottom_panel_tab_strip_reaches_the_bottom_callback_not_the_view():
    app, state = _new_app()
    harness(app).click_text("BETA")
    assert state["bottom_events"]
    assert state["clicks"] == 0


def test_a_plain_app_ignores_the_shell_option_absence():
    h = harness(App(view=lambda: Text("plain only")))
    h.assert_text("plain only")
    h.assert_not_text("ALPHA")


def test_a_malformed_shell_config_is_rejected():
    with pytest.raises(Exception):
        ShellApp(view=lambda: Text("x"), shell={"config": {"panels": "nope"}})


def test_sidebar_view_and_bottom_panel_view_paint_their_own_trees_and_receive_clicks():
    state = {"side": 0, "bottom": 0, "main": 0}

    def bump(key):
        return lambda: state.__setitem__(key, state[key] + 1)

    app = ShellApp(
        100,
        30,
        view=lambda: Button("Main btn", id="main:btn", on_click=bump("main")),
        shell={
            "config": SHELL_CONFIG,
            "sidebar_view": lambda: Button("Side btn", id="side:btn", on_click=bump("side")),
            "bottom_panel_view": lambda: Button("Bottom btn", id="bottom:btn", on_click=bump("bottom")),
        },
    )
    h = harness(app)
    h.assert_text("Main btn", "Side btn", "Bottom btn", "FILES", "ALPHA")
    h.click_text("Side btn")
    h.click_text("Bottom btn")
    h.click_text("Main btn")
    assert state == {"side": 1, "bottom": 1, "main": 1}


FULL_CONFIG = {**SHELL_CONFIG, "has_title_bar": True, "has_status_bar": True}


def test_title_bar_view_and_status_bar_view_paint_and_receive_clicks():
    state = {"title": 0, "status": 0}

    def bump(key):
        return lambda: state.__setitem__(key, state[key] + 1)

    app = ShellApp(
        100,
        30,
        view=lambda: Text("main content"),
        shell={
            "config": FULL_CONFIG,
            "title_bar_view": lambda: Button("Title btn", id="title:btn", on_click=bump("title")),
            "status_bar_view": lambda: Button("Status btn", id="status:btn", on_click=bump("status")),
        },
    )
    h = harness(app)
    h.assert_text("Title btn", "Status btn", "main content")
    assert "Title btn" in h.screen_lines()[0]
    h.click_text("Title btn")
    h.click_text("Status btn")
    assert state == {"title": 1, "status": 1}


def test_config_title_paints_into_the_title_bar_when_no_title_bar_view_is_given():
    app = ShellApp(100, 30, view=lambda: Text("main content"), shell={"config": FULL_CONFIG})
    h = harness(app)
    h.assert_text(SHELL_CONFIG["title"], "main content")
    assert SHELL_CONFIG["title"] in h.screen_lines()[0]


def test_narrow_title_bar_view_owns_the_band_and_config_title_does_not_bleed_through():
    app = ShellApp(
        100,
        30,
        view=lambda: Text("main content"),
        # A `Row` paints only the cells its children take, unlike a bare
        # `Text`, which fills its whole rect and would hide any bleed-through.
        shell={"config": FULL_CONFIG, "title_bar_view": lambda: Row(Text("ab"))},
    )
    h = harness(app)
    h.assert_text("main content")
    assert h.screen_lines()[0].strip() == "ab"


def test_shell_control_shows_hides_and_toggles_the_sidebar_and_bottom_panel():
    app = ShellApp(100, 30, view=lambda: Text("main content"), shell={"config": SHELL_CONFIG})
    h = harness(app)
    h.assert_text("FILES", "ALPHA")

    def settle():
        app.qui.step()
        h.refresh()

    app.shell.set_sidebar_visible(False)
    settle()
    h.assert_not_text("FILES")
    app.shell.toggle_sidebar()
    settle()
    h.assert_text("FILES")
    app.shell.toggle_bottom_panel()
    settle()
    h.assert_not_text("ALPHA")
    app.shell.set_bottom_panel_visible(True)
    settle()
    h.assert_text("ALPHA")


def test_shell_control_switches_panel_and_tab_and_notifies_callbacks():
    events, bottom = [], []
    app = ShellApp(
        100,
        30,
        view=lambda: Text("main content"),
        shell={"config": SHELL_CONFIG, "on_shell_event": events.append, "on_bottom_panel_event": bottom.append},
    )
    h = harness(app)
    app.shell.show_panel("panel:search")
    app.qui.step()
    h.refresh()
    h.assert_text("SEARCH")
    assert any("panel:search" in str(e) for e in events)
    app.shell.show_bottom_tab("bp:b")
    app.qui.step()
    assert any("bp:b" in str(e) for e in bottom)


def test_shell_control_can_be_driven_from_inside_a_callback():
    holder = {}
    app = ShellApp(
        100,
        30,
        view=lambda: Button("Hide sidebar", id="hide", on_click=lambda: holder["app"].shell.set_sidebar_visible(False)),
        shell={"config": SHELL_CONFIG},
    )
    holder["app"] = app
    h = harness(app)
    h.assert_text("FILES")
    h.click_text("Hide sidebar")
    h.refresh()
    h.assert_not_text("FILES")
