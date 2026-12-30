"""Black-box coverage for the `quadraui.app.Table` node: every `DataTable`
field it takes reaches the painted frame (striping, the cursor row, the sort
marker, column widths, the footer, a window over a larger collection), and
every callback fires from the real event a user's gesture produces --
`on_sort` from a header click, `on_context_menu` from a right-click,
`on_column_resized` from a divider drag, `on_rows_requested` from a windowed
table's `RowsRequested`, `on_column_focus` from a press or Left/Right
moving the keyboard's column cursor, and `on_context_menu`/`on_activate`'s
own trailing `col` argument.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_table_node.py
"""

from quadraui.app import App, Table
from quadraui.app.nodes import _next_sort_ascending, _sort_wire
from quadraui.testing import harness

_COLUMNS = [
    {"title": "Name", "width": {"Native": 10.0}},
    # A title wide enough that a click on its middle lands well clear of
    # the divider grab zone, so it is a header click rather than a resize.
    {"title": "Age in years", "width": {"Native": 14.0}},
]


def _cell(text):
    return {"spans": [{"text": text, "fg": None, "bg": None}]}


def _row(name, age):
    return {"cells": [_cell(name), _cell(age)]}


_ROWS = [_row("alice", "30"), _row("bob", "40"), _row("cleo", "50"), _row("dave", "60")]


def _ui(**table_kwargs):
    """A harness over an `App` whose whole view is one `Table` node."""
    rows = table_kwargs.pop("rows", _ROWS)
    app = App(40, 12, view=lambda: Table(_COLUMNS, rows, id="t", **table_kwargs))
    return harness(app)


def _bg(ui, text):
    """The background colour of the first cell `text` painted in."""
    (x, y), *_ = ui.locate_all(text)
    return ui.qui.cell_colors(int(x), int(y))[1]


def _payload(ui):
    return ui.find(id="t", role="data_table")


def test_row_height_and_cell_padding_x_reach_the_descriptor():
    payload = _payload(_ui(row_height=28, cell_padding_x=8))
    assert payload["row_height"] == 28
    assert payload["cell_padding_x"] == 8
    plain = _payload(_ui())
    assert plain.get("row_height") is None
    assert plain.get("cell_padding_x") is None


def test_cell_padding_x_insets_a_cells_text_by_that_many_cells_on_a_terminal():
    def at(**kwargs):
        return _ui(**kwargs).locate_all("alice")[0][0]

    assert at(cell_padding_x=2) - at(cell_padding_x=0) == 2


def test_every_field_reaches_the_descriptor():
    footer = _row("total", "180")
    ui = _ui(
        selected=1,
        sort=(0, True),
        has_focus=True,
        striped=True,
        bordered=True,
        column_overrides=[12.0, None],
        footer=footer,
    )
    table = _payload(ui)
    assert table["selected_idx"] == 1
    assert table["sort"] == [0, "Ascending"]
    assert table["has_focus"] is True
    assert table["striped"] is True
    assert table["bordered"] is True
    assert table["column_overrides"] == [12.0, None]
    assert table["footer"] == footer


def test_striped_rows_alternate_their_background():
    ui = _ui(striped=True)
    assert _bg(ui, "alice") == _bg(ui, "cleo")
    assert _bg(ui, "alice") != _bg(ui, "bob")

    plain = _ui(striped=False)
    assert _bg(plain, "alice") == _bg(plain, "bob")


def test_selected_row_is_highlighted():
    ui = _ui(selected=2, has_focus=True)
    assert _bg(ui, "cleo") != _bg(ui, "bob")
    assert _bg(ui, "bob") == _bg(ui, "dave")
    assert ui.find(id="t").selected_row.text == "cleo 50"


def test_sort_paints_the_direction_marker():
    ascending = _ui(sort=(1, True))
    ascending.assert_text("▲")
    ascending.assert_not_text("▼")

    descending = _ui(sort=(1, "Descending"))
    descending.assert_text("▼")
    descending.assert_not_text("▲")

    _ui().assert_not_text("▲", "▼")


def test_footer_paints_and_column_overrides_widen_a_column():
    ui = _ui(footer=_row("total", "180"))
    ui.assert_text("total", "180")

    narrow = _ui()
    wide = _ui(column_overrides=[20.0, None])
    assert wide.locate_all("Age")[0][0] > narrow.locate_all("Age")[0][0]


def test_header_click_fires_on_sort_with_the_next_direction():
    state = {"sort": None, "calls": [], "headers": []}

    def on_sort(col, ascending):
        state["calls"].append((col, ascending))
        state["sort"] = (col, ascending)

    def view():
        rows = sorted(_ROWS, key=lambda r: r["cells"][0]["spans"][0]["text"], reverse=state["sort"] == (0, False))
        return Table(
            _COLUMNS,
            rows,
            id="t",
            sort=state["sort"],
            on_sort=on_sort,
            on_header_click=state["headers"].append,
        )

    ui = harness(App(40, 12, view=view))
    ui.click_text("Name")
    assert state["calls"] == [(0, True)]
    assert state["headers"] == [0]
    ui.assert_text("▲")

    ui.click_text("Name")
    assert state["calls"] == [(0, True), (0, False)]
    ui.assert_text("▼")
    assert ui.find(id="t").row_texts[0] == "dave 60"

    ui.click_text("Age in years")
    assert state["calls"][-1] == (1, True)


