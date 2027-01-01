"""Black-box coverage for `quadraui/examples/db_client_app.py`, the Python port of the
Beekeeper-Studio-style SQL client.

Every feature is driven through the real `event -> handle -> render` path on
`quadraui.testing`'s harness and asserted on what painted -- a click target is
found from the screen text or a widget id, never a hardcoded coordinate. A few
leaves have no harness verb (a form field, a chart bar); those take a raw
`UiEvent` through `h.dispatch`, the harness's own escape hatch.

    maturin develop
    pytest quadraui-py/tests/test_db_client_app.py
"""

import importlib.util
import pathlib
import sys
import time

import pytest

from quadraui.testing import harness

_EXAMPLE_PATH = pathlib.Path(__file__).resolve().parent.parent / "python" / "quadraui" / "examples" / "db_client_app.py"


def _load_example():
    spec = importlib.util.spec_from_file_location("db_client_app", _EXAMPLE_PATH)
    module = importlib.util.module_from_spec(spec)
    # `from __future__ import annotations` dataclasses resolve their string
    # annotations through `sys.modules[module.__name__]`.
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="module")
def dbmod():
    return _load_example()


@pytest.fixture
def db(dbmod):
    return dbmod.DbClientApp(100, 30)


@pytest.fixture
def h(db):
    return harness(db.app)


def click_activity_item(h, glyph):
    """Clicks an activity-bar icon: the glyph in the leftmost three columns."""
    lines = h.screen_lines()
    for y in range(len(lines) - 1, -1, -1):
        x = lines[y][:3].find(glyph)
        if x >= 0:
            h.click_at(x, y)
            return
    raise AssertionError(f"no {glyph!r} on the activity bar\n{h.screen()}")


def click_settings_gear(h):
    click_activity_item(h, "S")


def toolbar_button(h, label):
    return h.find(id="db:toolbar", role="toolbar").button(label)


def open_table_from_tree(db, h, path):
    db.tree_cursor = path
    h.refresh()
    h.press("Enter")


# --- fixtures -----------------------------------------------------------------


def test_the_fixtures_match_the_other_ports(dbmod):
    assert [c.name for c in dbmod.CONNECTIONS] == ["Local Postgres", "Analytics (read-only)"]
    assert [c.schema for c in dbmod.CONNECTIONS] == ["public", "analytics"]
    assert [c.ssl for c in dbmod.CONNECTIONS] == [False, True]
    assert dbmod.columns_for("orders") == [
        ("id", "INTEGER PK"),
        ("user_id", "INTEGER FK"),
        ("total_cents", "INTEGER"),
        ("placed_at", "TIMESTAMP"),
    ]
    assert dbmod.rows_for("users")[0] == ["1", "Ada Lovelace", "ada@example.com", "2024-01-03"]
    assert dbmod.rows_for("sessions") == [["1", "1", "08:59:50", "612"]]
    assert dbmod.ROW_LIMIT_OPTIONS == [50, 100, 250, 500, 1000]
    assert dbmod.AppSettings().row_limit == 100


# --- schema tree ----------------------------------------------------------------


def test_the_schema_tree_lists_the_active_connections_tables(h):
    h.assert_text("users", "orders", "products")


def test_the_tree_lists_every_connection_schema_and_table_with_the_active_table_starred(h):
    h.assert_text("EXPLORER", "CONNECTIONS", "Local Postgres", "public", "users *", "Analytics")


def test_left_collapses_the_cursored_schema_row_and_right_re_expands_it(db, h):
    db.tree_cursor = [0, 0]
    h.refresh()
    h.press("Left")
    h.assert_not_text("orders")
    h.press("Right")
    h.assert_text("orders")


def test_enter_on_a_table_of_the_other_connection_switches_connection_and_opens_it(db, h):
    open_table_from_tree(db, h, [1, 0, 0])  # events
    assert db.connection_idx == 1
    assert db.selected_table == "events"


def test_enter_on_the_cursored_table_loads_its_rows_and_its_select(db, h):
    open_table_from_tree(db, h, [0, 0, 1])  # orders
    assert db.selected_table == "orders"
    h.assert_text("SELECT * FROM orders", "4299")


def test_a_right_click_on_a_table_row_opens_a_context_menu_whose_item_opens_that_table(db, h):
    h.dispatch({"Tree": ["db:tree", {"ContextMenuRequested": {"path": [0, 0, 2], "position": {"x": 2, "y": 2}}}]})
    h.assert_text("Open products", "Copy table name")
    h.click_text("Open products")
    assert db.selected_table == "products"
    h.assert_text("7999")


# --- connection combo box ---------------------------------------------------------


def _commit_connection(h, name):
    h.dispatch({"Form": ["db:connection", {"ComboBoxTextChanged": {"id": "db:connection", "value": name}}]})
    h.dispatch({"Form": ["db:connection", {"ComboBoxCommitted": {"id": "db:connection", "value": name}}]})


def test_committing_a_different_connection_in_the_combo_box_opens_its_first_table(db, h):
    _commit_connection(h, "Analytics (read-only)")
    assert db.connection.name == "Analytics (read-only)"
    assert db.selected_table == "events"
    h.assert_text("sessions", "events *")


def test_switching_connections_shows_a_connected_toast(h):
    _commit_connection(h, "Analytics (read-only)")
    h.assert_text("Connected: Analytics (read-only)")


def test_the_list_grid_toggle_switches_the_sidebar_between_the_tree_and_a_connections_grid(db, h):
    h.assert_text("▾")
    h.find(id="db:sidebar:view:grid").click()
    assert db.sidebar_view_mode == "Grid"
    grid = h.find(id="db:conngrid", role="icon_grid")
    labels = [item["label"]["spans"][0]["text"] for item in grid["items"]]
    assert labels == ["Local Postgres — 3 tables", "Analytics (read-only) — 2 tables"]
    h.assert_not_text("▾")
    h.find(id="db:sidebar:view:tree").click()
    assert db.sidebar_view_mode == "Tree"


