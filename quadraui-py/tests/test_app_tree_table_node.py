"""Black-box coverage for the `quadraui.app.TreeTable` node: the
`TreeTableController` contract widget's lazy-children, selection, toggle
and sort events reach the matching `on_*` callback from the real event a
user's gesture produces, with no raw `tree_table_controller` dict.
Multi-select, striping, a row window and the context-menu/column-resize
callbacks mirror `Table`'s own coverage of the same `DataTable`-shaped
behaviour.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_tree_table_node.py
"""

from quadraui.app import App, TreeTable
from quadraui.testing import harness

_COLUMNS = [{"title": "Name", "width": {"Flex": 1.0}}]


def _cell(text):
    return {"spans": [{"text": text, "fg": None, "bg": None}]}


def _node(node_id, text, *, has_children=False, children=None):
    node = {"id": node_id, "cells": [_cell(text)]}
    if has_children:
        node["has_children"] = True
    if children is not None:
        node["children"] = children
    return node


def _ui(nodes, **kwargs):
    """A harness over an `App` whose whole view is one `TreeTable` node."""
    app = App(40, 12, view=lambda: TreeTable(_COLUMNS, nodes, id="tt", **kwargs))
    return harness(app)


def _payload(ui):
    return ui.find(id="tt", role="tree_table_controller")


def test_every_field_reaches_the_descriptor():
    nodes = [_node("dir", "dir", has_children=True)]
    ui = _ui(
        nodes,
        selected_id="dir",
        selected_ids=["dir"],
        selection_mode="Multi",
        expanded=["dir"],
        folders_first=True,
        vim_keys=False,
        sort=(0, True),
        has_focus=True,
        bordered=True,
        show_scrollbar=False,
        sort_override=True,
        striped=True,
        window={"start": 0, "total": 1},
    )
    payload = _payload(ui)
    assert payload["selected_id"] == "dir"
    assert payload["selected_ids"] == ["dir"]
    assert payload["selection_mode"] == "Multi"
    assert payload["expanded"] == ["dir"]
    assert payload["folders_first"] is True
    assert payload["vim_keys"] is False
    assert payload["sort"] == [0, "Ascending"]
    assert payload["has_focus"] is True
    assert payload["bordered"] is True
    assert payload["show_scrollbar"] is False
    assert payload["sort_override"] is True
    assert payload["striped"] is True
    assert payload["items_window"] == {"start": 0, "total": 1}
    assert payload["nodes"] == nodes



def test_cell_padding_x_reaches_the_descriptor():
    payload = _payload(_ui([_node("a", "a")], cell_padding_x=8))
    assert payload["cell_padding_x"] == 8
    assert _payload(_ui([_node("a", "a")])).get("cell_padding_x") is None


def test_cell_padding_x_keeps_a_gap_after_a_right_aligned_column_on_a_terminal():
    """A right-aligned `Size` cell followed by `Kind`: with no padding only
    the column separator sits between the two texts; `cell_padding_x=1`
    puts one cell of padding on each side of every cell, widening that
    gap by two cells."""
    columns = [
        {"title": "Name", "width": {"Flex": 1.0}},
        {"title": "Size", "width": {"Native": 6.0}, "align": "Right"},
        {"title": "Kind", "width": {"Native": 10.0}},
    ]
    nodes = [{"id": "f", "cells": [_cell("file"), _cell("5"), _cell("BCSV")]}]

    def gap(**kwargs):
        app = App(40, 12, view=lambda: TreeTable(columns, nodes, id="tt", **kwargs))
        ui = harness(app)
        size_x = ui.locate_all("5")[0][0]
        kind_x = ui.locate_all("BCSV")[0][0]
        return kind_x - size_x

    assert gap(cell_padding_x=1) == gap() + 2


def test_expanding_a_lazy_node_fires_on_children_requested_and_children_render_indented():
    """Space on a selected `has_children` node with no `children` of its
    own fires `on_children_requested` exactly once; answering it by
    re-rendering with that node's children filled in paints them, each
    one indented past its parent."""
    requested = []
    state = {"nodes": [_node("dir", "dir folder", has_children=True)]}

    def view():
        return TreeTable(
            _COLUMNS,
            state["nodes"],
            id="tt",
            selected_id="dir",
            has_focus=True,
            on_children_requested=lambda node_id: requested.append(node_id),
        )

    ui = harness(App(40, 12, view=view))
    ui.click_text("dir folder")  # focus-click the row so the widget routes keys
    ui.press(" ")
    assert requested == ["dir"]
    assert ui.contains("…")  # the pending-children placeholder row

    state["nodes"] = [
        _node("dir", "dir folder", has_children=True, children=[_node("child", "child item")])
    ]
    ui.refresh()
    assert ui.contains("child item")
    [(parent_x, _parent_y)] = ui.locate_all("dir folder")
    [(child_x, _child_y)] = ui.locate_all("child item")
    assert child_x > parent_x


