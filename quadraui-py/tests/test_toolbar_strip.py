"""`ToolbarStrip` is a toolbar *node*: unlike the `Toolbar()` descriptor
helper, a click on one of its buttons reaches the app's `on_click`."""

from quadraui.app import App, Column, Text, ToolbarStrip
from quadraui.testing import harness


def _action(button_id, label, **extra):
    return {"Action": {"id": button_id, "label": label, **extra}}


def _build(on_click):
    buttons = [
        _action("tb:save", "Save"),
        "Separator",
        _action("tb:run", "Run"),
        _action("tb:auto", "Auto", is_active=False),
    ]
    app = App(60, 8, view=lambda: Column(ToolbarStrip(buttons, id="tb", on_click=on_click, size="content"), Text("below")))
    return harness(app)


def test_clicking_a_toolbar_button_calls_on_click_with_its_id():
    seen = []
    ui = _build(lambda button_id, active: seen.append((button_id, active)))
    ui.assert_text("Save", "Run", "Auto")
    ui.find(role="toolbar").button("Run").click()
    assert [s[0] for s in seen] == ["tb:run"]


def test_each_button_reports_its_own_id():
    seen = []
    ui = _build(lambda button_id, active: seen.append(button_id))
    ui.find(role="toolbar").button("Save").click()
    ui.find(role="toolbar").button("Auto").click()
    assert seen == ["tb:save", "tb:auto"]


def test_a_toggle_button_reports_the_state_its_click_flips_it_to():
    seen = []
    ui = _build(lambda button_id, active: seen.append((button_id, active)))
    ui.find(role="toolbar").button("Auto").click()
    assert seen == [("tb:auto", True)]


def test_a_disabled_button_never_reaches_on_click():
    seen = []
    buttons = [_action("tb:off", "Off", enabled=False), _action("tb:on", "On")]
    ui = harness(App(40, 6, view=lambda: ToolbarStrip(buttons, id="tb", on_click=lambda i, a: seen.append(i))))
    ui.click_text("Off")
    ui.click_text("On")
    assert seen == ["tb:on"]


def test_a_toolbar_with_no_on_click_still_paints_and_ignores_clicks():
    ui = harness(App(40, 6, view=lambda: ToolbarStrip([_action("tb:x", "Only")], id="tb")))
    ui.click_text("Only")
    ui.assert_text("Only")


def test_a_callback_may_change_app_state_and_the_next_frame_shows_it():
    state = {"label": "Run"}

    def view():
        return ToolbarStrip([_action("tb:run", state["label"])], id="tb", on_click=lambda i, a: state.update(label="Done"))

    ui = harness(App(40, 6, view=view))
    ui.click_text("Run")
    ui.assert_text("Done")


def test_a_button_inside_a_group_reaches_on_click_and_is_listed_by_the_harness():
    seen = []
    group = {"Group": {"id": "g", "label": "Actions", "exclusive": False, "items": [_action("tb:a", "Alpha"), _action("tb:b", "Beta")]}}
    ui = harness(
        App(50, 6, view=lambda: ToolbarStrip([group, "Separator", _action("tb:c", "Gamma")], id="tb", on_click=lambda i, a: seen.append(i)))
    )
    bar = ui.find(role="toolbar")
    assert bar.button_labels == ["Alpha", "Beta", "Gamma"]
    bar.button("Beta").click()
    bar.button("Gamma").click()
    assert seen == ["tb:b", "tb:c"]


def test_a_child_of_an_exclusive_group_reports_on_group_select_not_on_click():
    selected, clicked = [], []
    group = {"Group": {"id": "view", "exclusive": True, "items": [_action("view:list", "List", is_active=True), _action("view:grid", "Grid")]}}
    ui = harness(
        App(
            40,
            6,
            view=lambda: ToolbarStrip(
                [group],
                id="tb",
                on_click=lambda i, a: clicked.append(i),
                on_group_select=lambda g, i: selected.append((g, i)),
            ),
        )
    )
    ui.find(role="toolbar").button("Grid").click()
    assert selected == [("view", "view:grid")]
    assert clicked == []


def test_valign_button_padding_and_button_height_reach_the_wire_payload_and_still_click():
    # All three are native-pixel-only (see `ToolbarStrip`'s own doc) and
    # so have no visible effect on the TUI harness; this just proves
    # they round-trip onto the wire without breaking the strip's own
    # paint/click behaviour.
    seen = []
    buttons = [_action("tb:save", "Save"), "Separator", _action("tb:run", "Run")]
    ui = harness(
        App(
            60,
            8,
            view=lambda: ToolbarStrip(
                buttons,
                id="tb",
                on_click=lambda button_id, active: seen.append(button_id),
                valign="Center",
                button_padding=4,
                button_height=20,
            ),
        )
    )
    ui.assert_text("Save", "Run")
    ui.find(role="toolbar").button("Run").click()
    assert seen == ["tb:run"]


