"""Black-box coverage for the app layer's `CodeEditor`/`Document`: a real
`EditorWidget` session (vim keys, undo, the built-in `:` command line)
behind the same "editor" wire leaf shape `quadraui.wire`'s `Editor`
`TypedDict` describes.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_code_editor.py
"""

import json
import pathlib
import re

import pytest

from quadraui import CodeEditorHandle
from quadraui.app import App, CodeEditor, Column, Document

_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}

_REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]

# One case list, shared verbatim with `quadraui-node`'s
# `app_code_editor_node.test.ts` -- see that fixture's own `_comment` for
# the shape. Keeping the wire-contract cases (lean `edits`/`version`,
# `include_text`/`text: None`) in one file means a future change to
# `CodeEditorHandle::handle_event`'s result shape can't drift between the
# two bindings' tests without this file (and its Node twin) failing.
_HANDLE_EVENT_CASES = json.loads(
    (
        pathlib.Path(__file__).resolve().parents[2]
        / "quadraui-binding-core"
        / "tests"
        / "fixtures"
        / "code_editor_handle_event_cases.json"
    ).read_text()
)["cases"]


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


def test_document_undo_redo_cut_copy_paste_select_all_work_with_no_keys_to_synthesize():
    """`Document.undo`/`redo`/`cut`/`copy`/`paste`/`select_all`/`selected_text`:
    a host's own Edit-menu action calling these directly, with no
    `KeyPressed` for `handle_key` to feed the keymap."""
    doc = Document("hello world", "vim")

    doc.select_all()
    assert doc.get_selection() == {"anchor": {"line": 0, "col": 0}, "head": {"line": 0, "col": 11}}
    assert doc.selected_text() == "hello world"

    # A host's Copy action: read the text for its own clipboard, then
    # mark it copied on the session so a later keymap `p`/Ctrl-V still
    # sees it.
    assert doc.copy() is True

    # A host's Cut action: the same read, then delete as one undo step.
    assert doc.cut() is True
    assert doc.get_text() == ""
    assert doc.selected_text() is None, "a bare cursor has nothing selected"

    assert doc.undo() is True
    assert doc.get_text() == "hello world"

    assert doc.redo() is True
    assert doc.get_text() == ""

    assert doc.paste("goodbye") is True
    assert doc.get_text() == "goodbye"

    # An empty paste is a reported no-op, not a zero-width edit.
    assert doc.paste("") is False
    assert doc.get_text() == "goodbye"

    # Undoing past the oldest change is also a reported no-op.
    for _ in range(10):
        doc.undo()
    assert doc.undo() is False


def test_document_word_at_cursor_and_replace_range_complete_a_prefix_in_one_undo_step():
    """A completion popup's "accept" shape end to end: `word_at_cursor`
    finds the typed prefix, `replace_range` swaps it for the chosen
    item's full text in one undo step, with the caret landing right
    after it -- in place of synthesizing one Backspace key event per
    prefix character and a separate `paste` (the `db_client_app`
    examples' own completion code)."""
    from quadraui.testing import harness

    doc = Document("foo.ba", "vim", line_numbers=False)
    app = _editor_app(doc)
    ui = harness(app)
    ui.click_at(6, 0)

    prefix, start = doc.word_at_cursor()
    assert (prefix, start) == ("ba", 4)

    assert doc.replace_range(start, doc.get_cursor_offset(), "bar_method") is True
    assert doc.get_text() == "foo.bar_method"
    assert doc.get_cursor_offset() == 14, "the caret lands right after the inserted text"

    assert doc.undo() is True
    assert doc.get_text() == "foo.ba", "one undo restores the whole completion"


def test_document_replace_range_clamps_out_of_range_offsets_instead_of_raising():
    doc = Document("hi", "vim")
    assert doc.replace_range(0, 9999, "bye") is True
    assert doc.get_text() == "bye"