def test_activating_a_card_in_the_connections_grid_switches_the_connection(db, h):
    h.find(id="db:sidebar:view:grid").click()
    h.focus("db:conngrid")
    h.press("Right")
    h.press("Enter")
    assert db.connection.name == "Analytics (read-only)"


# --- toolbar ------------------------------------------------------------------------


def test_the_toolbar_is_one_group_plus_a_separator(h):
    bar = h.find(id="db:toolbar", role="toolbar")
    assert bar.button_labels == ["Save", "Run", "Auto-run", "Format", "New Conn", "Export"]


def test_the_run_button_runs_the_query(db, h):
    toolbar_button(h, "Run").click()
    h.assert_text("ran query against users")


def test_a_window_too_narrow_for_the_toolbar_folds_it_behind_a_chevron_whose_menu_runs_the_action(dbmod):
    db = dbmod.DbClientApp(45, 30)
    h = harness(db.app)
    h.assert_not_text("Export")
    h.click_text("»")
    h.assert_text("Export")
    h.click_text("Export")
    assert db.pane == "export"


def test_format_upper_cases_sql_keywords(db, h):
    db.doc.set_text("select  *   from users limit 5;")
    h.refresh()
    toolbar_button(h, "Format").click()
    assert db.doc.get_text() == "SELECT * FROM users LIMIT 5;"
    h.assert_text("formatted SQL")


def test_auto_run_toggles_and_once_on_an_edit_in_the_editor_re_runs_the_query(db, h):
    assert db.auto_run is False
    toolbar_button(h, "Auto-run").click()
    assert db.auto_run is True
    db.message = ""
    h.focus("db:editor")
    h.type("x")
    assert db.message.startswith("ran query against users")


# --- SQL editor ----------------------------------------------------------------------


def test_typing_while_the_editor_is_focused_edits_its_buffer(db, h):
    db.doc.set_text("SELECT 1")
    h.refresh()
    h.focus("db:editor")
    before = db.doc.get_text()
    h.type(";")
    assert db.doc.get_text() != before
    assert ";" in db.doc.get_text()
    h.assert_text(";")


def test_backspace_while_the_editor_is_focused_deletes_the_character_before_the_cursor(db, h):
    db.doc.set_text("SELECT 1;")
    h.refresh()
    h.focus("db:editor")
    h.press("End", ctrl=True)
    h.press("Backspace")
    assert db.doc.get_text() == "SELECT 1"


def test_typing_a_prefix_opens_the_completions_popup_and_activating_an_item_replaces_the_prefix(db, h):
    db.doc.set_text("SEL")
    h.refresh()
    h.focus("db:editor")
    h.press("End", ctrl=True)
    h.type("E")
    h.qui.step()
    h.assert_text("SELECT", "keyword")
    h.dispatch({"CompletionItemActivated": ["db:completions", 0]})
    h.qui.step()
    assert db.doc.get_text() == "SELECT "
    h.assert_not_text("keyword")


def test_completions_list_tables_and_columns_by_case_insensitive_prefix_and_exclude_an_exact_match(db, h):
    db.doc.set_text("")
    h.refresh()
    h.focus("db:editor")
    h.type("us")
    h.qui.step()
    h.assert_text("users", "user_id", "table", "column")
    h.type("ers")
    h.qui.step()
    h.assert_not_text("table")


def test_escape_closes_the_completions_popup_without_changing_the_text(db, h):
    db.doc.set_text("")
    h.refresh()
    h.focus("db:editor")
    h.type("ord")
    h.qui.step()
    h.assert_text("orders")
    h.press("Escape")
    h.qui.step()
    h.assert_not_text("table")
    assert db.doc.get_text() == "ord"


def test_typing_q_while_the_editor_is_focused_lands_in_the_buffer_and_does_not_quit(db, h):
    h.focus("db:editor")
    h.type("q")
    assert "q" in db.doc.get_text()
    assert h.step() is True


def test_a_bare_q_or_escape_with_nothing_focused_still_quits(dbmod):
    db1 = dbmod.DbClientApp(100, 30)
    harness(db1.app).press("q")
    assert db1.app.step() is False
    db2 = dbmod.DbClientApp(100, 30)
    harness(db2.app).press("Escape")
    assert db2.app.step() is False


def test_the_editor_shows_the_open_tables_select_with_its_line_number(h):
    h.assert_text("1 SELECT * FROM users LIMIT 100;")


# --- results table -----------------------------------------------------------------------


def test_dragging_a_column_divider_resizes_the_results_table(db, h):
    open_table_from_tree(db, h, [0, 0, 0])
    lines = h.screen_lines()
    header_y = next(i for i, line in enumerate(lines) if "ID" in line and "EMAIL" in line)
    line = lines[header_y]
    # The first "│" is the sidebar divider; the table's own left edge follows
    # it, and its first column separator comes after that.
    split_divider = line.index("│")
    table_edge = line.index("│", split_divider + 1)
    divider_x = line.index("│", table_edge + 1)
    h.drag_at((divider_x, header_y), (divider_x + 6, header_y))
    assert any(w is not None for w in db.column_overrides), db.column_overrides


def test_a_right_click_on_a_results_row_opens_a_context_menu_that_reports_the_copy(db, h):
    h.dispatch({"DataTable": ["db:results", {"ContextMenuRequested": {"idx": 0, "position": {"x": 2, "y": 2}}}]})
    h.assert_text("Copy row")
    h.click_text("Copy row")
    assert db.message == "copied row 0"


def test_the_results_table_is_bordered_and_striped_with_the_first_row_selected(h):
    table = h.find(id="db:results", role="data_table")
    assert table["bordered"] is True
    assert table["striped"] is True
    assert table["selected_idx"] == 0
    assert table["row_height"] == 28
    assert table["cell_padding_x"] == 1


def test_on_a_pixel_host_the_results_cell_padding_is_eight_pixels(dbmod):
    db = dbmod.DbClientApp(100, 30, pixel_host=True)
    table = harness(db.app).find(id="db:results", role="data_table")
    assert table["cell_padding_x"] == 8


