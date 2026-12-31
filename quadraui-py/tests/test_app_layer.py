"""Unit tests for `quadraui.app`: id auto-assignment stability across
re-render, callback dispatch (`Tree`, `Table`, `Tabs`, `Button`, `Form`
and its field builders, and the standalone leaves that reuse `Form`'s
own event shape), component state survival, and redraw-on-mutation -- the
four properties the app layer's own module doc promises (Nodes /
Callbacks / Components / Redraw), which `examples/file_manager_app.py`
relies on wholesale -- plus `App.confirm`/`.alert`, which it does not.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_layer.py
"""

import asyncio

import pytest

from quadraui import UnknownKeyError, VersionMismatchError
from quadraui.app import (
    App,
    Button,
    Checkbox,
    Column,
    ComboBox,
    Component,
    Form,
    List,
    NumberField,
    Password,
    PasswordField,
    RadioField,
    Select,
    SelectField,
    SidebarPanel,
    Slider,
    SliderField,
    Split,
    StatusBar,
    Table,
    Tabs,
    Tab,
    Text,
    TextArea,
    TextAreaField,
    TextDisplay,
    TextInputField,
    ToggleField,
    Toolbar,
    Tree,
    key_name,
)
from quadraui.app import runtime as _runtime


_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def _key_event(key):
    return {"KeyPressed": {"key": key, "modifiers": _NO_MODS, "repeat": False}}


# --- id auto-assignment -------------------------------------------------


def test_auto_assigned_ids_are_stable_across_rerender_at_the_same_position():
    """A node with a callback but no explicit `id=` exposes its resolved
    auto-id through the registry; re-rendering at the same tree position
    (nothing before `Button` in the tree ever changes shape here) must
    resolve to that same id every time, or a callback registered against
    the first render's id would go stale the moment the second render's
    event needs to look it up."""
    calls = []

    def view():
        return Button("Save", on_click=lambda: calls.append(1))

    app = App(20, 5, view=view)
    ids_before = set(app._registry.keys())
    assert app.screen_contains("Save")
    app.step()
    ids_after = set(app._registry.keys())
    assert ids_before == ids_after
    assert len(ids_before) == 1


def test_auto_ids_differ_by_structural_position():
    def view():
        return Column(
            Button("A", on_click=lambda: None),
            Button("B", on_click=lambda: None),
        )

    app = App(20, 5, view=view)
    assert app.screen_contains("A")
    ids = sorted(app._registry.keys())
    assert len(ids) == 2
    assert ids[0] != ids[1]


def test_id_bearing_node_constructors_all_accept_an_omitted_id():
    """Every constructor the reviewer flagged as still requiring `id=`
    (`Split`, `SidebarPanel`, `Tabs`, `Tree`, `Table`, `StatusBar`,
    `TextDisplay`) must build without one -- the issue's own worked
    example (`Tree(rows, on_activate=...)`) previously raised `TypeError`
    for exactly this reason. `Toolbar` is checked separately below: it
    returns a raw dict rather than a `Node`, so it never reaches `_walk`'s
    own auto-id."""

    def view():
        tree = Tree([], on_activate=lambda path: None)
        table = Table([], [])
        lst = List([], on_select=lambda idx: None)
        status = StatusBar([], [])
        text = TextDisplay([])
        tabs = Tabs([Tab(text, title="one")])
        panel = SidebarPanel(Column(tree, table, lst, status, tabs))
        return Split(panel, text)

    app = App(20, 5, view=view)
    assert app._render() is not None


def test_auto_ids_from_node_constructors_are_stable_across_rerender():
    """The same stability guarantee `test_auto_assigned_ids_are_stable_across_rerender_at_the_same_position`
    proves for `Button` holds for every other id-bearing constructor too,
    since they all resolve through the same `_walk`-driven auto-id."""

    def view():
        return Split(
            Tree([], on_click=lambda path, button: None),
            Table([], [], on_select=lambda idx: None),
        )

    app = App(20, 5, view=view)
    ids_before = sorted(app._registry.keys())
    app.step()
    ids_after = sorted(app._registry.keys())
    assert ids_before == ids_after
    assert len(ids_before) == 2


def test_toolbar_without_an_explicit_id_still_builds_a_wire_dict():
    """`Toolbar` falls back to its own call-order counter (it never passes
    through `Node`/`_walk`), but omitting `id=` must still produce a
    well-formed `Toolbar` rather than raising."""
    toolbar = Toolbar(buttons=[{"Action": {"id": "a", "label": "Go"}}])
    assert isinstance(toolbar["id"], str)
    assert toolbar["buttons"] == [{"Action": {"id": "a", "label": "Go"}}]

    other = Toolbar(buttons=[])
    assert other["id"] != toolbar["id"]


# --- callback dispatch ---------------------------------------------------


def test_tree_row_click_and_toggle_expand_dispatch_to_their_own_callback():
    clicked = []
    toggled = []

    def view():
        return Tree(
            rows=[{"path": [0], "indent": 0, "icon": None, "text": {"spans": []}, "badge": None, "is_expanded": False}],
            id="t:tree",
            on_click=lambda path, button: clicked.append((path, button)),
            on_toggle_expand=lambda path: toggled.append(path),
        )

    app = App(20, 5, view=view)
    app.push_event({"Tree": ["t:tree", {"RowClicked": {"path": [0], "button": "Left", "modifiers": _NO_MODS}}]})
    app.step()
    assert clicked == [([0], "Left")]
    assert toggled == []

    app.push_event({"Tree": ["t:tree", {"RowToggleExpand": {"path": [0]}}]})
    app.step()
    assert toggled == [[0]]


def test_tree_row_action_dispatches_to_on_row_action_not_on_click_or_on_toggle_expand():
    clicked = []
    toggled = []
    acted = []

    def view():
        return Tree(
            rows=[
                {
                    "path": [0],
                    "indent": 0,
                    "icon": None,
                    "text": {"spans": [{"text": "alpha"}]},
                    "badge": None,
                    "is_expanded": False,
                }
            ],
            row_actions=[
                {
                    "path": [0],
                    "actions": [{"id": "pin", "icon": {"glyph": "p", "fallback": "PIN"}, "visibility": "Always"}],
                }
            ],
            id="t:tree",
            on_click=lambda path, button: clicked.append((path, button)),
            on_toggle_expand=lambda path: toggled.append(path),
            on_row_action=lambda path, action_id: acted.append((path, action_id)),
        )

    app = App(20, 5, view=view)
    app.step()
    # The action paints from the `row_action_tree` wire kind and the real
    # hit-test resolves a press on it to `RowAction`.
    _click_text(app, "PIN")
    assert acted == [([0], "pin")]
    assert clicked == []
    assert toggled == []


