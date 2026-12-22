"""Black-box coverage for `App.show_folder_dialog`/`show_file_open_dialog`/
`show_file_save_dialog`: a `Button`'s `on_click` opens the picker (no
`ReentrantCallError`), the headless host's scripted picker
(`queue_dialog_events`) stands in for the platform dialog, and the chosen
path reaches `on_result` and the next render.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_file_dialogs.py
"""

import pytest

from quadraui.app import App, Button, Column, Text


_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def _key(key):
    return {"KeyPressed": {"key": key, "modifiers": _NO_MODS, "repeat": False}}


def _char(ch):
    return _key({"Char": ch})


def _click_text(app, needle):
    for row, line in enumerate(app.screen().splitlines()):
        col = line.find(needle)
        if col != -1:
            app.push_event(
                {"MouseDown": {"button": "Left", "position": {"x": col + 0.5, "y": row}, "modifiers": {}}}
            )
            app.step()
            return
    raise AssertionError(f"{needle!r} not found on screen")


def _app_with_destination(root):
    """An export-destination row: a Browse button and the chosen folder."""
    state = {"chosen": None}
    app_ref = []

    def browse():
        app_ref[0].show_folder_dialog(
            title="Export to", initial_dir=root, on_result=lambda path: state.update(chosen=path)
        )

    def view():
        label = state["chosen"] if state["chosen"] is not None else "(none)"
        return Column(
            Button("Browse", on_click=browse, id="dest:browse"),
            Text(f"Dest: {label}", id="dest:label"),
        )

    app = App(80, 20, view=view)
    app_ref.append(app)
    return app, state


def test_browse_button_picks_a_folder_and_renders_it(tmp_path):
    (tmp_path / "targetdir").mkdir()
    app, state = _app_with_destination(str(tmp_path))
    app.step()
    assert app.screen_contains("Dest: (none)")

    app.qui.queue_dialog_events([_char("t"), _char("a"), _char("r"), _char("g"), _key({"Named": "Enter"})])
    _click_text(app, "Browse")

    assert state["chosen"] == str(tmp_path / "targetdir")
    assert app.screen_contains("targetdir")


def test_browse_button_cancel_leaves_the_destination_unset(tmp_path):
    app, state = _app_with_destination(str(tmp_path))
    app.step()

    app.qui.queue_dialog_events([_key({"Named": "Escape"})])
    _click_text(app, "Browse")

    assert state["chosen"] is None
    assert app.screen_contains("Dest: (none)")


def test_show_file_save_dialog_from_a_callback_reports_the_seeded_name(tmp_path):
    results = []
    app_ref = []

    def save():
        app_ref[0].show_file_save_dialog(
            initial_dir=str(tmp_path), initial_filename="out.csv", on_result=results.append
        )

    app = App(80, 20, view=lambda: Button("Save as", on_click=save, id="save"))
    app_ref.append(app)
    app.step()

    app.qui.queue_dialog_events([_key({"Named": "Enter"})])
    _click_text(app, "Save as")

    assert results == [str(tmp_path / "out.csv")]


@pytest.mark.asyncio
async def test_show_folder_dialog_without_on_result_returns_a_future(tmp_path):
    (tmp_path / "targetdir").mkdir()
    app = App(80, 20, view=lambda: Text("idle", id="t"))
    app.qui.queue_dialog_events([_char("t"), _char("a"), _char("r"), _char("g"), _key({"Named": "Enter"})])

    future = app.show_folder_dialog(initial_dir=str(tmp_path))
    app.step()

    assert await future == str(tmp_path / "targetdir")