def test_the_status_bar_shows_the_connection_table_and_row_count(h):
    status = h.find(id="db:status")
    for text in ("Local Postgres", "users", "3 rows"):
        assert text in status.text


# --- tab bar ---------------------------------------------------------------------------------


def test_opening_a_second_table_adds_a_tab_and_keeps_the_first(db, h):
    db.open_table("orders", move_cursor=True)
    h.refresh()
    h.assert_text("users×", "orders×")
    assert db.open_tabs == ["users", "orders"]
    assert db.active_tab_idx == 1


def test_clicking_an_inactive_tab_activates_it(db, h):
    db.open_table("orders", move_cursor=True)
    h.refresh()
    h.click_text("users×")
    assert db.selected_table == "users"
    assert db.active_tab_idx == 0


def test_a_real_drag_on_the_tab_bar_reorders_the_tabs(db, h):
    db.open_table("orders", move_cursor=True)
    h.refresh()
    y = next(i for i, line in enumerate(h.screen_lines()) if "users×" in line and "orders×" in line)
    line = h.screen_lines()[y]
    h.drag_at((line.index("users×"), y), (line.index("orders×") + 3, y))
    assert db.open_tabs == ["orders", "users"]


def test_closing_the_active_last_tab_lands_on_its_left_neighbour_and_the_last_tab_clears_the_view(db):
    db.open_table("orders", move_cursor=True)
    db.open_table("products", move_cursor=True)
    assert db.open_tabs == ["users", "orders", "products"]
    db.close_tab(2)
    assert db.selected_table == "orders"
    db.close_tab(1)
    db.close_tab(0)
    assert db.open_tabs == []
    assert db.selected_table is None


def test_closing_an_active_middle_tab_lands_on_its_left_neighbour(db):
    db.open_table("orders", move_cursor=True)
    db.open_table("products", move_cursor=True)
    db.activate_tab(1)
    db.close_tab(1)
    assert db.open_tabs == ["users", "products"]
    assert db.selected_table == "users"


def test_closing_the_active_first_tab_lands_on_the_new_first_tab(db):
    db.open_table("orders", move_cursor=True)
    db.activate_tab(0)
    db.close_tab(0)
    assert db.open_tabs == ["orders"]
    assert db.selected_table == "orders"


def test_the_active_tab_carries_the_reference_accent(h):
    assert h.find(id="db:tabs", role="tab_bar")["active_accent"] == {"r": 0, "g": 120, "b": 212, "a": 255}


# --- menu bar ----------------------------------------------------------------------------------


def test_the_menu_bar_shows_its_menus_and_edit_lists_its_items(h):
    h.assert_text("File", "Edit", "Query", "View", "Help")
    h.click_text("Edit")
    h.assert_text("Undo", "Redo", "Cut", "Copy", "Paste", "Select All")


def test_edit_select_all_then_cut_empties_the_editor_and_undo_restores_it(db, h):
    db.doc.set_text("SELECT 1;")
    h.refresh()
    h.click_text("Edit")
    h.click_text("Select All")
    h.click_text("Edit")
    h.click_text("Cut")
    assert db.doc.get_text() == ""
    h.click_text("Edit")
    h.click_text("Undo")
    assert db.doc.get_text() == "SELECT 1;"


def _wait_for_clipboard_text(actions, expected, attempts=50, delay=0.01):
    """Polls `actions.clipboard_read_text()` until it matches `expected` or
    `attempts` is exhausted, since a real system clipboard write
    (`arboard`, or a background `wl-copy`/`xclip`/`xsel` call) can land a
    moment after `clipboard_write_text` returns -- see
    `test_clipboard.py`'s own roundtrip-tolerance doc for why. Returns
    whether it converged, so a caller can skip rather than flake on an
    environment with no working clipboard at all."""
    for _ in range(attempts):
        if actions.clipboard_read_text() == expected:
            return True
        time.sleep(delay)
    return False


def test_edit_paste_inserts_the_system_clipboards_text(db, h):
    db.doc.set_text("")
    db.app.actions.clipboard_write_text("SELECT 1;")
    if not _wait_for_clipboard_text(db.app.actions, "SELECT 1;"):
        pytest.skip("no working system clipboard in this environment")
    h.refresh()
    h.click_text("Edit")
    h.click_text("Paste")
    assert db.doc.get_text() == "SELECT 1;"


def test_edit_copy_then_paste_roundtrips_the_selection(db, h):
    db.doc.set_text("SELECT 1;")
    h.refresh()
    h.click_text("Edit")
    h.click_text("Select All")
    h.click_text("Edit")
    h.click_text("Copy")
    if not _wait_for_clipboard_text(db.app.actions, "SELECT 1;"):
        pytest.skip("no working system clipboard in this environment")
    db.doc.set_text("")
    h.refresh()
    h.click_text("Edit")
    h.click_text("Paste")
    assert db.doc.get_text() == "SELECT 1;"


def test_file_save_query_activates_the_same_action_as_the_toolbars_save(db, h):
    h.click_text("File")
    h.click_text("Save Query")
    assert db.message == "query saved"


def test_query_run_query_re_runs_the_active_tables_query(h):
    h.click_text("Query")
    h.click_text("Run Query")
    h.assert_text("ran query against users")


def test_the_menu_bar_is_the_title_bars_top_row_and_the_status_bar_is_the_last_row(h):
    lines = [line for line in h.screen_lines()]
    while lines and not lines[-1].strip():
        lines.pop()
    assert "File" in lines[0] and "View" in lines[0]
    assert "Local Postgres" in lines[-1] and "rows" in lines[-1]


def test_ctrl_s_saves_like_file_save_query(db, h):
    h.press("s", ctrl=True)
    assert db.message == "query saved"


def test_ctrl_t_and_ctrl_w_reach_the_menu_handlers(db, h):
    calls = []
    original = db.on_menu_activate
    db.on_menu_activate = lambda item: (calls.append(item), original(item))
    h.press("t", ctrl=True)
    h.press("w", ctrl=True)
    assert calls == ["menu:file:new-query", "menu:file:close-tab"]