def test_table_row_double_clicked_dispatches_on_activate_not_on_select():
    activated = []
    selected = []

    def view():
        return Table(
            columns=[{"title": "Name", "width": {"Flex": 1.0}, "align": "Left"}],
            rows=[{"cells": [{"spans": [{"text": "a", "fg": None, "bg": None}]}]}],
            id="t:grid",
            on_activate=lambda idx: activated.append(idx),
            on_select=lambda idx: selected.append(idx),
        )

    app = App(20, 5, view=view)
    app.push_event({"DataTable": ["t:grid", {"RowSelected": {"idx": 0}}]})
    app.step()
    assert selected == [0]
    assert activated == []

    app.push_event({"DataTable": ["t:grid", {"RowDoubleClicked": {"idx": 0}}]})
    app.step()
    assert activated == [0]


def test_list_selection_changed_dispatches_on_select_not_on_activate():
    selected = []
    activated = []

    def view():
        return List(
            items=[{"text": {"spans": [{"text": "a", "fg": None, "bg": None}]}}],
            id="t:list",
            on_select=lambda idx: selected.append(idx),
            on_activate=lambda idx: activated.append(idx),
        )

    app = App(20, 5, view=view)
    app.push_event({"List": ["t:list", {"SelectionChanged": {"idx": 0}}]})
    app.step()
    assert selected == [0]
    assert activated == []


def test_list_item_double_clicked_and_item_activated_both_dispatch_on_activate():
    """`on_activate` fires on either the mouse `ItemDoubleClicked` or the
    keyboard `ItemActivated` -- the same "open this row" pairing `Table`'s
    own `on_activate` documents."""
    activated = []

    def view():
        return List(
            items=[{"text": {"spans": [{"text": "a", "fg": None, "bg": None}]}}],
            id="t:list",
            on_activate=lambda idx: activated.append(idx),
        )

    app = App(20, 5, view=view)
    app.push_event({"List": ["t:list", {"ItemDoubleClicked": {"idx": 0}}]})
    app.step()
    assert activated == [0]

    app.push_event({"List": ["t:list", {"ItemActivated": {"idx": 0}}]})
    app.step()
    assert activated == [0, 0]


def test_list_without_selected_defaults_selected_idx_to_zero():
    def view():
        return List(items=[], id="t:list")

    app = App(20, 5, view=view)
    wire = app._render()
    assert wire["list"]["selected_idx"] == 0


def test_list_selected_title_and_bordered_reach_the_payload_when_passed():
    def view():
        return List(
            items=[],
            id="t:list",
            selected=2,
            title={"spans": [{"text": "Files", "fg": None, "bg": None}]},
            bordered=True,
        )

    app = App(20, 5, view=view)
    payload = app._render()["list"]
    assert payload["selected_idx"] == 2
    assert payload["title"] == {"spans": [{"text": "Files", "fg": None, "bg": None}]}
    assert payload["bordered"] is True


def test_list_title_and_bordered_are_omitted_when_not_passed():
    def view():
        return List(items=[], id="t:list")

    app = App(20, 5, view=view)
    payload = app._render()["list"]
    assert "title" not in payload
    assert "bordered" not in payload


def test_list_key_pressed_falls_through_to_on_event():
    """A focus-scoped `{"List": [id, {"KeyPressed": ...}]}` is not one of
    `List`'s own callback variants (`SelectionChanged`/`ItemDoubleClicked`/
    `ItemActivated`), so it must still reach the global `on_event` escape
    hatch rather than being silently swallowed."""
    fallen_through = []

    def view():
        return List(items=[], id="t:list", on_select=lambda idx: None)

    app = App(20, 5, view=view, on_event=lambda event: fallen_through.append(event))
    # `ListViewEvent::KeyPressed` carries a plain string key, unlike the
    # top-level `{"KeyPressed": {"key": {...}, ...}}` shape -- see
    # `quadraui.wire.ListViewEvent`'s own `_KeyPressedStrPayload`.
    app.push_event({"List": ["t:list", {"KeyPressed": {"key": "j", "modifiers": _NO_MODS}}]})
    app.step()
    assert len(fallen_through) == 1
    widget_id, activation = fallen_through[0]["List"]
    assert widget_id == "t:list"
    assert activation == {"KeyPressed": {"key": "j", "modifiers": _NO_MODS}}


def test_list_selection_changed_with_no_on_select_falls_through_to_on_event():
    fallen_through = []

    def view():
        return List(items=[], id="t:list")

    app = App(20, 5, view=view, on_event=lambda event: fallen_through.append(event))
    app.push_event({"List": ["t:list", {"SelectionChanged": {"idx": 0}}]})
    app.step()
    assert len(fallen_through) == 1
    widget_id, activation = fallen_through[0]["List"]
    assert widget_id == "t:list"
    assert activation == {"SelectionChanged": {"idx": 0}}


def test_tabs_closed_dispatches_on_close_with_the_index():
    closed = []

    def view():
        return Tabs(
            tabs=[Tab(TextDisplay([], id="t:c0"), title="one")],
            id="t:tabs",
            on_close=lambda idx: closed.append(idx),
        )

    app = App(20, 5, view=view)
    app.push_event({"TabBar": ["t:tabs", {"TabClosed": {"index": 0}}]})
    app.step()
    assert closed == [0]


def test_tabs_right_segment_click_dispatches_on_button_click_and_leaves_tabs_alone():
    clicked = []
    activated = []
    closed = []

    def view():
        return Tabs(
            tabs=[Tab(TextDisplay([], id="t:c0"), title="one")],
            id="t:tabs",
            right_segments=[{"id": "t:tabs:add", "text": "+", "width_cells": 1}],
            on_button_click=clicked.append,
            on_activate=activated.append,
            on_close=closed.append,
        )

    app = App(20, 5, view=view)
    _click_text(app, "+")
    assert clicked == ["t:tabs:add"]
    assert activated == [], "a right-segment click must not also activate a tab"
    assert closed == [], "a right-segment click must not also close a tab"


def _click_at(app, x=0.0, y=0.0):
    """Pushes a `MouseDown` at `(x, y)` -- the real `InteractionEngine` hit-
    tests it against whatever actually painted there and resolves it to the
    semantic event this layer's own callback dispatch reads; a test never
    invents that resolution by hand (there is no way to name a correct hit
    from Python -- only the Rust-side layout knows what it painted where)."""
    app.push_event({"MouseDown": {"button": "Left", "position": {"x": x, "y": y}, "modifiers": {}}})
    app.step()