def _edit_menu_app(doc, item_id, action):
    """The literal gap `quadraui/examples/db_client_app.py`'s own `&Edit` menu
    names (`"GAP: the Edit menu stays disabled"`): an `on_activate`
    handler for a real `MenuBar` click can now call straight through to
    `Document.select_all`/`cut`/`undo`, with no `take_injected_events`-style
    key synthesis in between. A fresh `App`/harness per click, like every
    other `MenuBar` driver test -- reopening the same dropdown a second
    time in one harness is `MenuBar`'s own click-routing quirk, unrelated
    to this binding."""
    from quadraui.app import Menu, MenuBar, MenuItem

    def view():
        return Column(
            MenuBar(
                [Menu("&Edit", [MenuItem("Do It", id=item_id)], id="menu:edit")],
                id="menubar:main",
                on_activate=lambda activated_id: activated_id == item_id and action(),
            ),
            CodeEditor(doc, id="ed", keymap="vim"),
        )

    app = App(60, 20, view=view, on_event=lambda e: app._focused_id == "ed" and doc.handle_key(e))
    return app


def _click_the_only_edit_item(ui):
    ui.focus("menubar:main")
    ui.press("F10")
    ui.press("Enter")
    ui.click_text("Do It")


def test_edit_menu_click_select_all_drives_the_document_with_no_keys_to_synthesize():
    from quadraui.testing import harness

    doc = Document("hello", "vim")
    app = _edit_menu_app(doc, "menu:edit:select-all", doc.select_all)
    ui = harness(app)
    _click_the_only_edit_item(ui)
    assert doc.get_selection() == {"anchor": {"line": 0, "col": 0}, "head": {"line": 0, "col": 5}}


def test_edit_menu_click_cut_drives_the_document_with_no_keys_to_synthesize():
    from quadraui.testing import harness

    doc = Document("hello", "vim")
    doc.select_all()
    app = _edit_menu_app(doc, "menu:edit:cut", doc.cut)
    ui = harness(app)
    _click_the_only_edit_item(ui)
    assert doc.get_text() == ""


def test_edit_menu_click_undo_drives_the_document_with_no_keys_to_synthesize():
    from quadraui.testing import harness

    doc = Document("hello", "vim")
    doc.select_all()
    doc.cut()
    assert doc.get_text() == ""
    app = _edit_menu_app(doc, "menu:edit:undo", doc.undo)
    ui = harness(app)
    _click_the_only_edit_item(ui)
    assert doc.get_text() == "hello"


def test_code_editor_mouse_press_places_the_cursor_through_the_real_app_harness():
    """End-to-end (not the raw `CodeEditorHandle` fixture cases below):
    a real click, routed through the app's own generic native-leaf
    pointer routing exactly like a user's mouse would, places the cursor
    -- proving `Document.handle_key`'s `app._focused_id == "ed"` gate
    (the recipe `_editor_app` uses) covers a mouse press too, with no
    extra wiring."""
    from quadraui.testing import harness

    doc = Document("hello world", "vscode", line_numbers=False)
    app = _editor_app(doc)
    ui = harness(app)
    ui.click_at(2, 0)
    assert doc.get_selection() == {"anchor": {"line": 0, "col": 2}, "head": {"line": 0, "col": 2}}


def test_code_editor_mouse_drag_extends_the_selection_through_the_real_app_harness():
    from quadraui.testing import harness

    doc = Document("hello world", "vscode", line_numbers=False)
    app = _editor_app(doc)
    ui = harness(app)
    ui.drag_at((0, 0), (10, 0))
    assert doc.get_selection() == {"anchor": {"line": 0, "col": 0}, "head": {"line": 0, "col": 10}}


def test_code_editor_double_click_selects_the_word_through_the_real_app_harness():
    from quadraui.testing import harness

    doc = Document("hello world", "vscode", line_numbers=False)
    app = _editor_app(doc)
    ui = harness(app)
    ui.double_click_at(1, 0)
    assert doc.get_selection() == {"anchor": {"line": 0, "col": 0}, "head": {"line": 0, "col": 5}}