def test_cmd_answers_like_ctrl_for_shortcuts(db, h):
    calls = []
    original = db.on_menu_activate
    db.on_menu_activate = lambda item: (calls.append(item), original(item))
    h.press("t", meta=True)
    assert calls == ["menu:file:new-query"]
    h.press("k", meta=True)
    assert db.pane == "palette"


# --- command center and palette -----------------------------------------------------------------


def test_the_command_center_shows_the_connection_and_table_as_its_search_label(db, h):
    open_table_from_tree(db, h, [0, 0, 1])
    h.assert_text("Local Postgres / orders")


def test_clicking_the_command_centers_search_label_opens_the_palette(db, h):
    h.click_text("Local Postgres / users")
    assert db.pane == "palette"
    h.assert_text("Go to anywhere")


def test_ctrl_k_opens_the_palette_and_typing_filters_it(db, h):
    h.press("k", ctrl=True)
    assert db.pane == "palette"
    h.assert_text("Run query", "orders", "Format SQL")
    h.focus("db:palette")
    h.type("ord")
    assert db.palette_query == "ord"
    h.assert_text("orders")
    h.assert_not_text("Format SQL")


def test_confirming_a_filtered_palette_item_runs_it_and_closes_the_palette(db, h):
    h.press("k", ctrl=True)
    h.focus("db:palette")
    h.type("orders")
    h.press("Enter")
    assert db.selected_table == "orders"
    assert db.pane is None
    h.assert_not_text("Go to anywhere")


def test_escape_closes_the_palette_without_running_anything(db, h):
    h.press("k", ctrl=True)
    h.focus("db:palette")
    h.type("orders")
    h.press("Escape")
    assert db.pane is None
    assert db.selected_table == "users"


def test_ctrl_k_gives_the_palette_input_focus_so_typing_works_with_no_click_first(db, h):
    h.press("k", ctrl=True)
    db.app.qui.step()  # the queued focus move lands once the key event returns
    h.refresh()
    h.type("ER diagram")
    h.press("Enter")
    assert db.active_tab_kind == "er"


def test_the_palette_lists_the_action_set_in_order(dbmod, db, h):
    labels = [label for label, _ in db.palette_actions()]
    assert labels[:10] == [
        "Run query",
        "Format SQL",
        "New connection",
        "Compare schema...",
        "Open ER diagram",
        "New Query (multi-statement)",
        "Open Performance tab",
        "Export results...",
        "Toggle AI Assistant",
        "Open Terminal",
    ]
    assert labels[10:] == ["users", "orders", "products", "events", "sessions"]


# --- shell chrome -----------------------------------------------------------------------------


def test_the_activity_bar_switches_the_sidebar_panel_and_explorer_brings_the_tree_back(db, h):
    h.assert_text("EXPLORER", "CONNECTIONS")
    click_activity_item(h, "H")
    assert db.active_panel == "panel:history"
    h.assert_text("QUERY HISTORY", "Recent queries")
    h.assert_not_text("CONNECTIONS")
    click_activity_item(h, "D")
    assert db.active_panel == "panel:connections"
    h.assert_text("CONNECTIONS")


def test_status_messages_are_logged_to_the_output_tab(db, h):
    h.assert_text("OUTPUT", "TERMINAL")
    db.open_table("orders", move_cursor=False)
    h.refresh()
    assert "opened orders" in db.output_log
    h.assert_text("opened orders")


def test_view_toggle_sidebar_and_toggle_bottom_panel_use_the_shell_control(db, h):
    def settle():
        db.app.qui.step()
        h.refresh()

    h.assert_text("CONNECTIONS", "OUTPUT")
    h.click_text("View")
    h.click_text("Toggle Sidebar")
    settle()
    h.assert_not_text("CONNECTIONS")
    h.click_text("View")
    h.click_text("Toggle Bottom Panel")
    settle()
    h.assert_not_text("OUTPUT")
    h.click_text("View")
    h.click_text("Toggle Sidebar")
    settle()
    h.assert_text("CONNECTIONS")


def test_ctrl_b_toggles_the_sidebar(db, h):
    h.assert_text("CONNECTIONS")
    h.press("b", ctrl=True)
    db.app.qui.step()
    h.refresh()
    h.assert_not_text("CONNECTIONS")
    h.press("b", ctrl=True)
    db.app.qui.step()
    h.refresh()
    h.assert_text("CONNECTIONS")


def test_the_theme_pins_the_chrome_tokens(dbmod):
    assert dbmod.APP_THEME["accent_fg"] == "#0078d4"
    assert dbmod.APP_THEME["tab_bar_bg"] == "#191919"
    assert dbmod.APP_THEME["separator"] == "#3a3a3a"


def test_nerd_fonts_stay_off_by_default_and_opt_in_through_enable_nerd_fonts_guess(db):
    assert db.app.qui.nerd_fonts_enabled() is False
    db.enable_nerd_fonts_guess()
    assert db.app.qui.nerd_fonts_enabled() is (sys.platform != "win32")


# --- settings -------------------------------------------------------------------------------


def test_the_settings_gear_opens_the_settings_pane(db, h):
    click_settings_gear(h)
    assert db.pane == "settings"
    h.assert_text("Row limit", "Auto-complete", "Connection string template")