def test_button_on_click_fires_on_a_hit_tested_mouse_down():
    clicks = []

    def view():
        return Button("Save", id="t:save", on_click=lambda: clicks.append(1))

    app = App(20, 5, view=view)
    _click_at(app)
    assert clicks == [1]


def test_button_on_click_fires_on_enter_while_focused():
    clicks = []

    def view():
        return Button("Save", id="t:save", on_click=lambda: clicks.append(1), focused=True)

    app = App(20, 5, view=view)
    app.push_event({"FocusChanged": "t:save"})
    app.step()
    app.push_event(_key_event({"Named": "Enter"}))
    app.step()
    assert clicks == [1]


def test_button_on_click_fires_on_enter_after_a_click_moved_real_focus_to_it():
    # A click leaves the *backend's* own focus on the button, not just this
    # layer's `_focused_id`, so the Enter that follows resolves to the
    # button's semantic `ButtonActivated` instead of a raw `KeyPressed`.
    # Both routes must reach the same `on_click`.
    clicks = []
    fallback = []

    def view():
        return Button("Save", id="t:save", on_click=lambda: clicks.append(1))

    app = App(20, 5, view=view, on_event=lambda event: fallback.append(event))
    _click_at(app)
    assert clicks == [1], "the click itself must fire on_click exactly once"
    assert not any("ButtonActivated" in event for event in fallback), (
        "a button's own activation must never reach the on_event escape hatch"
    )

    app.push_event(_key_event({"Named": "Enter"}))
    app.step()
    assert clicks == [1, 1], "Enter on the clicked (and so really focused) button must fire too"


def test_unmatched_event_falls_through_to_on_event():
    seen = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(20, 5, view=view, on_event=lambda event: seen.append(event))
    app.push_event(_key_event({"Named": "Down"}))
    app.step()
    assert len(seen) == 1
    assert key_name(seen[0]) == "Down"


# --- Form / typed field builders -------------------------------------------


def _form_event(field_id, variant, payload):
    """A `{"Form": [widget_id, {variant: payload}]}` event -- the same
    shape a real `Form`-embedded field or a standalone leaf reusing it
    produces (see `_FORM_FIELD_EVENT_MAP`'s own doc on why dispatch keys
    off `payload["id"]`, not the wrapper's `widget_id`); the wrapper id
    below is deliberately *not* `field_id`, to prove dispatch really does
    key off the payload."""
    return {"Form": ["t:wrapper", {variant: {"id": field_id, **payload}}]}


def test_toggle_field_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Form([ToggleField(True, id="f:wrap", on_change=lambda v: seen.append(v))], id="t:form")

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:wrap", "ToggleChanged", {"value": False}))
    app.step()
    assert seen == [False]


def test_checkbox_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Checkbox(True, id="t:cb", on_change=lambda v: seen.append(v))

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:cb", "ToggleChanged", {"value": False}))
    app.step()
    assert seen == [False]


def test_checkbox_on_change_fires_on_a_real_hit_tested_click():
    """End-to-end, through the real engine's own hit-test and semantic
    dispatch -- not a hand-built `Form` event -- the same way
    `test_button_on_click_fires_on_a_hit_tested_mouse_down` proves
    `Button`'s own wiring."""
    seen = []

    def view():
        return Checkbox(True, id="t:cb", on_change=lambda v: seen.append(v))

    app = App(20, 5, view=view)
    _click_at(app)
    assert seen == [False]