def test_code_editor_wheel_scroll_through_the_real_app_harness():
    from quadraui.testing import harness

    lines = [f"line{i:02}" for i in range(40)]
    doc = Document("\n".join(lines), "vscode", line_numbers=False)
    doc.set_viewport_size(5, 40)
    app = _editor_app(doc)
    ui = harness(app)
    ui.focus("ed")
    scroll_before = doc._handle.descriptor_json()["scroll_top"]
    ui.scroll_at(2, 2, -1)
    scroll_after = doc._handle.descriptor_json()["scroll_top"]
    assert scroll_after > scroll_before


@pytest.mark.parametrize("case", _HANDLE_EVENT_CASES, ids=lambda c: c["name"])
def test_code_editor_handle_event_shared_cases(case):
    """Runs the language-neutral case list both bindings share --
    `quadraui-node`'s `app_code_editor_node.test.ts` runs the exact same
    JSON file. Checks `case["expect"]` against the result of the *last*
    event in `case["events"]` only."""
    handle = CodeEditorHandle(case["initial_text"], case["keymap"], None, None, True)
    result = None
    for event in case["events"]:
        result = handle.handle_event(event, include_text=case["include_text"])
    expect = case["expect"]
    if "consumed" in expect:
        assert result["consumed"] == expect["consumed"], result
    if "text_changed" in expect:
        assert result["text_changed"] == expect["text_changed"], result
    if "text_is_none" in expect:
        assert (result["text"] is None) == expect["text_is_none"], result
    if "text" in expect:
        assert result["text"] == expect["text"], result
    if "version" in expect:
        assert result["version"] == expect["version"], result
    if "edits" in expect:
        assert result["edits"] == expect["edits"], result
    if "edits_complete" in expect:
        assert result["edits_complete"] == expect["edits_complete"], result
    if "selection" in expect:
        assert result["selection"] == expect["selection"], result


def test_document_line_numbers_kwarg_and_setter_without_a_render_override():
    doc = Document("alpha\nbeta", "vim", line_numbers=False)
    app = _editor_app(doc)
    assert not _has_digit(app.screen()), app.screen()
    doc.set_line_numbers(True)
    assert doc.get_line_numbers() is True
    _focus(app, "ed")  # any stepped event repaints the frame
    assert _has_digit(app.screen()), app.screen()


def test_document_set_viewport_size_feeds_scroll_to_cursor_the_real_rows():
    """`Document.set_viewport_size` (and `CodeEditor`'s `size=` kwarg)
    is the host's way to tell the session its real rendered size --
    without it the session scrolls to keep the cursor visible within
    its own pre-layout default, not the host's actual, possibly much
    smaller, viewport. `G` (vim: go to the last line) forces a
    scroll-into-view; a 5-row viewport must land much further down than
    the untouched default does for the same jump."""
    lines = [f"line{i:02}" for i in range(50)]
    text = "\n".join(lines)

    default_doc = Document(text, "vim")
    default_app = _editor_app(default_doc)
    _focus(default_app, "ed")
    default_app.push_event(_char("G"))
    default_app.step()
    default_scroll_top = default_doc._handle.descriptor_json()["scroll_top"]

    narrow_doc = Document(text, "vim")
    narrow_doc.set_viewport_size(5, 40)
    narrow_app = _editor_app(narrow_doc)
    _focus(narrow_app, "ed")
    narrow_app.push_event(_char("G"))
    narrow_app.step()
    narrow_scroll_top = narrow_doc._handle.descriptor_json()["scroll_top"]

    assert narrow_scroll_top > default_scroll_top, (narrow_scroll_top, default_scroll_top)
    assert narrow_scroll_top >= len(lines) - 5


