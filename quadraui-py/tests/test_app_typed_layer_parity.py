"""Black-box coverage for the typed `quadraui.app` surface that matches the
Node layer: scroll position and `on_scroll` on `Table`/`Tree`/`List`/
`TreeTable`, row windowing on `List`/`Tree` and per-branch windowing on
`TreeTable`, `Table`'s horizontal-scroll fields, `Tabs`' chrome fields and
right/middle-click callbacks (also on `TabBar`), `Split`'s and
`SplitTree`'s `on_resize`, the additive `App.set_on_event` chain, and the
harness's right/middle/double click, `resize` and `style_at`.

Every test drives a real `App` through `quadraui.testing.harness` and
asserts on what painted or what callback fired.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_typed_layer_parity.py
"""

import pytest

from quadraui.app import (
    App,
    List,
    Split,
    SplitTree,
    SplitTreeLeaf,
    SplitTreeSplit,
    Tab,
    TabBar,
    Table,
    Tabs,
    TextDisplay,
    Tree,
    TreeTable,
)
from quadraui.testing import harness


def _styled(text):
    return {"spans": [{"text": text, "fg": None, "bg": None}]}


def _line(text):
    return _styled(text)


_COLUMNS = [{"title": "Name", "width": {"Native": 12.0}}]


def _table_rows(n, prefix="row"):
    return [{"cells": [_styled(f"{prefix}{i:02}")]} for i in range(n)]


def _tree_rows(n, start=0):
    return [
        {
            "path": [i],
            "indent": 0,
            "icon": None,
            "text": _styled(f"node{i:02}"),
            "badge": None,
            "is_expanded": False,
        }
        for i in range(start, start + n)
    ]


def _list_items(n, start=0):
    return [{"text": _styled(f"item{i:02}")} for i in range(start, start + n)]


def _tt_nodes(n):
    return [{"id": f"n{i:02}", "cells": [_styled(f"leaf{i:02}")]} for i in range(n)]


# --- scroll_offset / on_scroll ------------------------------------------------


@pytest.mark.parametrize(
    "build, first, role",
    [
        (lambda **kw: Table(_COLUMNS, _table_rows(40), id="w", **kw), "row00", "data_table"),
        (lambda **kw: Tree(_tree_rows(40), id="w", **kw), "node00", "tree"),
        (lambda **kw: List(_list_items(40), id="w", **kw), "item00", "list"),
        (lambda **kw: TreeTable(_COLUMNS, _tt_nodes(40), id="w", **kw), "leaf00", "tree_table_controller"),
    ],
)
def test_a_wheel_scroll_reports_the_new_offset_through_on_scroll(build, first, role):
    offsets = []
    ui = harness(App(40, 10, view=lambda: build(on_scroll=offsets.append)))

    (x, y), *_ = ui.locate_all(first)
    ui.scroll_at(x, y, -3.0)
    ui.scroll_at(x, y, -3.0)

    assert offsets, f"{role}: a wheel notch fired no on_scroll"
    assert offsets[-1] > 0
    assert not ui.contains(first)


@pytest.mark.parametrize(
    "build, hidden, shown",
    [
        (lambda: Table(_COLUMNS, _table_rows(40), id="w", scroll_offset=5), "row00", "row05"),
        (lambda: Tree(_tree_rows(40), id="w", scroll_offset=5), "node00", "node05"),
        (lambda: List(_list_items(40), id="w", scroll_offset=5), "item00", "item05"),
        (lambda: TreeTable(_COLUMNS, _tt_nodes(40), id="w", scroll_offset=5), "leaf00", "leaf05"),
    ],
)
def test_a_pinned_scroll_offset_starts_the_painted_rows_there(build, hidden, shown):
    ui = harness(App(40, 10, view=build))

    assert ui.contains(shown)
    assert not ui.contains(hidden)


# --- windowing ----------------------------------------------------------------


