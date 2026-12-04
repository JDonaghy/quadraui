"""Black-box coverage for the `quadraui.app.CellGrid` node's portable
sizing options: `row_height`/`col_width` reach the wire as the portable
`row_height`/`col_width` fields (not the surface-native
`default_row_height`/`default_col_width` a hand-built descriptor would use),
and `col_widths` turns a number/`"Nfr"`/`"auto"` into the wire `col_sizes`
map -- the same contract `quadraui-node/tests/app_cell_grid_node.test.ts`
covers on the Node side. Also covers `on_navigate` actually firing through
the real `event -> handle -> render` path -- `App._handle`'s
`_CONTAINER_EVENT_MAP` needs a `"CellGrid"` entry for any of this builder's
eight callbacks to ever run.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_cell_grid_node.py
"""

from quadraui.app import App, CellGrid
from quadraui.testing import harness


def _ui(cells, **kwargs):
    """A harness over an `App` whose whole view is one `CellGrid` node."""
    app = App(40, 12, view=lambda: CellGrid(cells, id="grid", **kwargs))
    return harness(app)


def _payload(ui):
    return ui.find(id="grid", role="cell_grid")


def test_default_row_height_and_col_width_are_portable_not_surface_native():
    ui = _ui([["a1", "b1"]])
    payload = _payload(ui)
    # The portable fields reach the wire; the surface-native ones this
    # builder never sets are absent, so a `CellGrid` consumer that only
    # reads `row_height`/`col_width` never sees a stale `default_*` value.
    assert payload["row_height"] == 1
    assert payload["col_width"] == 12
    assert payload.get("default_row_height") is None
    assert payload.get("default_col_width") is None


def test_row_height_and_col_width_can_be_overridden():
    ui = _ui([["a1"]], row_height=2, col_width=20)
    payload = _payload(ui)
    assert payload["row_height"] == 2
    assert payload["col_width"] == 20


def test_col_widths_accepts_a_number_an_fr_string_and_auto():
    ui = _ui(
        [["name", "value", "description"]],
        col_widths={0: 8, 1: "1fr", 2: "2fr", 3: "auto"},
    )
    payload = _payload(ui)
    sizes = payload["col_sizes"]
    assert sizes["0"] == {"Fixed": 8.0}
    assert sizes["1"] == {"Fr": 1.0}
    assert sizes["2"] == {"Fr": 2.0}
    # "auto" means "use this column's own default" -- no entry at all,
    # rather than a `col_sizes` value nothing on the Rust side recognises.
    assert "3" not in sizes


def test_col_widths_omitted_means_no_col_sizes_entry_at_all():
    ui = _ui([["a1"]])
    payload = _payload(ui)
    assert payload.get("col_sizes") is None


def test_row_count_and_col_count_default_to_the_cells_shape():
    ui = _ui([["a1", "b1", "c1"], ["a2", "b2"]])
    payload = _payload(ui)
    assert payload["row_count"] == 2
    # The widest row, not the first one.
    assert payload["col_count"] == 3


def test_an_arrow_key_fires_on_navigate_with_the_new_cursor():
    # The grid carries no state of its own across renders: `cursor` here
    # is the app's own state, written back by `on_navigate` the way the
    # builder's docstring requires -- see `_apply` in `test_cell_grid.py`
    # for the lower-level equivalent of this round trip.
    state = {"cursor": (0, 0)}
    seen = []

    def on_navigate(cursor, selection_anchor, row_scroll, col_scroll):
        state["cursor"] = cursor
        seen.append(cursor)

    def view():
        return CellGrid(
            [["a1", "b1"], ["a2", "b2"]],
            id="grid",
            cursor=state["cursor"],
            has_focus=True,
            on_navigate=on_navigate,
        )

    app = App(40, 12, view=view)
    ui = harness(app)
    ui.focus("grid")
    ui.press("Right")
    assert seen == [(0, 1)]


def test_on_cursor_move_fires_on_a_bare_cursor_moved_event():
    seen = []
    ui = _ui([["a1", "b1"]], has_focus=True, on_cursor_move=lambda row, col: seen.append((row, col)))
    ui.focus("grid")
    ui.dispatch({"CellGrid": ["grid", {"CursorMoved": {"row": 0, "col": 1}}]})
    assert seen == [(0, 1)]