def test_a_strip_too_narrow_for_its_buttons_shows_an_overflow_chevron_that_reports_on_overflow():
    overflowed = []
    buttons = [_action("tb:one", "First button"), _action("tb:two", "Second button"), _action("tb:three", "Third button")]
    ui = harness(App(24, 6, view=lambda: ToolbarStrip(buttons, id="tb", overflow="Menu", on_overflow=lambda i: overflowed.append(i))))
    ui.assert_not_text("Third button")
    ui.click_text("»")
    assert len(overflowed) == 1


def _menu_button(button_id, label, **extra):
    return {"MenuButton": {"id": button_id, "label": label, "menu": [], **extra}}


def test_clicking_a_menu_button_calls_on_menu_with_its_id_and_anchor_rect():
    seen = []
    ui = harness(
        App(
            40,
            6,
            view=lambda: ToolbarStrip([_menu_button("tb:sort", "Sort")], id="tb", on_menu=lambda i, rect: seen.append((i, rect))),
        )
    )
    ui.click_text("Sort")
    assert len(seen) == 1
    button_id, rect = seen[0]
    assert button_id == "tb:sort"
    # `rect` is the pill's own painted bounds, surface-absolute -- the
    # same shape `show_overlay`'s own anchor argument takes.
    assert set(rect) == {"x", "y", "width", "height"}
    assert rect["width"] > 0
    assert rect["height"] > 0


def test_on_menu_written_before_rect_existed_still_works_with_just_the_id():
    seen = []
    ui = harness(
        App(40, 6, view=lambda: ToolbarStrip([_menu_button("tb:sort", "Sort")], id="tb", on_menu=lambda i: seen.append(i)))
    )
    ui.click_text("Sort")
    assert seen == ["tb:sort"]


def test_the_overflow_chevrons_anchor_rect_also_reaches_an_on_overflow_that_asks_for_it():
    seen = []
    buttons = [_action("tb:one", "First button"), _action("tb:two", "Second button"), _action("tb:three", "Third button")]
    ui = harness(
        App(
            24,
            6,
            view=lambda: ToolbarStrip(buttons, id="tb", overflow="Menu", on_overflow=lambda i, rect: seen.append((i, rect))),
        )
    )
    ui.click_text("»")
    assert len(seen) == 1
    _id, rect = seen[0]
    assert set(rect) == {"x", "y", "width", "height"}
    assert rect["width"] > 0
    assert rect["height"] > 0


def test_on_overflow_hidden_names_the_dropped_buttons_in_bar_order():
    seen = []
    buttons = [_action("tb:one", "First button"), _action("tb:two", "Second button"), _action("tb:three", "Third button")]
    ui = harness(
        App(
            24,
            6,
            view=lambda: ToolbarStrip(
                buttons, id="tb", overflow="Menu", on_overflow=lambda i, rect, hidden: seen.append(hidden)
            ),
        )
    )
    ui.click_text("»")
    assert len(seen) == 1
    assert seen[0] == ["tb:two", "tb:three"]


def test_on_overflow_written_before_hidden_existed_still_works_with_id_and_rect():
    seen = []
    buttons = [_action("tb:one", "First button"), _action("tb:two", "Second button"), _action("tb:three", "Third button")]
    ui = harness(
        App(24, 6, view=lambda: ToolbarStrip(buttons, id="tb", overflow="Menu", on_overflow=lambda i, rect: seen.append(i)))
    )
    ui.click_text("»")
    assert seen == ["quadraui:toolbar-overflow"]


def test_overflow_priorities_decides_which_button_the_menu_ladder_drops():
    seen = []
    buttons = [_action("tb:one", "First button"), _action("tb:two", "Second button"), _action("tb:three", "Third button")]
    ui = harness(
        App(
            24,
            6,
            view=lambda: ToolbarStrip(
                buttons,
                id="tb",
                overflow="Menu",
                overflow_priorities=[{"id": "tb:one", "priority": -1}],
                on_overflow=lambda i, rect, hidden: seen.append(hidden),
            ),
        )
    )
    # With no override the default trailing-drops-first tie-break drops
    # "Second button"/"Third button" (see the previous test); pinning
    # "tb:one" below them must make it the one dropped instead.
    ui.assert_not_text("First button")
    ui.click_text("»")
    assert len(seen) == 1
    assert "tb:one" in seen[0]