def test_code_editor_size_kwarg_drives_the_same_viewport_as_the_setter():
    doc = Document("\n".join(f"line{i:02}" for i in range(50)), "vim")
    app = App(
        40,
        10,
        view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim", size=(5, 40))),
        on_event=lambda e: app._focused_id == "ed" and doc.handle_key(e),
    )
    _focus(app, "ed")
    app.push_event(_char("G"))
    app.step()
    assert doc._handle.descriptor_json()["scroll_top"] >= 45


def test_document_wrap_defaults_off_and_set_wrap_marks_continuation_rows():
    """`doc.get_wrap()` is `False` until `set_wrap(True)` -- once on, a
    line longer than the narrow viewport produces a wrap-continuation
    row (`EditorLine.is_wrap_continuation`) instead of scrolling off the
    right edge."""
    doc = Document("one two three four five six seven eight nine ten", "vim", line_numbers=False)
    doc.set_viewport_size(5, 10)
    assert doc.get_wrap() is False
    lines = doc._handle.descriptor_json()["lines"]
    assert not any(line["is_wrap_continuation"] for line in lines), lines

    doc.set_wrap(True)
    assert doc.get_wrap() is True
    lines = doc._handle.descriptor_json()["lines"]
    assert any(line["is_wrap_continuation"] for line in lines), lines


def test_code_editor_wrap_kwarg_drives_the_same_state_as_the_setter():
    doc = Document("a long line that needs wrapping", "vim", line_numbers=False)
    doc.set_viewport_size(5, 10)
    app = App(
        10,
        5,
        view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim", wrap=True)),
        on_event=lambda e: app._focused_id == "ed" and doc.handle_key(e),
    )
    app.step()
    assert doc.get_wrap() is True
    lines = doc._handle.descriptor_json()["lines"]
    assert any(line["is_wrap_continuation"] for line in lines), lines


def test_document_fold_lifecycle_hides_and_reveals_lines_on_screen():
    """`close_fold` hides its body from the rendered screen under the
    always-visible header; `open_fold` reveals it again; `fold_at`
    reports the region only while it's closed."""
    doc = Document("one\ntwo\nthree\nfour\nfive", "vim")
    assert doc.fold_at(0) is None

    doc.close_fold(0, 2)
    assert doc.fold_at(0) == {"start": 0, "end": 2}
    app = _editor_app(doc)
    assert app.screen_contains("one")
    assert not app.screen_contains("two"), app.screen()
    assert not app.screen_contains("three"), app.screen()
    assert app.screen_contains("four")

    doc.open_fold(0)
    assert doc.fold_at(0) is None
    app = _editor_app(doc)
    assert app.screen_contains("two")
    assert app.screen_contains("three")


def test_document_toggle_fold_closes_then_reopens_a_defined_region():
    doc = Document("one\ntwo\nthree\nfour", "vim")
    doc.define_fold(0, 2)
    assert doc.fold_at(0) is None, "defined, not yet closed"

    assert doc.toggle_fold(0) is True
    assert doc.fold_at(0) == {"start": 0, "end": 2}

    assert doc.toggle_fold(0) is True
    assert doc.fold_at(0) is None


def test_document_open_all_folds_clears_every_closed_region_at_once():
    doc = Document("one\ntwo\nthree\nfour\nfive\nsix", "vim")
    doc.close_fold(0, 1)
    doc.close_fold(3, 5)
    doc.open_all_folds()
    assert doc.fold_at(0) is None
    assert doc.fold_at(3) is None