def test_sort_direction_helpers():
    assert _sort_wire(None) is None
    assert _sort_wire((2, False)) == [2, "Descending"]
    assert _sort_wire([1, "Ascending"]) == [1, "Ascending"]
    assert _next_sort_ascending(None, 0) is True
    assert _next_sort_ascending([0, "Ascending"], 0) is False
    assert _next_sort_ascending([0, "Descending"], 0) is True
    assert _next_sort_ascending([0, "Ascending"], 1) is True


def test_right_click_fires_on_context_menu():
    seen = []
    ui = _ui(on_context_menu=lambda idx, position: seen.append((idx, position)))
    x, y = ui.locate_all("bob")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    ui.dispatch({"MouseUp": {"button": "Right", "position": position}})
    assert [idx for idx, _ in seen] == [1]
    assert set(seen[0][1]) >= {"x", "y"}


def test_right_click_fires_on_context_menu_with_the_column_when_the_callback_accepts_it():
    seen = []
    ui = _ui(on_context_menu=lambda idx, position, col: seen.append((idx, col)))
    ui.right_click_text("bob")
    assert seen == [(1, 0)]
    ui.right_click_text("40")
    assert seen == [(1, 0), (1, 1)]


def test_double_click_fires_on_activate_with_the_last_column_a_press_or_arrow_key_focused():
    focused = []
    activated = []
    ui = _ui(
        on_column_focus=lambda col: focused.append(col),
        on_activate=lambda idx, col: activated.append((idx, col)),
    )
    # The click lands in "Name" (column 0), moving the keyboard's column
    # cursor there for the first time, so it is reported too.
    ui.click_text("alice")
    assert focused == [0]
    # Right moves the cursor to "Age in years" (column 1).
    ui.press("Right")
    assert focused == [0, 1]
    # A double-click back on "Name" moves the cursor again before
    # activating the row, and `on_activate`'s own `col` is that move, not
    # a field of `RowDoubleClicked` itself.
    ui.double_click_text("cleo")
    assert focused == [0, 1, 0]
    assert activated == [(2, 0)]


def test_on_activate_with_no_col_parameter_still_works_unchanged():
    activated = []
    ui = _ui(on_activate=lambda idx: activated.append(idx))
    ui.double_click_text("bob")
    assert activated == [1]


def test_right_click_on_the_header_fires_on_header_context_menu():
    seen = []
    ui = _ui(on_header_context_menu=lambda col, position: seen.append((col, position)))
    x, y = ui.locate_all("Age in years")[0]
    position = {"x": float(x), "y": float(y)}
    ui.dispatch({"MouseDown": {"button": "Right", "position": position, "modifiers": {}}})
    ui.dispatch({"MouseUp": {"button": "Right", "position": position}})
    assert [col for col, _ in seen] == [1]
    assert set(seen[0][1]) >= {"x", "y"}


def test_column_resized_fires_on_column_resized():
    seen = []
    ui = _ui(on_column_resized=lambda col, overrides: seen.append((col, overrides)))
    ui.dispatch({"DataTable": ("t", {"ColumnResized": {"col": 0, "overrides": [14.0, 10.0]}})})
    assert seen == [(0, [14.0, 10.0])]


def test_dragging_a_divider_reaches_on_column_resized():
    seen = []
    ui = _ui(on_column_resized=lambda col, overrides: seen.append((col, overrides)))
    # Column 0 is 10 cells wide, so its `│` separator -- the one-cell
    # divider grab zone -- is its own last cell, x == 9 on the header row.
    ui.dispatch({"MouseDown": {"button": "Left", "position": {"x": 9.0, "y": 0.0}, "modifiers": {}}})
    ui.dispatch({"MouseMoved": {"position": {"x": 14.0, "y": 0.0}, "buttons": {"left": True, "right": False, "middle": False}}})
    # Reciprocal resize: column 0 (14) and column 1, the only other
    # column, trade space. Column 1's laid-out width before the drag is
    # not its declared 14 -- the layout stretches the last column to fill
    # the 40-wide viewport (10 + 14 == 24 of 40), so the pre-drag pair is
    # `10 + 30 == 40`, and dragging column 0 to 14 leaves `40 - 14 == 26`
    # for column 1.
    assert seen == [(0, [14.0, 26.0])]


def test_window_requests_rows_through_on_rows_requested():
    total = 10_000
    state = {"start": 0}
    requests = []

    def on_rows_requested(start, count):
        requests.append((start, count))
        state["start"] = start

    def view():
        start = state["start"]
        rows = [_row(f"r{i}", str(i)) for i in range(start, min(total, start + 50))]
        return Table(
            _COLUMNS,
            rows,
            id="t",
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
    assert start + count >= total
    assert _payload(ui)["items_window"] == {"start": start, "total": total}
    ui.assert_text(f"r{total - 1}")


def test_rows_requested_for_an_unregistered_widget_falls_through_to_on_event():
    unclaimed = []
    app = App(40, 12, view=lambda: Table(_COLUMNS, _ROWS, id="t"), on_event=unclaimed.append)
    ui = harness(app)
    event = {"RowsRequested": {"id": "t", "start": 5, "count": 5}}
    ui.dispatch(event)
    assert event in unclaimed