def test_text_input_field_on_change_and_on_submit_fire_separately():
    changed = []
    submitted = []

    def view():
        return Form(
            [
                TextInputField(
                    "hi",
                    id="f:name",
                    on_change=lambda v: changed.append(v),
                    on_submit=lambda v: submitted.append(v),
                )
            ],
            id="t:form",
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:name", "TextInputChanged", {"value": "hi!"}))
    app.step()
    assert changed == ["hi!"]
    assert submitted == []

    app.push_event(_form_event("f:name", "TextInputCommitted", {"value": "hi!"}))
    app.step()
    assert submitted == ["hi!"]
    assert changed == ["hi!"], "a commit must not also re-fire on_change"


def test_slider_field_on_change_fires_with_the_new_value():
    # Hand-feeds the `SliderChanged` payload to pin the dispatch wiring; it
    # does not prove the engine emits one for a real drag/arrow key on a
    # `Form`-embedded slider -- see `SliderField`'s own doc for that gap.
    seen = []

    def view():
        return Form([SliderField(5.0, 0.0, 10.0, id="f:vol", on_change=lambda v: seen.append(v))], id="t:form")

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:vol", "SliderChanged", {"value": 7.5}))
    app.step()
    assert seen == [7.5]


def test_slider_leaf_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Slider(5.0, 0.0, 10.0, id="t:vol", on_change=lambda v: seen.append(v))

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:vol", "SliderChanged", {"value": 2.5}))
    app.step()
    assert seen == [2.5]


def test_select_field_on_change_fires_with_the_new_index():
    seen = []

    def view():
        return Form(
            [SelectField(["a", "b", "c"], 0, id="f:theme", on_change=lambda idx: seen.append(idx))], id="t:form"
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:theme", "DropdownChanged", {"selected_idx": 2}))
    app.step()
    assert seen == [2]


def test_select_leaf_on_change_fires_with_the_new_index():
    seen = []

    def view():
        return Select(["a", "b", "c"], id="t:theme", on_change=lambda idx: seen.append(idx))

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:theme", "DropdownChanged", {"selected_idx": 1}))
    app.step()
    assert seen == [1]


def test_radio_field_on_change_fires_with_the_selected_index():
    seen = []

    def view():
        return Form(
            [RadioField(["SQLite", "Postgres", "MySQL"], 1, id="f:type", on_change=lambda idx: seen.append(idx))],
            id="t:form",
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:type", "RadioChanged", {"selected": 2}))
    app.step()
    assert seen == [2]


def test_number_field_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Form(
            [NumberField(10.0, 1.0, 65535.0, id="f:port", on_change=lambda v: seen.append(v))], id="t:form"
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:port", "NumberChanged", {"value": 5432.0}))
    app.step()
    assert seen == [5432.0]


def test_combo_box_leaf_fires_on_text_change_on_commit_and_on_cancel():
    text_changes = []
    commits = []
    cancels = []

    def view():
        return ComboBox(
            ["Apple", "Apricot", "Banana"],
            "",
            id="t:fruit",
            on_text_change=lambda text: text_changes.append(text),
            on_commit=lambda value: commits.append(value),
            on_cancel=lambda: cancels.append(1),
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:fruit", "ComboBoxTextChanged", {"value": "ap"}))
    app.step()
    app.push_event(_form_event("t:fruit", "ComboBoxCommitted", {"value": "Apricot"}))
    app.step()
    app.push_event(_form_event("t:fruit", "ComboBoxCancelled", {}))
    app.step()

    assert text_changes == ["ap"]
    assert commits == ["Apricot"]
    assert cancels == [1]


def test_combo_box_opens_on_a_real_click_once_the_app_applies_its_controlled_state_and_commit_closes_it():
    """Unlike `DropdownField`/`Select`, `ComboBox` is a controlled
    component: the widget only reads `open`/`text`, so this view feeds
    them back from `on_text_change`/`on_commit` the way the builder's own
    docstring requires. A `push_event` of a synthetic `FormEvent` (as
    `test_combo_box_leaf_fires_on_text_change_on_commit_and_on_cancel`
    above does) wouldn't prove the builder's payload actually decodes and
    routes through a real click -- this drives the field with
    `_click_text` instead. The initial text "ap" filters to
    "Apple"/"Apricot" (not "Banana") so the field itself has a unique
    lowercase string to click that never collides with a dropdown row's
    own capitalised label."""
    state = {"text": "ap", "open": False}
    commits = []

    def on_text_change(value):
        state.update(text=value, open=True)

    def on_commit(value):
        state.update(text=value, open=False)
        commits.append(value)

    def view():
        return Column(
            ComboBox(
                ["Apple", "Apricot", "Banana"],
                state["text"],
                id="t:fruit",
                open=state["open"],
                on_text_change=on_text_change,
                on_commit=on_commit,
            ),
            Text("below", id="t:below"),
        )

    app = App(40, 10, view=view)
    app.step()

    below_row_before, _ = _locate_text(app, "below")
    assert "Apricot" not in app.screen(), "the closed list's other options are not painted yet"

    _click_text(app, "ap")
    assert _locate_text(app, "below")[0] == below_row_before, "the row below must not move once the popup opens"
    assert "Apricot" in app.screen(), "applying ComboBoxTextChanged's open=True paints the filtered options over the content below"

    _click_text(app, "Apple")
    assert commits == ["Apple"]
    assert state["text"] == "Apple"
    assert _locate_text(app, "below")[0] == below_row_before, "the row below must still not have moved"
    assert "Apricot" not in app.screen(), "picking an option closes the list again"


def test_password_field_on_change_and_on_submit_fire_separately():
    changed = []
    submitted = []

    def view():
        return Form(
            [
                PasswordField(
                    "secret",
                    id="f:pw",
                    on_change=lambda v: changed.append(v),
                    on_submit=lambda v: submitted.append(v),
                )
            ],
            id="t:form",
        )

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:pw", "TextInputChanged", {"value": "secret!"}))
    app.step()
    assert changed == ["secret!"]

    app.push_event(_form_event("f:pw", "TextInputCommitted", {"value": "secret!"}))
    app.step()
    assert submitted == ["secret!"]


def test_password_leaf_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Password("secret", id="t:pw", on_change=lambda v: seen.append(v))

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:pw", "TextInputChanged", {"value": "secret!"}))
    app.step()
    assert seen == ["secret!"]


def test_text_area_field_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return Form([TextAreaField("line1", id="f:notes", on_change=lambda v: seen.append(v))], id="t:form")

    app = App(20, 5, view=view)
    app.push_event(_form_event("f:notes", "TextInputChanged", {"value": "line1\nline2"}))
    app.step()
    assert seen == ["line1\nline2"]


def test_text_area_leaf_on_change_fires_with_the_new_value():
    seen = []

    def view():
        return TextArea("line1", id="t:notes", on_change=lambda v: seen.append(v))

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:notes", "TextInputChanged", {"value": "line1\nline2"}))
    app.step()
    assert seen == ["line1\nline2"]


def test_form_field_callbacks_are_registered_under_the_fields_own_id_not_forms():
    """`FormEvent`'s own `id` is the field's, never the wrapping `Form`'s
    (see `quadraui::primitives::form::FormEvent`'s own doc) -- so a field's
    `on_change` must be looked up by its own id, and a payload naming the
    `Form`'s id instead must not accidentally match it."""
    seen = []

    def view():
        return Form([ToggleField(True, id="f:toggle", on_change=lambda v: seen.append(v))], id="t:form")

    app = App(20, 5, view=view)
    app.push_event(_form_event("t:form", "ToggleChanged", {"value": False}))
    app.step()
    assert seen == [], "the Form's own id must not be mistaken for the field's"


def test_form_fields_resolve_auto_ids_from_their_position_under_fields():
    def view():
        return Form(
            [ToggleField(True, on_change=lambda v: None), ToggleField(False, on_change=lambda v: None)],
            id="t:form",
        )

    app = App(20, 5, view=view)
    rendered_ids = [field["id"] for field in app._render()["form"]["fields"]]
    assert len(rendered_ids) == 2
    assert rendered_ids[0] != rendered_ids[1]
    assert set(rendered_ids) <= set(app._registry.keys())


def test_form_builds_a_well_formed_form_descriptor_with_every_field_kind():
    form_node = Form(
        [
            ToggleField(True, id="f:toggle", label="Word wrap"),
            TextInputField("hi", id="f:text", label="Name", placeholder="type a name"),
            SliderField(5.0, 0.0, 10.0, id="f:slider", step=0.5, label="Vol"),
            SelectField(["a", "b"], 1, id="f:select", label="Theme"),
            PasswordField("pw", id="f:pw", label="Password", mask_char="*"),
            TextAreaField("line1", id="f:area", label="Notes", visible_rows=4),
            RadioField(["SQLite", "Postgres"], 1, id="f:radio", label="Type", inline=True),
            NumberField(5432.0, 1.0, 65535.0, id="f:number", label="Port", step=1.0, precision=0),
        ],
        id="t:form",
        has_focus=True,
    )
    app = App(80, 20, view=lambda: form_node)
    descriptor = app._render()["form"]
    assert descriptor["id"] == "t:form"
    assert descriptor["has_focus"] is True
    fields_by_id = {field["id"]: field for field in descriptor["fields"]}
    assert fields_by_id["f:toggle"]["kind"] == {"Toggle": {"value": True}}
    assert fields_by_id["f:text"]["kind"] == {"TextInput": {"value": "hi", "placeholder": "type a name"}}
    assert fields_by_id["f:slider"]["kind"] == {"Slider": {"value": 5.0, "min": 0.0, "max": 10.0, "step": 0.5}}
    assert fields_by_id["f:select"]["kind"]["Dropdown"]["selected_idx"] == 1
    assert fields_by_id["f:pw"]["kind"] == {"PasswordInput": {"value": "pw", "placeholder": "", "mask_char": "*"}}
    assert fields_by_id["f:area"]["kind"] == {"TextArea": {"value": "line1", "placeholder": "", "visible_rows": 4}}
    assert fields_by_id["f:toggle"]["label"] == {"spans": [{"text": "Word wrap", "fg": None, "bg": None}]}
    radio_kind = fields_by_id["f:radio"]["kind"]["RadioGroup"]
    assert radio_kind["id"] == "f:radio"
    assert radio_kind["selected"] == 1
    assert radio_kind["inline"] is True
    assert [opt["label"] for opt in radio_kind["options"]] == ["SQLite", "Postgres"]
    assert radio_kind["options"][0]["id"] == "f:radio:option:0"
    number_kind = fields_by_id["f:number"]["kind"]["NumberInput"]
    assert number_kind == {
        "id": "f:number",
        "value": 5432.0,
        "min": 1.0,
        "max": 65535.0,
        "step": 1.0,
        "precision": 0,
    }


def test_form_field_event_with_no_matching_callback_falls_through_to_on_event():
    fallback = []

    def view():
        return Form([ToggleField(True, id="f:toggle")], id="t:form")

    app = App(20, 5, view=view, on_event=lambda event: fallback.append(event))
    app.push_event(_form_event("f:toggle", "ToggleChanged", {"value": False}))
    app.step()
    assert len(fallback) == 1
    assert "Form" in fallback[0]


# --- confirm / alert ---------------------------------------------------------


def _locate_text(app, needle):
    """Scans the plain-text `screen()` dump for `needle` and returns the
    `(row, col)` of its first occurrence -- no bounds/position pymethod is
    exposed to Python, so this is the black-box way to turn a painted
    label into click coordinates (same technique `test_extra_primitives.py`'s
    own `_locate` uses)."""
    for row, line in enumerate(app.screen().splitlines()):
        col = line.find(needle)
        if col != -1:
            return row, col
    raise AssertionError(f"{needle!r} not found on screen")


def _click_text(app, needle):
    row, col = _locate_text(app, needle)
    app.push_event(
        {"MouseDown": {"button": "Left", "position": {"x": col + 0.5, "y": row}, "modifiers": {}}}
    )
    app.step()


def _confirm_buttons():
    return [
        {"id": "save", "label": "Save", "is_default": True},
        {"id": "discard", "label": "Discard"},
        {"id": "cancel", "label": "Cancel", "is_cancel": True},
    ]


def test_confirm_resolves_on_resolve_from_a_sync_click():
    """The delete-confirmation shape a plain (non-`async def`) `on_click`
    uses: `on_resolve` is called with the clicked button's id, no asyncio
    loop required. 40x20 (not the 20x5 every other test in this file
    uses) so `_click_text`'s nudge matches the known-good one
    `test_extra_primitives.py`'s own dialog-button click test proved
    against that same viewport size."""
    resolved = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons(), on_resolve=resolved.append)
    app.step()
    assert app.screen_contains("Save")

    _click_text(app, "Discard")
    assert resolved == ["discard"]
    assert not app.screen_contains("Save")


def test_confirm_on_resolve_resolves_the_default_button_on_enter():
    resolved = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(20, 5, view=view)
    app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons(), on_resolve=resolved.append)
    app.step()
    app.push_event(_key_event({"Named": "Enter"}))
    app.step()
    assert resolved == ["save"]


def test_confirm_on_resolve_resolves_the_cancel_button_on_escape():
    resolved = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(20, 5, view=view)
    app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons(), on_resolve=resolved.append)
    app.step()
    app.push_event(_key_event({"Named": "Escape"}))
    app.step()
    assert resolved == ["cancel"]


def test_alert_default_button_id_and_label_are_overridable():
    resolved = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    app.alert("Heads up", "Something happened.", id="dismiss", label="Got it", on_resolve=resolved.append)
    app.step()
    assert app.screen_contains("Got it")

    _click_text(app, "Got it")
    assert resolved == ["dismiss"]


def test_a_message_dialog_resolved_with_no_pending_confirm_falls_through_to_on_event():
    """A dialog opened through the lower-level
    `actions.show_overlay("message_dialog", ...)` escape hatch directly, not
    through `confirm`/`alert`: its resolution must not be swallowed by
    `_dispatch_message_dialog_resolved`."""
    fallback = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(20, 5, view=view, on_event=lambda event: fallback.append(event))
    app.actions.show_overlay(
        "message_dialog",
        {"title": "Title", "body": "Body", "buttons": [{"id": "ok", "label": "OK", "is_default": True}]},
    )
    app.step()
    app.push_event(_key_event({"Named": "Enter"}))
    app.step()
    assert fallback == [{"MessageDialogResolved": "ok"}]


@pytest.mark.asyncio
async def test_confirm_without_on_resolve_returns_an_awaitable_future_under_asyncio():
    """The `quadraui.aio` half of the contract: with `on_resolve` omitted,
    `confirm` returns a future an `async def` handler can `await` directly
    to get the clicked button's id, needing only a running asyncio loop
    (no `app.run_async()`/real event-loop drive required -- `step()` is
    still called by hand, exactly like every synchronous test above)."""

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    pending = app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons())
    assert isinstance(pending, asyncio.Future)
    app.step()
    assert app.screen_contains("Save")

    _click_text(app, "Discard")
    assert await pending == "discard"


@pytest.mark.asyncio
async def test_confirm_on_resolve_async_def_is_scheduled_as_a_task():
    """`on_resolve` may itself be `async def`: `App.confirm` schedules it
    through `quadraui.aio.schedule_callback` rather than calling it
    directly (which would just hand back an unawaited coroutine), so its
    body still runs -- to completion, including whatever it does after its
    own `await` -- under the currently running loop."""
    resolved = []

    async def on_resolve(button_id):
        await asyncio.sleep(0)
        resolved.append(button_id)

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons(), on_resolve=on_resolve)
    app.step()

    _click_text(app, "Discard")
    for _ in range(50):
        if resolved:
            break
        await asyncio.sleep(0.01)
    assert resolved == ["discard"]