def test_document_diagnostic_lifecycle_round_trips_and_paints_through_the_descriptor():
    doc = Document("one\ntwo\nthree", "vim")
    assert doc.get_diagnostics() == []

    diagnostic_id = doc.set_diagnostic(1, 0, 1, 3, "error", "boom")
    diagnostics = doc.get_diagnostics()
    assert len(diagnostics) == 1
    assert diagnostics[0]["id"] == diagnostic_id
    assert diagnostics[0]["start"] == {"line": 1, "col": 0}
    assert diagnostics[0]["end"] == {"line": 1, "col": 3}
    assert diagnostics[0]["severity"] == "error"
    assert diagnostics[0]["message"] == "boom"

    lines = doc._handle.descriptor_json()["lines"]
    assert len(lines[1]["diagnostics"]) == 1

    assert doc.remove_diagnostic(diagnostic_id) is True
    assert doc.remove_diagnostic(diagnostic_id) is False, "already removed"
    assert doc.get_diagnostics() == []

    doc.set_diagnostic(0, 0, 0, 1, "warning", "again")
    doc.clear_diagnostics()
    assert doc.get_diagnostics() == []


def test_document_set_diagnostic_raises_for_an_unknown_severity():
    doc = Document("one", "vim")
    with pytest.raises(ValueError):
        doc.set_diagnostic(0, 0, 0, 1, "catastrophic", "oops")


def test_document_annotation_lifecycle_round_trips_and_paints_as_annotation_runs():
    doc = Document("one\ntwo", "vim")
    assert doc.get_annotations() == []

    annotation_id = doc.set_annotation(0, "// blame: alice")
    annotations = doc.get_annotations()
    assert len(annotations) == 1
    assert annotations[0]["id"] == annotation_id
    assert annotations[0]["line"] == 0
    assert annotations[0]["text"] == "// blame: alice"

    lines = doc._handle.descriptor_json()["lines"]
    assert len(lines[0]["annotation_runs"]) == 1
    assert lines[1]["annotation_runs"] == []

    assert doc.remove_annotation(annotation_id) is True
    assert doc.get_annotations() == []

    doc.set_annotation(1, "second")
    doc.clear_annotations()
    assert doc.get_annotations() == []


def test_document_indent_width_round_trips_and_drives_the_descriptors_indent_guides():
    doc = Document("fn main() {\n        let x = 1;\n}", "vim")
    assert doc.get_indent_width() == 0, "no guides by default"
    lines = doc._handle.descriptor_json()["lines"]
    assert lines[1]["indent_guides"] == []

    doc.set_indent_width(4)
    assert doc.get_indent_width() == 4
    lines = doc._handle.descriptor_json()["lines"]
    assert lines[1]["indent_guides"] == [4]


def test_code_editor_indent_width_kwarg_drives_the_same_state_as_the_setter():
    doc = Document("fn main() {\n        let x = 1;\n}", "vim")
    app = App(
        40,
        10,
        view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim", indent_width=4)),
        on_event=lambda e: False,
    )
    app.step()
    assert doc.get_indent_width() == 4


def test_document_get_bracket_match_reports_the_pair_under_the_cursor():
    from quadraui.testing import harness

    doc = Document("fn main() {}", "vim", line_numbers=False)
    assert doc.get_bracket_match() is None

    app = _editor_app(doc)
    ui = harness(app)
    ui.click_at(10, 0)
    assert doc.get_bracket_match() == {
        "open": {"line": 0, "col": 10},
        "close": {"line": 0, "col": 11},
    }


def test_document_open_search_cancel_and_prompt_state_round_trip():
    """`Document.open_search`/`cancel_prompt` open and close the built-in
    search prompt with no key to synthesize, and `get_prompt_kind`/
    `get_prompt_input`/`get_prompt_cursor` report `None` with no prompt
    open, then track every character `handle_key` types into it
    afterwards."""
    doc = Document("one\ntwo", "vim")
    assert doc.get_prompt_kind() is None
    assert doc.get_prompt_input() is None
    assert doc.get_prompt_cursor() is None

    doc.open_search(True)
    assert doc.get_prompt_kind() == "search_forward"
    assert doc.get_prompt_input() == ""
    assert doc.get_prompt_cursor() == 0

    doc.handle_key(_char("o"))
    doc.handle_key(_char("n"))
    assert doc.get_prompt_input() == "on"
    assert doc.get_prompt_cursor() == 2

    doc.cancel_prompt()
    assert doc.get_prompt_kind() is None, "cancel closes the prompt"
    assert doc.get_prompt_input() is None
    assert doc.get_prompt_cursor() is None