def test_save_commits_every_changed_settings_field_and_cancel_discards_them(db, h):
    click_settings_gear(h)
    form = "db:settings:form"
    before = db.settings_draft.auto_complete
    h.dispatch({"Form": [form, {"DropdownChanged": {"id": "db:settings:row-limit", "selected_idx": 3}}]})
    h.dispatch({"Form": [form, {"ToggleChanged": {"id": "db:settings:auto-complete", "value": not before}}]})
    h.dispatch({"Form": [form, {"TextInputChanged": {"id": "db:settings:conn-string", "value": "mysql://edited"}}]})
    assert db.settings_draft.row_limit == 500
    assert db.settings_draft.auto_complete is (not before)
    assert db.settings_draft.conn_string_template == "mysql://edited"
    # Only the draft has moved until Save.
    assert db.settings.row_limit == 100

    h.click_text("Save", nth=1)  # the dialog's own button; the toolbar's Save paints first
    assert db.pane is None
    assert db.settings.row_limit == 500
    assert db.settings.conn_string_template == "mysql://edited"
    h.assert_text("LIMIT 500")

    click_settings_gear(h)
    h.dispatch({"Form": [form, {"DropdownChanged": {"id": "db:settings:row-limit", "selected_idx": 0}}]})
    assert db.settings_draft.row_limit == 50
    h.click_text("Cancel")
    assert db.pane is None
    assert db.settings.row_limit == 500, "Cancel must not commit the draft"


def test_saving_settings_shows_a_toast(h):
    click_settings_gear(h)
    h.click_text("Save", nth=1)  # the dialog's own button; the toolbar's Save paints first
    h.assert_text("Settings saved")


def test_the_default_row_limit_drives_the_default_query(db, h):
    assert db.settings.row_limit == 100
    h.assert_text("LIMIT 100")


# --- new connection -----------------------------------------------------------------------------


def test_new_conn_opens_the_pane_and_connect_adds_a_labelled_connection_and_switches_to_it(db, h):
    toolbar_button(h, "New Conn").click()
    assert db.pane == "new_connection"
    h.assert_text("Name", "Type", "SQLite", "Postgres", "MySQL", "Host", "Port", "Password", "Connect")
    form = "db:newconn:form"
    h.dispatch({"Form": [form, {"TextInputChanged": {"id": "db:newconn:name", "value": "Prod"}}]})
    h.dispatch({"Form": [form, {"TextInputChanged": {"id": "db:newconn:user", "value": "ada"}}]})
    h.dispatch({"Form": [form, {"RadioChanged": {"id": "db:newconn:type", "selected": 2}}]})
    h.dispatch({"Form": [form, {"NumberChanged": {"id": "db:newconn:port", "value": 3307}}]})
    h.click_text("Connect ")
    assert db.pane is None
    assert db.connection.name == "Prod (MySQL ada@localhost:3307)"
    h.assert_text("Connected: Prod (MySQL ada@localhost:3307)")


def test_new_conn_label_carries_ssl_and_auth_markers(dbmod):
    draft = dbmod.NewConnectionDraft(name="Stage", host="db", port=5433, user="u", password="p", ssl=True)
    assert draft.label() == "Stage (Postgres u@db:5433, SSL, auth)"


def test_new_conn_refuses_an_empty_name_with_an_error_toast(db, h):
    toolbar_button(h, "New Conn").click()
    h.click_text("Connect ")
    assert db.pane == "new_connection", "the pane stays open"
    h.assert_text("Connection needs a name")


def test_the_new_connection_form_defaults_to_postgres_on_5432(dbmod):
    draft = dbmod.NewConnectionDraft()
    assert (dbmod.CONNECTION_TYPE_LABELS[draft.type_idx], draft.host, draft.port) == ("Postgres", "localhost", 5432)


# --- export wizard --------------------------------------------------------------------------------


def test_the_export_wizard_guards_on_having_no_open_table_with_a_toast(db, h):
    db.close_tab(0)
    h.refresh()
    h.click_text("Query")
    h.click_text("Export Results...")
    assert db.pane is None
    h.assert_text("Run a query with results first")


def test_export_walks_format_destination_progress_and_ends_in_a_completion_toast(db, h):
    h.click_text("Query")
    h.click_text("Export Results...")
    assert db.pane == "export"
    assert db.export.step == "Format"
    h.assert_text('Export 3 rows from "users"')

    form = "db:export:form"
    h.dispatch({"Form": [form, {"DropdownChanged": {"id": "db:export:format", "selected_idx": 1}}]})
    h.dispatch({"Form": [form, {"ToggleChanged": {"id": "db:export:headers", "value": False}}]})
    assert db.export.format_idx == 1
    assert db.export.include_headers is False

    h.click_text("[ Next ]")
    assert db.export.step == "Destination"
    h.assert_text("users.json")

    # The toolbar's Export button paints first, so the dialog's is the second.
    h.click_text("[ Export ]", nth=1)
    assert db.export.step == "Progress"
    assert db.export.progress_pct == 0
    h.assert_text("Exporting... 0%")
    h.tick(3)
    assert 0 < db.export.progress_pct < 100
    h.tick(10)
    assert db.export.progress_pct == 100
    h.assert_text("Exporting... 100%")

    h.click_text("[ Done ]")
    assert db.pane is None
    h.assert_text("Exported 3 rows to users.json")


def test_back_on_the_destination_step_keeps_the_format_choice(db, h):
    h.click_text("Query")
    h.click_text("Export Results...")
    h.dispatch({"Form": ["db:export:form", {"DropdownChanged": {"id": "db:export:format", "selected_idx": 2}}]})
    h.click_text("[ Next ]")
    h.click_text("[ Back ]")
    assert db.export.step == "Format"
    assert db.export.format_idx == 2


def test_cancel_on_the_format_step_closes_the_wizard_without_exporting(db, h):
    h.click_text("Query")
    h.click_text("Export Results...")
    h.click_text("[ Cancel ]")
    assert db.pane is None
    assert db.message == "export cancelled"


def test_the_destination_is_typed_into_a_text_field_and_shows_in_the_preview(db, h):
    toolbar_button(h, "Export").click()
    h.click_text("[ Next ]")
    h.focus("db:export:destination")
    h.type("/out")
    assert db.export.destination == "~/Downloads/out"
    h.assert_text("~/Downloads/out/users.csv")


def test_the_export_button_opens_the_wizard(db, h):
    toolbar_button(h, "Export").click()
    assert db.pane == "export"


# --- schema diff -------------------------------------------------------------------------------------


def open_query_menu_item(h, label):
    h.click_text("Query")
    h.click_text(label)