def test_confirm_with_on_resolve_opened_from_inside_a_button_on_click():
    """The issue's own headline shape: a delete `Button.on_click` opens a
    `confirm(..., on_resolve=...)` dialog, i.e. `confirm` is called from
    inside a dispatched callback -- while `step()`'s `guarded` closure still
    holds the `QuiApp` cell mutably borrowed -- rather than from top-level
    script code like every other test above. `App.__init__` hoists
    `self.qui.waker()` out of `confirm` for exactly this: a `waker()` call
    made here instead would try to take a second, shared borrow of that
    same cell and raise `RuntimeError: Already borrowed`."""
    resolved = []

    def on_delete_clicked():
        app.confirm("Delete?", "Delete this item?", _confirm_buttons(), on_resolve=resolved.append)

    def view():
        return Button("Delete", id="t:delete", on_click=on_delete_clicked)

    app = App(40, 20, view=view)
    _click_at(app)
    assert app.screen_contains("Save")

    _click_text(app, "Discard")
    assert resolved == ["discard"]


# --- show_dialog ------------------------------------------------------------


def test_show_dialog_delivers_form_field_edits_and_a_footer_button_click():
    """The issue's own two headline shapes in one dialog: a `Form` field's
    `on_change` fires on every keystroke (across more than one render, so
    this also covers the content's callbacks surviving `_render_once`'s
    own registry rebuild -- see `App._render_once`'s dialog-content
    branch), and a standalone footer `Button`'s `on_click` fires on a
    real hit-tested click, exactly as either would in the main tree."""
    changes = []
    clicks = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    content = Column(
        Form([TextInputField("", id="f:name", label="Name", on_change=changes.append)], focused_field="f:name"),
        Button("Apply", id="b:apply", on_click=lambda: clicks.append(1)),
    )
    app.show_dialog(content, title="New Connection")
    app.step()
    assert app.screen_contains("New Connection")
    assert app.screen_contains("Apply")

    app.push_key_event(ord("h"))
    app.step()
    app.push_key_event(ord("i"))
    app.step()
    assert changes == ["h", "i"]

    _click_text(app, "Apply")
    assert clicks == [1]
    # Neither fired `on_close` or closed the dialog -- it has no chrome
    # buttons of its own (`buttons` omitted) and `Apply` is a plain
    # `Button`, not one that resolves it.
    assert app.screen_contains("New Connection")