def test_document_open_search_backward_reports_the_backward_kind():
    doc = Document("one", "vim")
    doc.open_search(False)
    assert doc.get_prompt_kind() == "search_backward"


def test_document_search_submitted_with_enter_jumps_the_cursor_to_the_match():
    """A search opened through `open_search`, typed into via ordinary
    `handle_key` calls, then submitted with Enter, jumps the cursor to the
    match and closes the prompt -- the same engine path a raw `/`
    keystroke would drive, just opened without one. Only the vim keymap's
    own grammar actually runs a submitted search; `open_search` itself
    tracks the same transient state under either keymap."""
    doc = Document("foo bar foo", "vim")
    doc.open_search(True)
    for c in "bar":
        doc.handle_key(_char(c))
    assert doc.handle_key(_named("Enter")) is True
    assert doc.get_prompt_kind() is None, "submitting closes the prompt"
    assert doc.get_selection() == {
        "anchor": {"line": 0, "col": 4},
        "head": {"line": 0, "col": 4},
    }


def test_code_editor_ctrl_f_opens_search_through_the_real_app_harness():
    """A host wiring `Ctrl-F` to `doc.open_search(True)` in its own
    `on_event` (as `code_editor_demo.py` does) opens the prompt with no
    `/` key to synthesize, through the same real `App`/`on_event` path
    every other editor input test drives."""
    doc = Document("needle in a haystack", "vim")

    def on_event(event):
        press = event.get("KeyPressed") if isinstance(event, dict) else None
        if press is not None and press["key"].get("Char") == "f" and press["modifiers"].get("ctrl"):
            doc.open_search(True)
            return True
        return app._focused_id == "ed" and doc.handle_key(event)

    app = App(40, 10, view=lambda: Column(CodeEditor(doc, id="ed", keymap="vim")), on_event=on_event)
    _focus(app, "ed")
    assert doc.get_prompt_kind() is None

    app.push_event({"KeyPressed": {"key": {"Char": "f"}, "modifiers": {**_NO_MODS, "ctrl": True}, "repeat": False}})
    app.step()
    assert doc.get_prompt_kind() == "search_forward"


def _parity_table_method_names(column: int) -> list:
    """Every lowercase-leading method name in `column` (0-indexed, after the
    leading `|`) of every data row of `docs/CODE_EDITOR_BINDING_PARITY.md`'s
    table -- `quadraui-node`'s own test parses the same file for its own
    column. A cell naming more than one method (`` `a` / `b` ``) contributes
    both; a cell naming a constructor or free function (`` `Document()` ``,
    `` `new Document()` ``, `` `CodeEditor(keymap=)` ``) contributes nothing
    -- those aren't a `Document` instance method, so there is nothing on
    `Document` to check them against (a free identifier starts uppercase,
    or `new `, in every row this table has today)."""
    text = (_REPO_ROOT / "docs" / "CODE_EDITOR_BINDING_PARITY.md").read_text()
    names = []
    for line in text.splitlines():
        if not line.startswith("|") or set(line.replace("|", "").strip()) <= {"-", " ", ":"}:
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        if len(cells) <= column or cells[0].startswith("`EditorWidget`"):
            continue
        for part in cells[column].split("/"):
            part = part.strip().strip("`").strip()
            if part.startswith("new "):
                continue
            match = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)", part)
            if match and match.group(1)[0].islower():
                names.append(match.group(1))
    return names