def test_expanded_shows_an_already_loaded_branchs_children_with_no_chevron_click():
    nodes = [_node("dir", "dir", has_children=True, children=[_node("child", "child item")])]
    ui = _ui(nodes, expanded=["dir"], has_focus=True)
    assert ui.contains("child item")


def test_the_users_collapse_stands_until_the_app_changes_expanded():
    nodes = [_node("dir", "dir", has_children=True, children=[_node("child", "child item")])]
    ui = _ui(nodes, selected_id="dir", expanded=["dir"], has_focus=True)
    assert ui.contains("child item")

    ui.click_text("dir")
    ui.press(" ")  # collapses
    assert not ui.contains("child item")


def test_expanded_names_a_lazy_node_and_requests_its_children_with_no_chevron_click():
    requested = []
    nodes = [_node("dir", "dir", has_children=True)]
    ui = _ui(
        nodes,
        selected_id="dir",
        expanded=["dir"],
        has_focus=True,
        on_children_requested=lambda node_id: requested.append(node_id),
    )
    ui.click_text("dir")  # any claimed event syncs `expanded` and asks for the children it names
    assert requested == ["dir"]


def test_vim_keys_false_disables_the_j_k_shortcuts():
    selected = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(
        nodes,
        selected_id="a",
        vim_keys=False,
        has_focus=True,
        on_select=lambda node_id: selected.append(node_id),
    )
    ui.click_text("alpha")
    selected.clear()
    ui.press("j")
    assert selected == []
    ui.press("Down")
    assert selected == ["b"]


def test_sort_seeds_the_headers_indicator_and_a_header_click_wins_over_it():
    nodes = [_node("b", "beta"), _node("a", "alpha")]
    clicked = []
    ui = _ui(nodes, sort=(0, True), has_focus=True, on_header_click=lambda col: clicked.append(col))
    [(_, alpha_y)] = ui.locate_all("alpha")
    [(_, beta_y)] = ui.locate_all("beta")
    assert alpha_y < beta_y, "seeded ascending sort puts alpha above beta"

    ui.click_text("Name")
    assert clicked == [0]


def test_activate_fires_on_enter():
    activated = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(nodes, selected_id="a", has_focus=True, on_activate=lambda node_id: activated.append(node_id))
    ui.click_text("alpha")
    ui.press("Enter")
    assert activated == ["a"]


def test_toggle_expand_fires_with_the_new_expand_state():
    toggled = []
    nodes = [_node("dir", "dir", has_children=True, children=[_node("child", "child")])]
    ui = _ui(
        nodes,
        selected_id="dir",
        has_focus=True,
        on_toggle_expand=lambda node_id, expand: toggled.append((node_id, expand)),
    )
    ui.click_text("dir")
    ui.press(" ")
    assert toggled == [("dir", True)]
    ui.press(" ")
    assert toggled[-1] == ("dir", False)


def test_select_fires_on_arrow_navigation():
    selected = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(nodes, selected_id="a", has_focus=True, on_select=lambda node_id: selected.append(node_id))
    ui.click_text("alpha")
    selected.clear()
    ui.press("Down")
    assert selected == ["b"]


def test_header_click_fires_with_the_clicked_column():
    clicked = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(nodes, has_focus=True, on_header_click=lambda col: clicked.append(col))
    ui.click_text("Name")
    assert clicked == [0]


def test_id_bearing_node_accepts_an_omitted_id():
    ui = _ui([], has_focus=True)
    assert ui.find(role="tree_table_controller") is not None


