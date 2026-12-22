"""Black-box coverage for the six typed `quadraui.app.nodes` constructors
that used to be reachable only by hand-building a wire leaf dict:
`CommandCenter`, `Palette`, `Terminal`, `Chart`, `DiffView` and `Progress`.
The Python twin of `quadraui-node/tests/app_typed_wire_nodes.test.ts`. Each
case renders the node and checks its fields reach the painted descriptor;
every interactive one also fires a real event through `App`'s own
`event -> handle -> render` dispatch and checks it reaches the node's own
`on_*` callback. `Progress` is `non_interactive!` (see
`quadraui::ProgressBar`'s own doc) -- it gets no event case, the same as
this suite's `Image` precedent in `tests/test_app_textfield_image_nodes.py`.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_typed_wire_nodes.py
"""

from quadraui.app import App, Chart, CommandCenter, DiffView, Palette, Progress, Terminal
from quadraui.testing import harness


def test_command_center_renders_its_fields_and_on_search_fires_on_a_click():
    seen = []
    app = App(
        40,
        3,
        view=lambda: CommandCenter(
            id="cc",
            back_enabled=True,
            forward_enabled=False,
            search_label="my-project",
            on_back=lambda: seen.append("back"),
            on_search=lambda: seen.append("search"),
        ),
    )
    ui = harness(app)
    cc = ui.find(id="cc", role="command_center")
    assert cc.get("back_enabled") is True
    assert cc.get("forward_enabled") is False
    assert cc.get("search_label") == "my-project"
    ui.click_text("my-project")
    assert seen == ["search"]


def test_palette_renders_its_items_and_on_query_change_on_confirm_fire():
    events = []
    state = {"query": ""}
    items = [{"text": {"spans": [{"text": "Save File", "fg": None, "bg": None}]}}]

    def on_query_change(value):
        state["query"] = value
        events.append(f"query:{value}")

    def on_confirm(idx):
        events.append(f"confirm:{idx}")

    app = App(
        40,
        8,
        view=lambda: Palette(
            items,
            id="pal",
            title="Commands",
            has_focus=True,
            query=state["query"],
            on_query_change=on_query_change,
            on_confirm=on_confirm,
        ),
    )
    ui = harness(app)
    pal = ui.find(id="pal", role="palette")
    assert pal.get("title") == "Commands"
    assert pal.get("items") == items
    ui.assert_text("Save File")
    ui.focus("pal")
    ui.type("sav")
    assert events == ["query:s", "query:sa", "query:sav"]
    ui.press("Enter")
    assert events[-1] == "confirm:0"


def test_terminal_renders_its_cells_and_on_scroll_fires_on_a_real_scroll_event():
    seen = []
    row = [{"text": "$", "fg": {"r": 255, "g": 255, "b": 255, "a": 255}, "bg": {"r": 0, "g": 0, "b": 0, "a": 255}}]
    app = App(10, 4, view=lambda: Terminal([row], id="term", on_scroll=lambda delta: seen.append(delta)))
    ui = harness(app)
    term = ui.find(id="term", role="terminal")
    assert term.get("cells") == [row]
    ui.assert_text("$")
    ui.dispatch({"Terminal": ["term", {"Scroll": {"delta": 1}}]})
    assert seen == [1]


def test_chart_renders_its_series_labels_and_on_point_click_fires():
    seen = []
    app = App(
        40,
        10,
        view=lambda: Chart(
            "Bar",
            [{"label": "Query timing", "data": [10.0, 20.0, 30.0]}],
            id="chart",
            x_label="Run",
            y_label="ms",
            on_point_click=lambda series_idx, data_idx: seen.append((series_idx, data_idx)),
        ),
    )
    ui = harness(app)
    chart = ui.find(id="chart", role="chart")
    assert chart.get("kind") == "Bar"
    assert chart.get("series") == [{"label": "Query timing", "data": [10.0, 20.0, 30.0]}]
    ui.assert_text("Run", "ms")
    ui.dispatch({"Chart": ["chart", {"DataPointClicked": {"id": "chart", "series_idx": 0, "data_idx": 2}}]})
    assert seen == [(0, 2)]


def test_diff_view_renders_its_hunks_and_on_scroll_on_pane_focus_fire():
    scrolls = []
    panes = []
    hunks = [{"left_start": 1, "right_start": 1, "rows": [{"kind": "Changed", "left": "old", "right": "new"}]}]
    app = App(
        40,
        8,
        view=lambda: DiffView(
            "old",
            "new",
            hunks,
            id="diff",
            left_label="before",
            right_label="after",
            on_scroll=lambda scroll_offset: scrolls.append(scroll_offset),
            on_pane_focus=lambda pane: panes.append(pane),
        ),
    )
    ui = harness(app)
    diff = ui.find(id="diff", role="diff_view")
    assert diff.get("hunks") == hunks
    ui.assert_text("before", "after", "old", "new")
    ui.dispatch({"DiffView": ["diff", {"Scrolled": {"scroll_offset": 1}}]})
    assert scrolls == [1]
    ui.dispatch({"DiffView": ["diff", {"PaneFocused": {"pane": "Right"}}]})
    assert panes == ["Right"]


def test_progress_renders_its_value_label_cancellable_fields_with_no_events():
    app = App(20, 3, view=lambda: Progress(0.5, id="prog", label="Exporting...", cancellable=True))
    ui = harness(app)
    prog = ui.find(id="prog", role="progress")
    assert prog.get("value") == 0.5
    assert prog.get("label") == "Exporting..."
    assert prog.get("cancellable") is True
    ui.assert_text("Exporting...")


def test_progress_omits_value_when_indeterminate():
    app = App(20, 3, view=lambda: Progress(None, id="prog"))
    ui = harness(app)
    prog = ui.find(id="prog", role="progress")
    assert prog.get("value") is None