def test_show_dialog_width_and_height_size_the_dialog_and_must_come_together():
    def view():
        return TextDisplay([], id="t:text")

    def dialog_rows(**size):
        app = App(80, 40, view=view)
        app.show_dialog(Form([TextInputField("", id="f:name", label="Name")]), title="Sized", **size)
        app.step()
        return [line for line in app.screen().splitlines() if line.strip()]

    default = dialog_rows()
    tall = dialog_rows(width=50, height=20)
    assert len(tall) > len(default)
    with pytest.raises(ValueError):
        App(80, 40, view=view).show_dialog(Form([]), title="Sized", width=50)


def test_show_dialog_chrome_button_resolves_and_calls_on_close():
    closed = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    content = Form([TextInputField("", id="f:name", label="Name")])
    app.show_dialog(
        content,
        title="New Connection",
        buttons=_confirm_buttons(),
        on_close=closed.append,
    )
    app.step()
    assert app.screen_contains("New Connection")

    _click_text(app, "Discard")
    assert closed == ["discard"]
    assert not app.screen_contains("New Connection")


def test_show_dialog_escape_resolves_the_cancel_button():
    closed = []

    def view():
        return TextDisplay([], id="t:text")

    app = App(20, 10, view=view)
    content = Form([TextInputField("", id="f:name", label="Name")])
    app.show_dialog(content, title="New Connection", buttons=_confirm_buttons(), on_close=closed.append)
    app.step()

    app.push_event(_key_event({"Named": "Escape"}))
    app.step()
    assert closed == ["cancel"]
    assert not app.screen_contains("New Connection")


def test_close_dialog_closes_without_calling_on_close():
    closed = []

    def on_click():
        app.close_dialog()

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    content = Column(
        Form([TextInputField("", id="f:name", label="Name")]),
        Button("Cancel", id="b:cancel", on_click=on_click),
    )
    app.show_dialog(content, title="New Connection", on_close=closed.append)
    app.step()
    assert app.screen_contains("New Connection")

    _click_text(app, "Cancel")
    assert closed == []
    assert not app.screen_contains("New Connection")


def test_show_dialog_opened_from_inside_a_button_on_click():
    """`show_dialog` is safe to call from inside a dispatched callback,
    the same reentrancy concern `confirm`'s own equivalent test covers --
    see that test's own doc for why `App.__init__` hoists `qui.waker()`
    out of the call for exactly this."""

    def on_new_clicked():
        app.show_dialog(Form([TextInputField("", id="f:name", label="Name")]), title="New Connection")

    def view():
        return Button("New", id="t:new", on_click=on_new_clicked)

    app = App(40, 20, view=view)
    _click_at(app)
    assert app.screen_contains("New Connection")


class _ValidatedName(Component):
    """A dialog's own content: a validation line derived from this
    component's current state, which only `TextInputField`'s `on_change`
    ever mutates -- re-evaluated by `App._render_once`'s dialog-content
    branch on every render, which also pushes the resulting wire onto
    what the overlay actually paints (`set_layout_dialog_content`), not
    just into the callback registry."""

    def initial_state(self):
        return {"name": ""}

    def view(self, state):
        rows = [
            Form(
                [
                    TextInputField(
                        state["name"],
                        id="f:name",
                        label="Name",
                        on_change=lambda value: state.__setitem__("name", value),
                    )
                ],
                focused_field="f:name",
            )
        ]
        if not state["name"]:
            rows.append(Text("Name is required", id="t:error"))
        return Column(*rows)


def test_show_dialog_content_repaints_live_as_app_state_changes():
    """The painted overlay, not just the callback registry, must track a
    later render's content: a validation line the dialog itself derives
    from a field's current value has to disappear from the screen the
    moment that field's `on_change` fires, with the dialog never closed
    and reopened."""

    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    app.show_dialog(_ValidatedName(), title="New Connection")
    app.step()
    assert app.screen_contains("Name is required")

    app.push_key_event(ord("h"))
    app.step()
    assert not app.screen_contains("Name is required")