def test_the_schema_diff_pane_shows_added_removed_and_changed_columns(db, h):
    open_query_menu_item(h, "Compare Schema...")
    assert db.active_tab_kind == "diff"
    h.assert_text("Local Postgres (current)", "proposed")
    h.assert_text("VARCHAR(255)")  # the changed name column
    h.assert_text("updated_at", "metadata")  # the added columns
    h.assert_text("created_at")  # the dropped column is still on the left


def test_the_schema_diff_row_kinds_follow_the_column_transform(dbmod):
    _, _, hunks = dbmod.build_schema_diff("users")
    kinds = [(r["kind"], (r["left"] or r["right"]).split()[0]) for r in hunks[0]["rows"]]
    assert kinds == [
        ("Same", "id"),
        ("Changed", "name"),
        ("Same", "email"),
        ("Removed", "created_at"),
        ("Added", "updated_at"),
        ("Added", "metadata"),
    ]


def test_compare_schema_with_no_open_table_says_so_instead_of_opening(db, h):
    db.close_tab(0)
    h.refresh()
    open_query_menu_item(h, "Compare Schema...")
    assert db.pane is None
    assert db.message == "open a table before comparing its schema"


def test_closing_the_schema_diff_tab_returns_to_the_query_tab_and_the_toolbar_is_hidden_meanwhile(db, h):
    open_query_menu_item(h, "Compare Schema...")
    assert db.active_tab_kind != "query"
    h.find(id="db:tabs")
    with pytest.raises(Exception):
        h.find(id="db:toolbar")
    db.close_tab(db.active_tab_idx)
    h.refresh()
    assert db.open_tabs == ["users"]
    h.find(id="db:toolbar")
    h.assert_text("SELECT")


# --- performance --------------------------------------------------------------------------------------


def test_the_performance_pane_shows_a_bar_chart_of_the_initial_runs(db, h):
    open_query_menu_item(h, "Performance")
    assert db.active_tab_kind == "perf"
    h.assert_text("8 runs", "avg 57ms", "last 55ms", "Run benchmark", "ms")
    assert any(ch in h.screen() for ch in "█▇▆▅▄▃▂▁"), h.screen()


def test_run_benchmark_appends_a_run_and_caps_the_history_at_ten(db, h):
    db.open_pane("performance")
    h.refresh()
    h.find(id="db:perf-run").click()
    assert len(db.perf_runs) == 8
    assert db.benchmark_running
    h.tick(12)
    assert len(db.perf_runs) == 9
    assert not db.benchmark_running
    h.assert_text("9 runs")
    for _ in range(2):
        h.find(id="db:perf-run").click()
        h.tick(12)
    assert len(db.perf_runs) == 10
    assert (db.perf_runs[0].id, db.perf_runs[-1].id) == (2, 11)


def test_clicking_a_bar_reports_the_run(db, h):
    db.open_pane("performance")
    h.refresh()
    h.dispatch({"Chart": ["db:perf-chart", {"DataPointClicked": {"id": "db:perf-chart", "series_idx": 0, "data_idx": 1}}]})
    assert db.message == "run 2 (series 0) clicked"


def test_the_performance_mock_is_deterministic(dbmod):
    runs = [dbmod.PerfRun(i + 1, ms) for i, ms in enumerate(dbmod.PERF_INITIAL_RUN_MS)]
    assert dbmod.mock_next_run_ms(runs) == dbmod.mock_next_run_ms(list(runs))
    assert dbmod.mock_next_run_ms([]) >= 1


# --- ER diagram -----------------------------------------------------------------------------------------


def test_the_palettes_open_er_diagram_shows_the_table_cards_and_key_markers(db, h):
    h.press("k", ctrl=True)
    h.focus("db:palette")
    h.type("ER diagram")
    h.press("Enter")
    assert db.active_tab_kind == "er"
    h.assert_text("users", "orders", "Reset view", "\U0001f511", "\u21b3")


def test_arrow_keys_pan_the_er_diagram_and_plus_minus_zoom_it_once_focused(db, h):
    db.open_er_diagram()
    h.refresh()
    pan_before = (db.er.pan_x, db.er.pan_y)
    h.focus("db:er-diagram")
    h.press("Right")
    assert (db.er.pan_x, db.er.pan_y) != pan_before
    zoom_before = db.er.zoom
    h.press("+")
    assert db.er.zoom > zoom_before
    h.press("-")
    h.press("-")
    assert db.er.zoom < zoom_before


def test_dragging_the_er_diagram_pans_it_by_the_pointers_movement(db, h):
    db.open_er_diagram()
    h.refresh()
    x0, y0 = db.er.pan_x, db.er.pan_y
    h.drag_at((40, 12), (47, 15))
    assert (db.er.pan_x - x0, db.er.pan_y - y0) == (7, 3)
    assert db.er.zoom == 1, "a drag only pans"


def test_the_scroll_wheel_zooms_the_er_diagram(db, h):
    db.open_er_diagram()
    h.refresh()
    h.scroll_at(40, 12, 1)
    assert db.er.zoom > 1, "wheel up zooms in"
    h.scroll_at(40, 12, -1)
    h.scroll_at(40, 12, -1)
    assert db.er.zoom < 1, "wheel down zooms out"


def test_wheel_zoom_keeps_the_design_point_under_the_cursor_fixed(db, h):
    db.open_er_diagram()
    h.refresh()
    cursor = (40, 12)

    def design_point():
        return ((cursor[0] - db.er.pan_x) / db.er.zoom, (cursor[1] - db.er.pan_y) / db.er.zoom)

    before = design_point()
    db.er.zoom_at(1, *cursor)
    after = design_point()
    assert db.er.zoom > 1
    assert abs(after[0] - before[0]) < 1e-6 and abs(after[1] - before[1]) < 1e-6


def test_reset_view_restores_the_initial_pan_and_zoom(db, h):
    db.open_er_diagram()
    h.refresh()
    h.focus("db:er-diagram")
    h.press("Right")
    h.press("+")
    assert db.er.zoom != 1
    h.find(id="er:reset-view").click()
    assert (db.er.pan_x, db.er.pan_y, db.er.zoom) == (4, 4, 1)