def test_code_editor_binding_parity_table_names_a_real_method_in_both_bindings():
    """`docs/CODE_EDITOR_BINDING_PARITY.md`'s Python column names a real
    `Document` method -- a row can't drift from the binding it describes."""
    names = _parity_table_method_names(1)
    assert names, "the parity table's Python column produced no method names to check"
    for name in names:
        assert hasattr(Document, name), f"docs/CODE_EDITOR_BINDING_PARITY.md names Document.{name}, which doesn't exist"


def _split_app(left, right, *, right_read_only=None):
    """Two `CodeEditor`s side by side in one column, `left` focused by id
    `"left"` and `right` by `"right"`, each forwarding only its own
    focused events."""

    def on_event(event):
        if app._focused_id == "left":
            return left.handle_key(event)
        if app._focused_id == "right":
            return right.handle_key(event)
        return False

    app = App(
        40,
        12,
        view=lambda: Column(
            CodeEditor(left, id="left", keymap="vim"),
            CodeEditor(right, id="right", keymap="vim", read_only=right_read_only),
        ),
        on_event=on_event,
    )
    return app


def test_document_share_renders_one_buffer_in_two_code_editors():
    doc = Document("hello", "vim")
    other = doc.share()
    assert doc.shares_document_with(other)
    assert not doc.shares_document_with(Document("hello", "vim"))
    app = _split_app(doc, other)
    _focus(app, "left")
    app.push_event(_char("i"))
    app.step()
    _type(app, "AB")
    assert other.get_text() == "ABhello", "the shared document sees the left pane's edit"
    assert app.screen().count("ABhello") == 2, app.screen()

    _focus(app, "right")
    app.push_event(_char("x"))
    app.step()
    # The left pane's insert at the right pane's cursor pushed that cursor
    # along with the text, so `x` there deletes the `h` after "AB".
    assert doc.get_text() == "ABello", "an edit through the right pane lands in the left one too"
    assert app.screen().count("ABello") == 2, app.screen()
    assert doc.get_mode_label() == "Insert"
    assert other.get_mode_label() != "Insert", "each pane keeps its own mode"


def test_code_editor_read_only_refuses_typing_but_a_shared_sibling_still_edits():
    doc = Document("hello", "vim")
    viewer = doc.share()
    app = _split_app(doc, viewer, right_read_only=True)
    app._render()
    assert viewer.get_read_only()
    assert not doc.get_read_only()

    _focus(app, "right")
    app.push_event(_char("x"))
    app.step()
    assert viewer.get_text() == "hello", "x in a read-only pane deletes nothing"
    assert not viewer.paste("zz")
    assert not viewer.undo()
    app.push_event(_char("l"))
    app.step()
    assert viewer.get_selection()["head"] == {"line": 0, "col": 1}, "navigation still works"

    _focus(app, "left")
    app.push_event(_char("x"))
    app.step()
    assert doc.get_text() == "ello"
    assert viewer.get_text() == "ello", "the read-only pane shows the writable one's edit"

    viewer.set_read_only(False)
    assert not viewer.get_read_only()
    viewer.set_text("loaded")
    assert doc.get_text() == "loaded"


def test_document_read_only_handle_event_reports_no_text_change():
    doc = Document("hello", "vscode")
    doc.set_read_only(True)
    result = doc._handle.handle_event(_char("Z"), include_text=False)
    assert result["consumed"]
    assert not result["text_changed"]
    assert result["edits"] == []
    assert result["message"]
    assert doc.get_text() == "hello"


def test_every_public_document_method_has_a_parity_table_row():
    """The reverse of the check above: every public `Document` method is
    named in the parity table's Python column, so a capability can't
    reach this binding without a row in the table."""
    documented = set(_parity_table_method_names(1))
    public = {name for name in vars(Document) if not name.startswith("_") and callable(getattr(Document, name))}
    missing = sorted(public - documented)
    assert not missing, f"Document methods with no row in docs/CODE_EDITOR_BINDING_PARITY.md: {missing}"