def _confirm_over_form(resolved, closed):
    def view():
        return TextDisplay([], id="t:text")

    app = App(40, 20, view=view)
    app.show_dialog(
        Form([TextInputField("", id="f:name", label="Name")]),
        title="New Connection",
        buttons=[{"id": "close", "label": "Close", "is_cancel": True}],
        on_close=closed.append,
    )
    app.step()
    assert app.screen_contains("New Connection")

    app.confirm("Unsaved changes", "Do you want to save?", _confirm_buttons(), on_resolve=resolved.append)
    app.step()
    assert app.screen_contains("Discard")
    return app


def test_confirm_stacks_over_show_dialog_and_answering_it_returns_to_the_dialog():
    resolved = []
    closed = []
    app = _confirm_over_form(resolved, closed)
    assert not app.screen_contains("New Connection")

    _click_text(app, "Discard")
    app.step()
    assert resolved == ["discard"]
    assert closed == []
    assert app.screen_contains("New Connection")
    assert not app.screen_contains("Discard")

    # The dialog beneath is live again: its own button still reports.
    _click_text(app, "Close")
    app.step()
    assert closed == ["close"]
    assert resolved == ["discard"]
    assert not app.screen_contains("New Connection")


def test_close_dialog_under_a_stacked_confirm_closes_only_the_dialog():
    resolved = []
    closed = []
    app = _confirm_over_form(resolved, closed)

    app.close_dialog()
    app.step()
    assert app.screen_contains("Discard")

    _click_text(app, "Discard")
    app.step()
    assert resolved == ["discard"]
    assert closed == []
    assert not app.screen_contains("New Connection")


# --- components -----------------------------------------------------------


class Counter(Component):
    """A `Button` whose label shows a count that only its own `on_click`
    ever increments -- no explicit `id=`, so two of these at different tree
    positions (`test_two_components_in_a_list_keep_independent_state_by_position`)
    resolve to two different auto-ids, and therefore two different state
    slots, with no `key=` needed."""

    def initial_state(self):
        return {"count": 0}

    def view(self, state):
        return Button(
            f"count={state['count']}",
            focused=True,
            on_click=lambda: state.__setitem__("count", state["count"] + 1),
        )


def _label(app):
    """The button's own wire-level label this frame -- asserted against
    directly (rather than `screen_contains`) so this test stays scoped to
    what the app layer itself is responsible for: resolving the right
    wire dict from the current component state. What a backend's own
    rasterizer paints for a given wire dict (hover chrome, focus rings,
    …) is that backend's concern, not this layer's."""
    return app._render()["button"]["label"]


def test_component_state_survives_rerender_and_mutation_is_visible_next_render():
    """Repeated real `Enter`-while-focused clicks (`test_button_on_click_fires_on_enter_while_focused`
    already covers that dispatch path on its own) must each land on the
    *same* component state slot and each repaint must already show the
    mutation `on_click` just made -- with no explicit redraw call
    anywhere in `Counter.view`."""
    app = App(20, 5, view=lambda: Counter())
    assert _label(app) == "count=0"

    button_id = next(iter(app._registry))
    app.push_event({"FocusChanged": button_id})
    app.step()

    for expected in ("count=1", "count=2", "count=3"):
        app.push_event(_key_event({"Named": "Enter"}))
        app.step()
        assert _label(app) == expected
        assert expected in app.screen()


def test_two_components_in_a_list_keep_independent_state_by_position():
    """Two `Counter`s in the same `Column` resolve to two distinct auto-ids
    (`test_auto_ids_differ_by_structural_position` already covers that id
    derivation on its own); invoking only the first one's own `on_click`
    straight from the registry -- bypassing mouse hit-testing, which this
    test has nothing to do with -- must leave the second one's count
    untouched."""

    def view():
        return Column(Counter(), Counter())

    app = App(20, 5, view=view)
    ids = sorted(app._registry.keys())
    assert len(ids) == 2

    app._registry[ids[0]]["on_click"]()
    app.step()

    screen = app.screen()
    assert "count=1" in screen
    assert "count=0" in screen


def test_closing_and_reopening_a_row_does_not_resurrect_the_old_state():
    """Two `Counter`s at positions 0 and 1; bump position 1's count, then
    render with only position 0 present (closing a tab/removing a list
    row) -- position 1's state slot must be pruned, not left behind. A
    fresh `Counter` later rendered back at position 1 must start at
    `count=0`, not inherit the pruned slot's stale count (the resurrection
    bug a position-keyed, never-pruned `_component_states` dict would
    otherwise cause for the common "one component per open tab/list row"
    shape `component.py`'s own `key=` doc anticipates)."""
    counters = [Counter(), Counter()]

    def view():
        return Column(*counters)

    app = App(20, 5, view=view)
    ids = sorted(app._registry.keys())
    assert len(ids) == 2

    for _ in range(2):
        app._registry[ids[1]]["on_click"]()
    assert "count=2" in app.screen()
    assert len(app._component_states) == 2

    # Render with only position 0 present -- position 1's slot must be
    # pruned, since nothing visited it this render. (`screen()` itself
    # triggers the render pass, same as every other assertion here.)
    counters.pop()
    app.screen()
    assert len(app._component_states) == 1

    # A brand-new `Counter` rendered back at position 1 starts fresh.
    counters.append(Counter())
    screen = app.screen()
    assert "count=2" not in screen
    assert screen.count("count=0") == 2


def test_app_strict_true_raises_on_a_typo_in_a_raw_descriptor():
    """`App(strict=True)` forwards `strict` straight to the underlying
    `QuiApp`, so a misspelt optional key on a raw-dict escape-hatch node
    (one `view()` returns unwrapped, bypassing every typed `Node`
    constructor's own fixed keyword set) raises instead of decoding
    silently -- the same policy `QuiApp(strict=True)` enforces on its own
    `render` callback."""

    def view():
        return {"button": {"id": "b", "label": "Save", "labell": "typo"}}

    app = App(20, 5, view=view, strict=True)
    with pytest.raises(UnknownKeyError, match="labell"):
        app.screen()


def test_app_set_strict_toggles_the_policy_after_construction():
    """`strict` can also be flipped at runtime through the underlying
    `QuiApp`, reachable as `app.qui.set_strict`."""

    def view():
        return {"button": {"id": "b", "label": "Save", "labell": "typo"}}

    app = App(20, 5, view=view)
    app.screen()  # no `strict` set yet -- the typo is silently ignored

    app.qui.set_strict(True)
    with pytest.raises(UnknownKeyError, match="labell"):
        app.screen()


# --- wire_version ---------------------------------------------------------


