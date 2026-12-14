"""Black-box coverage for the app layer's `CodeEditor`/`Document`: a real
`EditorWidget` session (vim keys, undo, the built-in `:` command line)
behind the same "editor" wire leaf shape `quadraui.wire`'s `Editor`
`TypedDict` describes.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_code_editor.py
"""

from quadraui.app import App, CodeEditor, Column, Document

_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def _char(c, mods=None):
    return {"KeyPressed": {"key": {"Char": c}, "modifiers": mods or _NO_MODS, "repeat": False}}


def _named(name):
    return {"KeyPressed": {"key": {"Named": name}, "modifiers": _NO_MODS, "repeat": False}}


def _type(app, text):
    for c in text:
        app.push_event(_char(c))
        app.step()


def _focus(app, widget_id):
    app.push_event({"FocusChanged": widget_id})
    app.step()


def _editor_app(doc, **handlers):
    app = App(
        40,
        10,
        view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim", **handlers)),
        on_event=lambda e: app._focused_id == "ed" and doc.handle_key(e),
    )
    return app


def test_code_editor_renders_the_documents_text_through_the_editor_leaf():
    doc = Document("hello\nworld", "vim")
    app = _editor_app(doc)
    payload = app._render()["column"][0]["editor"]
    assert payload["id"] == "ed"
    assert app.screen_contains("hello")
    assert app.screen_contains("world")


def test_code_editor_typing_in_insert_mode_edits_the_document_and_fires_on_change():
    doc = Document("hi", "vim")
    changes = []
    app = _editor_app(doc, on_change=lambda text: changes.append(text))
    _focus(app, "ed")
    app.push_event(_char("i"))
    app.step()
    _type(app, "!!")
    assert changes == ["!hi", "!!hi"]
    assert doc.get_text() == "!!hi"


def test_code_editor_undo_reverts_the_last_change_and_fires_on_change_again():
    doc = Document("hi", "vim")
    changes = []
    app = _editor_app(doc, on_change=lambda text: changes.append(text))
    _focus(app, "ed")
    app.push_event(_char("i"))
    app.step()
    app.push_event(_char("x"))
    app.step()
    assert doc.get_text() == "xhi"
    app.push_event(_named("Escape"))
    app.step()
    app.push_event(_char("u"))
    app.step()
    assert doc.get_text() == "hi"
    assert changes == ["xhi", "hi"]


def test_code_editor_alt_m_the_example_apps_own_binding_switches_the_active_keymap():
    doc = Document("hi", "vim")
    state = {"keymap": "vim"}

    def view():
        return Column(CodeEditor(doc, id="ed", keymap=state["keymap"]))

    def on_event(event):
        key_press = event.get("KeyPressed") if isinstance(event, dict) else None
        if (
            key_press is not None
            and key_press["key"].get("Char", "").lower() == "m"
            and key_press["modifiers"].get("alt")
        ):
            state["keymap"] = "vscode" if state["keymap"] == "vim" else "vim"
            return True
        return app._focused_id == "ed" and doc.handle_key(event)

    app = App(40, 10, view=view, on_event=on_event)
    _focus(app, "ed")
    assert doc.get_keymap_name() == "vim"
    app.push_event(_char("m", {**_NO_MODS, "alt": True}))
    app.step()
    assert doc.get_keymap_name() == "vscode", "Alt-M switched the active keymap"
    app.push_event(_char("m", {**_NO_MODS, "alt": True}))
    app.step()
    assert doc.get_keymap_name() == "vim", "Alt-M switches back"


def test_code_editor_colon_s_via_the_built_in_command_line_substitutes_text_and_fires_on_change():
    doc = Document("foo bar", "vim")
    changes = []
    app = _editor_app(doc, on_change=lambda text: changes.append(text))
    _focus(app, "ed")
    app.push_event(_char(":"))
    app.step()
    _type(app, "s/foo/baz/")
    app.push_event(_named("Enter"))
    app.step()
    assert doc.get_text() == "baz bar"
    assert "baz bar" in changes
    assert app.screen_contains("baz bar")
    assert not app.screen_contains("foo bar")


def test_code_editor_colon_w_via_the_command_line_arrives_as_a_command_event():
    doc = Document("hi", "vim")
    commands = []
    app = _editor_app(doc, on_command=lambda name, args: commands.append((name, args)))
    _focus(app, "ed")
    app.push_event(_char(":"))
    app.step()
    _type(app, "w")
    app.push_event(_named("Enter"))
    app.step()
    assert commands == [("w", [])]
    # ":w" is not a buffer edit -- the document itself is unchanged.
    assert doc.get_text() == "hi"