@pytest.mark.parametrize(
    "build, first",
    [
        (lambda **kw: List(_list_items(10), id="w", **kw), "item00"),
        (lambda **kw: Tree(_tree_rows(10), id="w", **kw), "node00"),
    ],
)
def test_a_windowed_list_or_tree_asks_for_rows_past_its_loaded_slice(build, first):
    requests = []
    view = lambda: build(  # noqa: E731
        window={"start": 0, "total": 1000},
        on_rows_requested=lambda start, count: requests.append((start, count)),
    )
    ui = harness(App(40, 8, view=view))
    assert ui.find(id="w")["items_window"] == {"start": 0, "total": 1000}

    (x, y), *_ = ui.locate_all(first)
    for _ in range(6):
        ui.scroll_at(x, y, -3.0)

    assert requests, "scrolling past the loaded slice fired no on_rows_requested"
    start, count = requests[-1]
    assert start > 0 and start + count > 10


def test_a_windowed_tree_table_branch_routes_children_window_requested():
    asked = []
    ui = harness(
        App(
            40,
            8,
            view=lambda: TreeTable(
                _COLUMNS,
                _tt_nodes(3),
                id="w",
                on_children_window_requested=lambda node, start, count: asked.append((node, start, count)),
            ),
        )
    )

    ui.dispatch({"TreeTableController": ["w", {"ChildrenWindowRequested": {"id": "n01", "start": 20, "count": 10}}]})

    assert asked == [("n01", 20, 10)]


def test_table_min_total_width_and_h_scroll_scroll_the_columns_sideways():
    columns = [{"title": "Name", "width": {"Native": 10.0}}, {"title": "Detail", "width": {"Native": 40.0}}]
    rows = [{"cells": [_styled("alice"), _styled("far-right-text")]}]

    plain = harness(App(30, 6, view=lambda: Table(columns, rows, id="w", min_total_width=80.0)))
    shifted = harness(App(30, 6, view=lambda: Table(columns, rows, id="w", min_total_width=80.0, h_scroll=6.0)))

    assert shifted.find(id="w")["min_total_width"] == 80.0
    assert shifted.find(id="w")["h_scroll"] == 6.0
    assert plain.contains("alice")
    assert not shifted.contains("alice")


# --- Tabs chrome / tab-strip clicks -------------------------------------------


def _three_tabs(**kw):
    return Tabs(
        [
            Tab(TextDisplay([_line("body-one")], id="c0"), title="one"),
            Tab(TextDisplay([_line("body-two")], id="c1"), title="two"),
            Tab(TextDisplay([_line("body-three")], id="c2"), title="three"),
        ],
        id="t",
        **kw,
    )


def test_tabs_active_index_pins_which_content_paints():
    ui = harness(App(60, 8, view=lambda: _three_tabs(active_index=2)))

    assert ui.contains("body-three")
    assert not ui.contains("body-one")
    assert ui.find(id="t")["selected"] == 2


def test_tabs_chrome_fields_reach_the_wire():
    chrome = {"active_frame": "Brackets"}
    ui = harness(App(60, 8, view=lambda: _three_tabs(scroll_offset=1, focused_index=1, chrome=chrome)))

    tabs = ui.find(id="t")
    assert tabs["scroll_offset"] == 1
    assert tabs["focused_index"] == 1
    assert tabs["chrome"] == chrome


def test_tabs_show_tab_close_false_hides_every_close_button():
    shown = harness(App(60, 8, view=lambda: _three_tabs(show_tab_close=True)))
    hidden = harness(App(60, 8, view=lambda: _three_tabs(show_tab_close=False)))

    assert hidden.find(id="t")["closable"] is False
    assert "×" in shown.screen_lines()[0]
    assert "×" not in hidden.screen_lines()[0]


def test_tabs_right_and_middle_click_reach_their_callbacks():
    menus, middles = [], []
    ui = harness(
        App(
            60,
            8,
            view=lambda: _three_tabs(
                on_context_menu=lambda index, position: menus.append(index),
                on_middle_click=middles.append,
            ),
        )
    )

    ui.right_click_text("two")
    ui.middle_click_text("three")

    assert menus == [1]
    assert middles == [2]


def test_tab_bar_right_and_middle_click_reach_their_callbacks():
    menus, middles = [], []
    tabs = [{"label": "alpha"}, {"label": "beta"}]
    ui = harness(
        App(
            60,
            4,
            view=lambda: TabBar(
                tabs,
                id="bar",
                on_context_menu=lambda index, position: menus.append((index, sorted(position))),
                on_middle_click=middles.append,
            ),
        )
    )

    ui.right_click_text("beta")
    ui.middle_click_text("alpha")

    assert menus == [(1, ["x", "y"])]
    assert middles == [0]


