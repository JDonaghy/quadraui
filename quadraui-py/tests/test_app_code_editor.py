"""Black-box coverage for the app layer's `CodeEditor`/`Document`: a real
`EditorWidget` session (vim keys, undo, the built-in `:` command line)
behind the same "editor" wire leaf shape `quadraui.wire`'s `Editor`
`TypedDict` describes.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_code_editor.py
"""

import pytest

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


def _editor_app(doc, *, language=None, **handlers):
    app = App(
        40,
        10,
        view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim", language=language, **handlers)),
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


def _colon(app, line):
    """Types `line` into the built-in `:` command line and submits it."""
    app.push_event(_char(":"))
    app.step()
    _type(app, line)
    app.push_event(_named("Enter"))
    app.step()


def test_code_editor_undo_tree_keeps_an_abandoned_branch_reachable_via_earlier_later():
    doc = Document("", "vim", undo="tree")
    assert doc.get_undo_kind() == "tree"
    app = _editor_app(doc)
    _focus(app, "ed")

    app.push_event(_char("i"))
    app.step()
    app.push_event(_char("a"))
    app.step()
    app.push_event(_named("Escape"))
    app.step()
    assert doc.get_text() == "a"
    assert app.screen_contains("a")

    # Back to the shared root, then a fresh edit abandons the "a" branch --
    # a plain linear undo history would have discarded it for good.
    _colon(app, "earlier 1")
    assert doc.get_text() == ""
    app.push_event(_char("i"))
    app.step()
    app.push_event(_char("b"))
    app.step()
    app.push_event(_named("Escape"))
    app.step()
    assert doc.get_text() == "b"
    assert app.screen_contains("b")

    # ":earlier 1" from "b" crosses into "a" -- the branch a plain `u`
    # from "b" (whose tree parent is the shared root) cannot reach.
    _colon(app, "earlier 1")
    assert doc.get_text() == "a"
    assert app.screen_contains("a")

    # ":later 1" steps forward again, landing back on "b".
    _colon(app, "later 1")
    assert doc.get_text() == "b"
    assert app.screen_contains("b")


def test_code_editor_default_undo_kind_is_linear():
    doc = Document("hi", "vim")
    assert doc.get_undo_kind() == "linear"


def _locate(app, needle):
    """The `(x, y)` cell position of `needle`'s first occurrence on the
    currently rendered screen -- `App` has no `find`/`find_bounds` of its
    own (only `QuiShellApp` does), so this reads the same plain-text
    `screen()` every other test here already asserts against."""
    for y, line in enumerate(app.screen().split("\n")):
        x = line.find(needle)
        if x != -1:
            return x, y
    raise AssertionError(f"{needle!r} not on screen:\n{app.screen()}")


def test_code_editor_language_colours_rust_keywords_and_strings_through_the_theme():
    doc = Document('fn main() {\n    let greeting = "hello";\n}', "vim", language="rust")
    assert doc.get_language() == "rust"
    app = _editor_app(doc)
    assert app.screen_contains("fn main")
    assert app.screen_contains('"hello"')

    theme = app.qui.theme()
    keyword_fg = tuple(theme["accent_fg"][c] for c in "rgb")
    string_fg = tuple(theme["match_fg"][c] for c in "rgb")

    # `+1`: the document's own default cursor sits on `fn`'s first column
    # before anything focuses the editor, and a cursor cell paints
    # inverted, not its span's own colour.
    fx, fy = _locate(app, "fn")
    assert app.qui.cell_colors(fx + 1, fy)[0] == keyword_fg

    hx, hy = _locate(app, "hello")
    assert app.qui.cell_colors(hx, hy)[0] == string_fg

    # `greeting` (the `let` binding's own name) isn't any capture the Rust
    # query names -- plain text, neither colour.
    gx, gy = _locate(app, "greeting")
    plain_fg = app.qui.cell_colors(gx, gy)[0]
    assert plain_fg != keyword_fg
    assert plain_fg != string_fg


def test_code_editor_language_kwarg_on_render_attaches_highlighting_declaratively():
    doc = Document("SELECT 1", "vim")
    assert doc.get_language() is None
    app = _editor_app(doc, language="sql")
    assert doc.get_language() == "sql"

    theme = app.qui.theme()
    keyword_fg = tuple(theme["accent_fg"][c] for c in "rgb")
    sx, sy = _locate(app, "SELECT")
    assert app.qui.cell_colors(sx + 1, sy)[0] == keyword_fg


def test_code_editor_unknown_language_is_a_value_error_not_silent_no_highlight():
    with pytest.raises(ValueError):
        Document("x", "vim", language="not-a-real-language")


def test_code_editor_language_alias_across_renders_keeps_highlighting_attached():
    """A render passing a different alias for the same canonical language
    (`"py"` then `"python"`, both `SyntaxLanguage::Python`) must not raise,
    must not drop highlighting, and must leave `get_language()` at the
    canonical id either way -- `CodeEditor`'s own `doc.get_language() !=
    language` guard always fires for this pair (`"python" != "py"`), so
    this is only safe because `CodeEditorHandle.set_language` resolves both
    names and treats the second call as a no-op underneath it."""
    doc = Document("print(1)", "vim", language="py")
    assert doc.get_language() == "python"
    app = _editor_app(doc, language="python")
    assert doc.get_language() == "python"
    assert app.screen_contains("print")


def test_code_editor_language_set_after_construction_keeps_spans_correct_through_edit_undo_and_set_text():
    """`Document.__init__` forwards its own `language` straight through to
    `CodeEditorHandle::new`, which attaches `Syntax` at construction --
    `EditorWidget`'s own sync then keeps it correct on every edit. A
    language set *after* construction (the only way `CodeEditor`'s
    declarative `language=` kwarg ever sets one, since by the time a
    render sees it `doc` already exists) instead goes through
    `CodeEditorHandle::set_language`'s own `document_mut` + `attach_syntax`
    path -- untested by the above. This exercises typing, `u` undo and
    `set_text` afterwards and checks every span against a theme colour, the
    same way a from-scratch parse of the same text would classify it."""
    doc = Document("x = 1", "vim")
    app = _editor_app(doc, language="python")
    assert doc.get_language() == "python"

    theme = app.qui.theme()
    keyword_fg = tuple(theme["accent_fg"][c] for c in "rgb")
    string_fg = tuple(theme["match_fg"][c] for c in "rgb")

    # Typing a keyword in front of the existing text: the incremental
    # reparse after the edit must classify it, not just the text that was
    # there at `attach_syntax` time.
    _focus(app, "ed")
    app.push_event(_char("i"))
    app.step()
    _type(app, "import os; ")
    app.push_event(_named("Escape"))
    app.step()
    assert doc.get_text() == "import os; x = 1"
    app = _editor_app(doc, language="python")
    ix, iy = _locate(app, "import")
    assert app.qui.cell_colors(ix, iy)[0] == keyword_fg

    # `u` undo reverts the whole typed insertion in one step -- the
    # restored snapshot's spans must come from a fresh parse of the
    # reverted text, not anything the typed-in tree computed. A fresh
    # `App` needs its own focus event: `_editor_app`'s `on_event` closure
    # reads its own `app._focused_id`, not the previous `App`'s.
    _focus(app, "ed")
    app.push_event(_char("u"))
    app.step()
    assert doc.get_text() == "x = 1"
    app = _editor_app(doc, language="python")
    assert "import" not in app.screen()
    # The reverted text's own `x` is plain -- neither keyword- nor
    # string-coloured. A span the typed-in tree computed for `import`
    # surviving the undo (rather than a fresh from-scratch parse of the
    # reverted text) would otherwise be invisible to a screen-text-only
    # check.
    xx, xy = _locate(app, "x")
    plain_fg = app.qui.cell_colors(xx, xy)[0]
    assert plain_fg != keyword_fg
    assert plain_fg != string_fg

    # `set_text` replaces the whole buffer in one step -- same
    # requirement, for a document whose language was attached after
    # construction rather than passed to `Document.__init__`.
    doc.set_text('greeting = "hi"')
    app = _editor_app(doc, language="python")
    gx, gy = _locate(app, '"hi"')
    assert app.qui.cell_colors(gx, gy)[0] == string_fg


def _gutter_app(doc, state):
    """A settings-style host: `state["line_numbers"]` is the saved "Line
    numbers" switch, re-read on every render; Alt-L flips it."""

    def view():
        return Column(CodeEditor(doc, id="ed", keymap="vim", line_numbers=state["line_numbers"]))

    def on_event(event):
        key_press = event.get("KeyPressed") if isinstance(event, dict) else None
        if (
            key_press is not None
            and key_press["key"].get("Char", "").lower() == "l"
            and key_press["modifiers"].get("alt")
        ):
            state["line_numbers"] = not state["line_numbers"]
            return True
        return app._focused_id == "ed" and doc.handle_key(event)

    app = App(40, 10, view=view, on_event=on_event)
    return app


def _has_digit(screen):
    return any(c.isdigit() for c in screen)


def test_code_editor_line_numbers_false_renders_no_gutter_digits():
    doc = Document("alpha\nbeta\ngamma", "vim")
    app = _gutter_app(doc, {"line_numbers": False})
    assert doc.get_line_numbers() is False
    assert app.screen_contains("alpha")
    assert not _has_digit(app.screen()), app.screen()
    # With no gutter the text starts at the editor's own left edge.
    assert _locate(app, "beta")[0] == 0


def test_code_editor_line_numbers_true_renders_gutter_digits():
    doc = Document("alpha\nbeta\ngamma", "vim")
    app = _gutter_app(doc, {"line_numbers": True})
    assert doc.get_line_numbers() is True
    bx, by = _locate(app, "beta")
    assert bx > 0, "the gutter pushes the text right"
    row = app.screen().split("\n")[by]
    assert "2" in row[:bx], row


def test_code_editor_line_numbers_follow_a_settings_switch_across_renders():
    doc = Document("alpha\nbeta", "vim")
    state = {"line_numbers": True}
    app = _gutter_app(doc, state)
    _focus(app, "ed")
    assert _has_digit(app.screen())

    app.push_event(_char("l", {**_NO_MODS, "alt": True}))
    app.step()
    assert state["line_numbers"] is False
    assert doc.get_line_numbers() is False
    assert not _has_digit(app.screen()), app.screen()

    app.push_event(_char("l", {**_NO_MODS, "alt": True}))
    app.step()
    assert doc.get_line_numbers() is True
    assert _has_digit(app.screen())


def test_document_line_numbers_kwarg_and_setter_without_a_render_override():
    doc = Document("alpha\nbeta", "vim", line_numbers=False)
    app = _editor_app(doc)
    assert not _has_digit(app.screen()), app.screen()
    doc.set_line_numbers(True)
    assert doc.get_line_numbers() is True
    _focus(app, "ed")  # any stepped event repaints the frame
    assert _has_digit(app.screen()), app.screen()
