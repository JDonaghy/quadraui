"""Black-box coverage for `quadraui.app.MenuBar`/`Menu`/`MenuItem`/
`MenuSeparator`: the `menu_bar` leaf (`quadraui::compose::AppMenu`) built
from these instead of a raw wire dict, with `on_activate(item_id)` firing
from both the in-window dropdown's own activation and a native menu
install's bare `MenuActivated` (the same event either one reports), the
`key_equivalent` shortcut hint painting on the row and also activating its
item on a raw Ctrl/Cmd key press with the dropdown closed, and the
dropdown's own open/focus state round-tripping across renders with nothing
in `view()` echoing it by hand.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_menu_bar_node.py
"""

from quadraui.app import App, Menu, MenuBar, MenuItem, MenuSeparator
from quadraui.testing import harness


def _ui(on_activate=None, *, menus=None):
    if menus is None:
        menus = [
            Menu(
                "&File",
                [
                    MenuItem("Save", id="menu:file:save", key_equivalent="Ctrl+S"),
                    MenuSeparator(),
                    MenuItem("Quit", id="menu:file:quit", enabled=False),
                ],
                id="menu:file",
            ),
        ]
    app = App(60, 20, view=lambda: MenuBar(menus, id="menubar:main", on_activate=on_activate))
    return harness(app)


def _open_first_menu(ui):
    """Focuses the bar (its only Tab stop), parks the cursor on the
    leading item with F10, then opens it -- the keyboard route
    `quadraui::primitives::menu_bar`'s own doc describes."""
    ui.focus("menubar:main")
    ui.press("F10")
    ui.press("Enter")


def test_renders_top_level_label_and_key_equivalent_hint_only_once_open():
    ui = _ui()
    ui.assert_text("File")
    ui.assert_not_text("Save", "Ctrl+S")
    _open_first_menu(ui)
    ui.assert_text("Save", "Ctrl+S", "Quit")


def test_a_raw_ctrl_s_or_cmd_s_folded_the_same_way_fires_on_activate_with_the_dropdown_closed():
    received = []
    ui = _ui(on_activate=received.append)
    ui.assert_not_text("Save")
    ui.press("s", ctrl=True)
    assert received == ["menu:file:save"]
    ui.assert_not_text("Save")  # the dropdown never opened

    received.clear()
    ui.press("s", meta=True)  # Cmd on macOS keyboards
    assert received == ["menu:file:save"], "Cmd folds onto the same Ctrl+S key_equivalent"


def test_f10_then_enter_opens_the_first_menu_and_choosing_an_item_activates_it():
    received = []
    ui = _ui(on_activate=received.append)
    _open_first_menu(ui)
    ui.assert_text("Save")
    ui.press("Enter")  # the dropdown's own cursor starts on "Save"
    assert received == ["menu:file:save"]
    # The activation closes the dropdown -- the same contract a click on
    # a row documents.
    ui.assert_not_text("Save")


def test_disabled_item_does_not_activate():
    received = []
    ui = _ui(on_activate=received.append)
    _open_first_menu(ui)
    ui.click_text("Quit")
    assert received == [], "a disabled item's own click must not activate it"
    ui.click_text("Save")
    assert received == ["menu:file:save"]


def test_view_state_round_trips_with_no_echo_in_view():
    """Opening, then closing with Escape, with nothing in `view()` ever
    reading or writing `AppMenuEvent::Changed` by hand -- `MenuBar` keeps
    that view itself, per bar id, across renders."""
    ui = _ui()
    _open_first_menu(ui)
    ui.assert_text("Save")
    ui.press("Escape")
    ui.assert_not_text("Save")
    ui.assert_text("File")


def test_a_native_menu_activated_event_with_no_appmenu_change_still_fires_on_activate():
    """The event a native menu install (macOS `NSMenu`) reports: a bare
    `UiEvent::MenuActivated`, with no accompanying `AppMenu` view change --
    the shape `AppMenuEvent::into_ui_event`'s own doc says both
    presentations share, so `on_activate` must not require the in-window
    dropdown's own `Changed` event to have run first."""
    received = []
    ui = _ui(on_activate=received.append)
    ui.dispatch({"MenuActivated": "menu:file:save"})
    assert received == ["menu:file:save"]


def test_raw_dict_menu_bar_still_falls_through_to_on_event_unclaimed():
    """A `menu_bar` leaf built from a raw wire dict (no `MenuBar` node)
    is not one `App._dispatch` seeded a view store for, so its `AppMenu`
    events must still reach the app's own `on_event` -- `MenuBar`'s own
    echo must not swallow a menu it never built."""
    from quadraui.app import App as RawApp

    claimed = []

    def view():
        return {"menu_bar": {"id": "bar:main", "items": [{"id": "menu:file", "label": "&File"}]}}

    def on_event(event):
        if "AppMenu" in event:
            claimed.append(event)
            return True
        return False

    app = RawApp(40, 12, view=view, on_event=on_event)
    ui = harness(app)
    ui.focus("bar:main")
    ui.press("F10")
    assert claimed, "an un-seeded menu_bar id's AppMenu event must still reach on_event"