def test_closing_the_er_diagram_tab_returns_to_the_query_tab_and_the_toolbar_is_hidden_meanwhile(db, h):
    db.open_er_diagram()
    h.refresh()
    assert db.active_tab_kind != "query"
    h.find(id="db:tabs")
    with pytest.raises(Exception):
        h.find(id="db:toolbar")
    db.close_tab(db.active_tab_idx)
    h.refresh()
    assert db.open_tabs == ["users"]
    h.find(id="db:toolbar")
    h.assert_text("SELECT")


def test_the_er_layout_is_the_fixed_design_layout(dbmod):
    assert [(t.name, t.x, t.y, t.width) for t in dbmod.ER_TABLES] == [
        ("users", 40, 40, 190),
        ("orders", 360, 40, 200),
        ("order_items", 360, 280, 210),
        ("products", 700, 280, 190),
    ]
    assert dbmod.ER_EDGES == [
        ("orders", "user_id", "users", "id"),
        ("order_items", "order_id", "orders", "id"),
        ("order_items", "product_id", "products", "id"),
    ]
    assert (dbmod.ER_DESIGN_WIDTH, dbmod.ER_DESIGN_HEIGHT, dbmod.ER_DEFAULT_PAN) == (940, 520, 4)
    assert dbmod.er_base_scale(940, 520, 8) == 1
    assert dbmod.er_base_scale(94, 52, 8) == 0.7  # the pixel floor
    assert dbmod.er_base_scale(94, 52, 1) == pytest.approx(0.1)  # the terminal floor


# --- terminal ----------------------------------------------------------------------------------------------


def test_the_terminal_pane_echoes_a_mocked_dt_response(db, h):
    db.open_pane("terminal")
    h.refresh()
    h.type("\\dt")
    h.press("Enter")
    h.assert_text("List of relations", "users", "orders", "products", "(3 rows)")
    assert db.terminal_input == ""


def test_backspace_edits_the_terminal_input_before_enter_submits_it(db, h):
    db.open_pane("terminal")
    h.refresh()
    h.type("help!")
    h.press("Backspace")
    assert db.terminal_input == "help"
    h.press("Enter")
    h.assert_text("You are using psql")


def test_typing_q_in_the_terminal_does_not_quit(db, h):
    db.open_pane("terminal")
    h.refresh()
    h.type("q")
    assert db.terminal_input == "q"
    assert h.step() is True


def test_closing_the_terminal_tab_returns_to_the_query_tab_and_the_toolbar_is_hidden_meanwhile(db, h):
    db.open_pane("terminal")
    h.refresh()
    assert db.active_tab_kind != "query"
    h.find(id="db:tabs")
    with pytest.raises(Exception):
        h.find(id="db:toolbar")
    db.close_tab(db.active_tab_idx)
    h.refresh()
    assert db.open_tabs == ["users"]
    h.find(id="db:toolbar")
    h.assert_text("SELECT")


def test_the_bottom_panels_terminal_tab_takes_keystrokes_and_shows_the_response(db, h):
    h.click_text("TERMINAL")
    assert db.bottom_tab == "bottom:terminal"
    h.type("\\dt")
    h.press("Enter")
    h.assert_text("List of relations", "(3 rows)")
    assert db.active_tab_kind == "query", "no terminal workspace tab opens"
    h.click_text("OUTPUT")
    assert db.bottom_tab == "bottom:output"


def test_view_show_terminal_panel_switches_the_bottom_panel_to_the_terminal_tab(db, h):
    h.click_text("View")
    h.click_text("Show Terminal Panel")
    db.app.qui.step()
    h.refresh()
    assert db.bottom_tab == "bottom:terminal"
    h.type("\\dt")
    h.press("Enter")
    h.assert_text("List of relations")


def test_the_canned_terminal_responses(dbmod):
    respond = dbmod.fake_terminal_response
    assert respond("") == []
    assert respond("\\q") == ["(this mock session stays open -- close the panel instead)"]
    assert respond("update users set x=1;") == ["UPDATE 1"]
    assert respond("foo") == ["psql: error: foo: command not found"]
    assert respond("foo;") == ['ERROR:  syntax error at or near "foo;"']


# --- multi-statement results ---------------------------------------------------------------------------------


def test_the_multi_statement_pane_shows_all_three_result_sets(dbmod):
    db = dbmod.DbClientApp(100, 44)
    h = harness(db.app)
    db.open_pane("multi_query")
    h.refresh()
    h.assert_text(
        "Result Set 1", "Ada Lovelace", "Result Set 2", "101", "Result Set 3", "SKU-100",
        "SELECT id, name, email FROM users LIMIT 3;",
    )


def test_a_multi_statement_section_collapses_from_its_header(dbmod):
    db = dbmod.DbClientApp(100, 44)
    h = harness(db.app)
    db.open_pane("multi_query")
    h.refresh()
    h.click_text("Result Set 1")
    assert db.multi_collapsed == [True, False, False]
    h.assert_not_text("Ada Lovelace")
    h.assert_text("Result Set 2")


def test_closing_the_multi_statement_pane_tab_returns_to_the_query_tab_and_the_toolbar_is_hidden_meanwhile(db, h):
    db.open_pane("multi_query")
    h.refresh()
    assert db.active_tab_kind != "query"
    h.find(id="db:tabs")
    with pytest.raises(Exception):
        h.find(id="db:toolbar")
    db.close_tab(db.active_tab_idx)
    h.refresh()
    assert db.open_tabs == ["users"]
    h.find(id="db:toolbar")
    h.assert_text("SELECT")


# --- dropped .sql files ----------------------------------------------------------------------------------------