def test_testing_harness_row_api_dispatches_select_activate_and_toggle():
    """`quadraui.testing`'s `tree_table_controller` scope and row-event
    entries let a test drive the same events `ui.click_text`/`ui.press`
    already do, by name instead of by pixel: `.row(...).click()`,
    `.select()`, `.double_click()` and `.toggle()`, mirroring what
    `Tree`/`DataTable` already offer."""
    selected = []
    activated = []
    toggled = []
    nodes = [
        _node("dir", "dir", has_children=True, children=[_node("child", "child item")]),
        _node("leaf", "leaf item"),
    ]
    ui = _ui(
        nodes,
        has_focus=True,
        on_select=lambda node_id: selected.append(node_id),
        on_activate=lambda node_id: activated.append(node_id),
        on_toggle_expand=lambda node_id, expand: toggled.append((node_id, expand)),
    )
    tt = ui.find(role="tree_table_controller")
    assert [row.cells[0] for row in tt.rows] == ["dir", "child item", "leaf item"]

    tt.row("leaf item").click()
    tt.row("leaf item").select()
    tt.row("leaf item").double_click()
    tt.row("dir").toggle()

    assert selected == ["leaf", "leaf"]
    assert activated == ["leaf"]
    assert toggled == [("dir", True)]


def test_striped_rows_alternate_their_background():
    nodes = [_node("a", "alpha"), _node("b", "beta"), _node("c", "cleo")]

    def bg(ui, text):
        (x, y), *_ = ui.locate_all(text)
        return ui.qui.cell_colors(int(x), int(y))[1]

    striped = _ui(nodes, striped=True)
    assert bg(striped, "alpha") == bg(striped, "cleo")
    assert bg(striped, "alpha") != bg(striped, "beta")

    plain = _ui(nodes, striped=False)
    assert bg(plain, "alpha") == bg(plain, "beta")


def test_right_click_fires_on_context_menu():
    seen = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(nodes, on_context_menu=lambda node_id, position: seen.append((node_id, position)))
    x, y = ui.locate_all("beta")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    ui.dispatch({"MouseUp": {"button": "Right", "position": position}})
    assert [node_id for node_id, _ in seen] == ["b"]
    assert set(seen[0][1]) >= {"x", "y"}


def test_right_click_on_the_header_fires_on_header_context_menu():
    seen = []
    nodes = [_node("a", "alpha"), _node("b", "beta")]
    ui = _ui(nodes, on_header_context_menu=lambda col, position: seen.append((col, position)))
    x, y = ui.locate_all("Name")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    ui.dispatch({"MouseUp": {"button": "Right", "position": position}})
    assert [col for col, _ in seen] == [0]
    assert set(seen[0][1]) >= {"x", "y"}


def test_column_resized_fires_on_column_resized():
    seen = []
    nodes = [_node("a", "alpha")]
    ui = _ui(nodes, on_column_resized=lambda col, overrides: seen.append((col, overrides)))
    ui.dispatch(
        {"TreeTableController": ("tt", {"ColumnResized": {"col": 0, "overrides": [14.0]}})}
    )
    assert seen == [(0, [14.0])]


def test_ctrl_click_after_arrow_keys_grows_the_selection_and_fires_on_selection():
    picked = []
    nodes = [_node("a", "alpha"), _node("b", "beta"), _node("c", "cleo"), _node("d", "dave")]
    ui = _ui(
        nodes,
        selection_mode="Multi",
        has_focus=True,
        on_selection=lambda ids: picked.append(ids),
    )
    ui.click_text("alpha")
    ui.press("Down")
    ui.press("Down")
    x, y = ui.locate_all("dave")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Left", "position": position, "modifiers": {"ctrl": True}}})
    ui.dispatch({"MouseUp": {"button": "Left", "position": position}})
    assert picked[-1] == ["c", "d"], picked


def test_window_requests_rows_through_on_rows_requested():
    """A row window narrower than the viewport asks for more, through
    `on_rows_requested` (`RowsRequested`), once the selection reaches its
    loaded edge; the app answers by re-rendering a wider slice and an
    updated `items_window`, and the newly loaded rows paint."""
    total = 10_000
    state = {"start": 0, "count": 10}
    requests = []

    def on_rows_requested(start, count):
        requests.append((start, count))
        state["start"] = start
        state["count"] = count

    def view():
        start = state["start"]
        count = state["count"]
        nodes = [_node(f"n{i}", f"n{i}") for i in range(start, min(total, start + count))]
        return TreeTable(
            _COLUMNS,
            nodes,
            id="tt",
            window={"start": start, "total": total},
            on_rows_requested=on_rows_requested,
        )

    ui = harness(App(40, 12, view=view))
    assert _payload(ui)["items_window"] == {"start": 0, "total": total}
    ui.press("Tab")
    ui.press("End")
    ui.step()
    assert len(requests) == 1, requests
    start, count = requests[0]
    assert count > 10, "the widget asks for more than the originally loaded 10 rows"
    payload = _payload(ui)
    assert payload["items_window"] == {"start": start, "total": total}
    assert len(payload["nodes"]) == count