# --- Split / SplitTree on_resize ----------------------------------------------


def test_split_on_resize_reports_the_dragged_ratio():
    ratios = []
    ui = harness(
        App(
            40,
            8,
            view=lambda: Split(
                TextDisplay([_line("left")], id="l"),
                TextDisplay([_line("right")], id="r"),
                id="s",
                on_resize=ratios.append,
            ),
        )
    )

    ui.find(id="s").drag_divider(0.25)

    assert ratios == [pytest.approx(0.25)]
    assert ui.find(id="s").ratio == pytest.approx(0.25)


def test_split_tree_paints_every_pane_and_reports_which_divider_moved():
    moves = []
    root = SplitTreeSplit(
        SplitTreeLeaf(TextDisplay([_line("pane-a")], id="a")),
        SplitTreeSplit(
            SplitTreeLeaf(TextDisplay([_line("pane-b")], id="b")),
            SplitTreeLeaf(TextDisplay([_line("pane-c")], id="c")),
            orientation="vertical",
        ),
        ratio=0.4,
    )
    ui = harness(App(60, 10, view=lambda: SplitTree(root, id="st", on_resize=lambda i, r: moves.append((i, r)))))

    ui.assert_text("pane-a", "pane-b", "pane-c")
    ui.find(id="st").drag_divider(0.7, index=1)

    assert moves == [(1, pytest.approx(0.7))]


# --- set_on_event chain --------------------------------------------------------


def _key_app(first=None):
    return App(20, 4, view=lambda: TextDisplay([_line("x")], id="x"), on_event=first, quit_keys=False)


def test_set_on_event_adds_handlers_in_order_and_a_claim_stops_the_chain():
    seen = []
    app = _key_app(lambda e: seen.append("ctor"))
    app.set_on_event(lambda e: seen.append("second"))
    app.set_on_event(lambda e: seen.append("third") or True)
    app.set_on_event(lambda e: seen.append("never"))
    ui = harness(app)

    ui.press("a")

    assert seen == ["ctor", "second", "third"]


def test_set_on_event_returns_an_unsubscribe_and_none_clears_the_chain():
    seen = []
    app = _key_app(lambda e: seen.append("ctor"))
    off = app.set_on_event(lambda e: seen.append("added"))
    ui = harness(app)

    ui.press("a")
    off()
    off()
    ui.press("b")
    app.set_on_event(None)
    ui.press("c")

    assert seen == ["ctor", "added", "ctor"]


# --- harness parity -------------------------------------------------------------


def test_harness_double_click_and_right_click_reach_a_table_row():
    activated, menus = [], []
    ui = harness(
        App(
            40,
            8,
            view=lambda: Table(
                _COLUMNS,
                _table_rows(3),
                id="w",
                on_activate=activated.append,
                on_context_menu=lambda idx, position: menus.append(idx),
            ),
        )
    )

    ui.double_click_text("row01")
    ui.right_click_text("row02")

    assert activated == [1]
    assert menus == [2]


def test_harness_resize_reflows_the_frame():
    ui = harness(App(40, 4, view=lambda: TextDisplay([_line("hello")], id="x")))
    assert len(ui.screen_lines()[0]) == 40

    ui.resize(25, 6)

    assert len(ui.screen_lines()) == 6
    assert len(ui.screen_lines()[0]) == 25
    assert ui.contains("hello")


def test_harness_style_at_reads_the_painted_colours():
    ui = harness(App(40, 6, view=lambda: Table(_COLUMNS, _table_rows(3), id="w", selected=1, has_focus=True)))
    (sx, sy), *_ = ui.locate_all("row01")
    (px, py), *_ = ui.locate_all("row02")

    selected = ui.style_at(sx, sy)
    plain = ui.style_at(px, py)

    assert set(selected) == {"fg", "bg"} and len(selected["bg"]) == 3
    assert selected["bg"] != plain["bg"]
    assert ui.style_at(500, 500) is None