def test_rendered_tree_carries_the_current_wire_version():
    """Every tree this layer renders gets a `"wire_version"` sibling key
    added automatically (see `runtime._render_once`) -- a plain `Button`
    tree with no version opinion of its own still decodes and renders,
    the same way a hand-built wire dict carrying the current
    `runtime.WIRE_VERSION` already does for `QuiApp` directly."""

    def view():
        return Button("OK", on_click=lambda: None)

    app = App(20, 5, view=view)
    assert app.screen_contains("OK")
    assert app._render()["wire_version"] == _runtime.WIRE_VERSION


def test_a_raw_escape_hatch_dict_that_sets_its_own_wire_version_wins():
    """A `view()` that returns a raw wire dict (the escape hatch `Node`
    constructors bypass) and already set its own `"wire_version"` is left
    untouched -- this layer only fills the key in when it's missing."""

    def view():
        return {"wire_version": 1, "button": {"id": "b", "label": "OK"}}

    app = App(20, 5, view=view)
    assert app._render()["wire_version"] == 1


def test_forcing_a_wire_version_newer_than_this_host_understands_raises():
    """Bumping `runtime.WIRE_VERSION` past what the native extension's own
    `quadraui_binding_core::WIRE_VERSION` accepts makes the host's version gate
    reject the next render with `VersionMismatchError`, exactly as it
    would for a hand-built wire dict carrying the same inflated value."""

    def view():
        return Button("OK", on_click=lambda: None)

    app = App(20, 5, view=view)
    try:
        _runtime.WIRE_VERSION = 999
        with pytest.raises(VersionMismatchError, match="wire_version"):
            app.screen()
    finally:
        _runtime.WIRE_VERSION = 1


# --- on_tick / tick_interval ------------------------------------------------


def test_on_tick_fires_once_per_real_tick_interval_not_once_per_step():
    """A rapid burst of real `step()` calls with no event queued -- each one
    reaching `AppLogic::tick` -- only runs `on_tick` once: the throttle
    holds even though nothing advanced the virtual clock, since the real
    wall clock has not moved far enough between calls to be `tick_interval`
    apart either."""
    calls = []
    app = App(20, 5, view=lambda: Text("hi"), on_tick=lambda: calls.append(1), tick_interval=10.0)

    class NoopWaker:
        def post_after(self, delay_ms, value):
            pass

    # A no-op waker, so the 10s wake `_tick` arms is never a real timer
    # thread outliving the test.
    app._waker = NoopWaker()
    for _ in range(5):
        app.step()
    assert calls == [1]


def test_tick_arms_a_precise_wake_through_the_waker_not_just_the_idle_poll():
    """`_tick` schedules a `TICK_WAKE` via `self._waker.post_after` for the
    next due boundary every time it actually runs `on_tick` -- the
    Python-level stand-in for `Reaction::RedrawAfter`/`Backend::request_frame_in`
    (neither reachable from here) that lets a live `run_tui()`/`run_native()`
    session honour a sub-250ms `tick_interval` instead of being rounded up
    to `AppLogic::tick`'s own idle-poll ceiling. Replaces `self._waker` with
    a recorder rather than exercising a real live session, since nothing
    here needs the wake to actually be observed -- only that it was asked
    for, with the right delay."""
    app = App(20, 5, view=lambda: Text("hi"), on_tick=lambda: None, tick_interval=0.1)

    class RecordingWaker:
        def __init__(self):
            self.scheduled = []

        def post_after(self, delay_ms, value):
            self.scheduled.append((delay_ms, value))

    waker = RecordingWaker()
    app._waker = waker
    app.step()
    assert waker.scheduled == [(100, _runtime.TICK_WAKE)]

    # A second step before the real clock has moved `tick_interval` forward
    # finds `on_tick` not due yet -- and a wake already outstanding, so it
    # schedules nothing further.
    app.step()
    assert waker.scheduled == [(100, _runtime.TICK_WAKE)]


def test_on_tick_with_no_registered_handler_never_runs():
    """`tick_interval` with no `on_tick` is a no-op: nothing is registered
    with the underlying `QuiApp` at all, so a step costs nothing extra."""
    app = App(20, 5, view=lambda: Text("hi"), tick_interval=0.01)
    assert app.step() is True


def test_harness_tick_fires_on_tick_exactly_n_times_with_no_real_sleep():
    """`Harness.tick(n)` advances a virtual clock by `n` whole
    `tick_interval`s and steps once per advance, so `on_tick` runs exactly
    `n` times -- the deterministic way a toast's countdown/an export's
    progress bar/a spinner's frame is tested."""
    from quadraui.testing import harness

    state = {"n": 0}

    def view():
        return Text(f"n={state['n']}")

    def on_tick():
        state["n"] += 1

    app = App(20, 5, view=view, on_tick=on_tick, tick_interval=0.1)
    h = harness(app)
    assert state["n"] == 0
    h.tick(3)
    assert state["n"] == 3
    h.assert_text("n=3")


def test_harness_tick_raises_without_a_registered_on_tick():
    """`Harness.tick` needs a tick throttle to advance; an `App` built with
    no `on_tick` has none, so this raises rather than silently stepping
    with nothing to fire."""
    from quadraui.testing import harness

    app = App(20, 5, view=lambda: Text("hi"))
    h = harness(app)
    with pytest.raises(TypeError, match="on_tick"):
        h.tick(1)


def test_on_tick_can_quit_the_app():
    """`quit()` called from inside `on_tick` ends the run, the same as from
    any other node callback -- `on_tick`'s own return value is ignored."""
    from quadraui.testing import harness

    state = {"n": 0}
    app = None

    def on_tick():
        state["n"] += 1
        if state["n"] >= 2:
            app.quit()

    app = App(20, 5, view=lambda: Text(f"n={state['n']}"), on_tick=on_tick, tick_interval=0.1)
    h = harness(app)
    running = h.tick(5)
    assert running is False
    assert state["n"] == 2


@pytest.mark.asyncio
async def test_async_def_on_tick_is_scheduled_and_mutates_before_drain_returns():
    """An `async def` `on_tick` runs through the same scheduling
    `_invoke_callback` gives any other node callback: its mutation is
    visible once `drain()` returns, not necessarily by the time `step()`
    that triggered it does."""
    state = {"n": 0}

    async def on_tick():
        await asyncio.sleep(0)
        state["n"] += 1

    app = App(20, 5, view=lambda: Text(f"n={state['n']}"), on_tick=on_tick, tick_interval=0.05)
    app.set_test_clock_ms(1000.0)
    app.step()
    assert await app.drain()
    assert state["n"] == 1