def test_dropping_a_sql_file_loads_it_into_the_editor_and_other_files_are_ignored(db, h, tmp_path):
    sql = tmp_path / "report.sql"
    sql.write_text("SELECT id\nFROM orders;\n")
    h.dispatch({"FilesDropped": {"paths": [str(tmp_path / "notes.txt")], "position": {"x": 5, "y": 5}}})
    h.assert_not_text("FROM orders;")
    h.dispatch({"FilesDropped": {"paths": [str(tmp_path / "notes.txt"), str(sql)], "position": {"x": 5, "y": 5}}})
    h.assert_text("SELECT id", "FROM orders;")
    assert db.message == f"loaded {sql}"


def test_dropping_an_unreadable_sql_path_reports_the_failure_and_keeps_the_buffer(db, h):
    h.dispatch({"FilesDropped": {"paths": ["/nonexistent/x.sql"], "position": {"x": 1, "y": 1}}})
    assert db.message.startswith("failed to load ")
    h.assert_text("SELECT * FROM users")


# --- AI assistant ----------------------------------------------------------------------------------------------------


def test_view_toggle_ai_assistant_shows_the_chat_in_the_sidebar_and_back(db, h):
    h.click_text("View")
    h.click_text("Toggle AI Assistant")
    db.app.qui.step()
    h.refresh()
    assert db.active_panel == "panel:ai"
    h.assert_text("AI ASSISTANT", "Hi! I'm a", "Send")
    h.assert_not_text("CONNECTIONS")
    h.click_text("View")
    h.click_text("Toggle AI Assistant")
    db.app.qui.step()
    h.refresh()
    h.assert_text("CONNECTIONS")


def test_a_chat_message_gets_a_canned_reply_and_its_chip_loads_a_query(db, h):
    db.toggle_ai_panel()
    db.app.qui.step()
    h.refresh()
    h.focus("db:ai-chat")
    h.type("why is this slow")
    h.press("Enter")
    assert db.ai_chat.fields["transcript"][-1]["text"]["spans"][0]["text"] == "why is this slow"
    assert db.ai_chat.fields["busy"]
    h.tick(12)
    assert not db.ai_chat.fields["busy"]
    assert db.ai_chat.fields["transcript"][-2]["text"]["spans"][0]["text"] == "why is this slow"
    h.assert_text("Try one of these")
    assert [c.label for c in db.ai_chips] == ["CREATE INDEX idx_orders_user_id", "EXPLAIN ANALYZE SELECT ..."]
    h.click_text("CREATE INDEX")
    assert db.doc.get_text() == "CREATE INDEX CONCURRENTLY idx_orders_user_id ON orders (user_id);"


def test_the_assistants_reply_is_rendered_from_markdown_not_shown_raw(db, h):
    db.toggle_ai_panel()
    db.app.qui.step()
    h.refresh()
    h.focus("db:ai-chat")
    h.type("why is this slow")
    h.press("Enter")
    h.tick(12)
    reply = db.ai_chat.fields["transcript"][-1]
    assert reply["role"] == "Assistant"
    text = "".join(span["text"] for span in reply["text"]["spans"])
    assert "Is there an index" in text and "- Is there an index" not in text


def test_the_canned_replies_follow_the_scripted_rules(dbmod):
    assert dbmod.craft_ai_reply("any JOIN help")[1][0].label == "SELECT u.name, o.total_cents ..."
    assert dbmod.craft_ai_reply("describe the schema")[1][0].label == "SELECT * FROM information_schema.columns"
    reply, chips = dbmod.craft_ai_reply("hello")
    assert chips == [] and "scripted demo" in reply


def test_the_palette_offers_toggle_ai_assistant_before_open_terminal(db):
    labels = [label for label, _ in db.palette_actions()]
    assert labels.index("Toggle AI Assistant") == labels.index("Export results...") + 1
    assert labels.index("Open Terminal") == labels.index("Toggle AI Assistant") + 1


# --- time, line numbers and the folder picker ------------------------------------


def test_a_toast_dismisses_itself_after_a_few_seconds(db, h):
    db.push_toast("Settings saved", "Success")
    h.tick(1)
    h.assert_text("Settings saved")
    h.tick(10)
    h.assert_text("Settings saved")
    h.tick(40)
    h.assert_not_text("Settings saved")


def test_a_newer_toast_is_not_dismissed_by_an_older_ones_timer(db, h):
    db.push_toast("first", "Info")
    h.tick(30)
    db.push_toast("second", "Info")
    h.tick(15)
    h.assert_text("second")
    h.tick(40)
    h.assert_not_text("second")


def test_the_line_numbers_setting_shows_and_hides_the_editor_gutter(db, h):
    db.doc.set_text("SELECT 1;")
    h.refresh()
    assert db.doc.get_line_numbers()
    db.settings.line_numbers = False
    h.refresh()
    assert not db.doc.get_line_numbers()


def test_browse_puts_the_chosen_folder_in_the_export_destination(db, h):
    h.click_text("Query")
    h.click_text("Export Results...")
    h.click_text("[ Next ]")
    db.app.show_folder_dialog = lambda title=None, initial_dir=None, *, on_result=None: on_result("/tmp/out")
    h.click_text("[ Browse... ]")
    assert db.export.destination == "/tmp/out"


def test_reopening_a_workspace_tab_activates_the_existing_one(db, h):
    db.open_er_diagram()
    db.open_table("orders", move_cursor=True)
    db.open_er_diagram()
    h.refresh()
    assert db.open_tabs == ["users", "er", "orders"]
    assert db.active_tab_idx == 1


def test_clicking_tab_labels_switches_between_workspace_and_query_tabs(db, h):
    db.open_pane("terminal")
    h.refresh()
    h.click_text("users\u00d7")
    assert db.active_tab_kind == "query"
    h.find(id="db:toolbar")
    h.click_text("Terminal\u00d7")
    assert db.active_tab_kind == "term"


def test_the_columns_inspector_sits_beside_the_results_and_follows_the_active_table(db, h):
    h.find(id="db:results-split")
    h.find(id="db:columns")
    h.assert_text("COLUMN", "email")
    db.open_table("orders", move_cursor=True)
    h.refresh()
    h.assert_text("COLUMN", "user_")
