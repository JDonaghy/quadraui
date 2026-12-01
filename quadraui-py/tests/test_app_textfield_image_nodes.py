"""Black-box coverage for the standalone `TextField`/`Image` app-layer
nodes (`quadraui.app.nodes.TextField`/`Image`): the wire shape each
builds, and -- for `TextField` -- the real end-to-end callback wiring
(`on_change`/`on_submit` through the engine's own focus and typing, and
`on_cancel` through this layer's own `App._dispatch` Escape claim, since
`quadraui::TextField` itself has no Escape behaviour of its own -- see
`TextField`'s own doc).

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_app_textfield_image_nodes.py
"""

from quadraui.app import App, Image, TextField

_NO_MODS = {"shift": False, "ctrl": False, "alt": False, "cmd": False}


def _key_event(key):
    return {"KeyPressed": {"key": key, "modifiers": _NO_MODS, "repeat": False}}


def _focus(app, widget_id):
    app.push_event({"FocusChanged": widget_id})
    app.step()


# --- wire shape -------------------------------------------------------------


def test_text_field_builds_the_expected_wire_dict():
    node = TextField(
        "hi",
        id="tf:1",
        placeholder="search",
        selection=(1, None),
        has_focus=True,
        clearable=True,
    )
    app = App(20, 5, view=lambda: node)
    payload = app._render()["text_field"]
    assert payload == {
        "id": "tf:1",
        "value": "hi",
        "placeholder": "search",
        "has_focus": True,
        "cursor": 1,
        "selection_anchor": None,
        "clearable": True,
    }


def test_text_field_omits_unset_optional_fields():
    app = App(20, 5, view=lambda: TextField("", id="tf:1"))
    payload = app._render()["text_field"]
    assert payload == {"id": "tf:1", "value": "", "placeholder": "", "has_focus": False}


def test_image_builds_the_expected_wire_dict_from_a_plain_path():
    app = App(20, 5, view=lambda: Image("assets/logo.png", id="img:1", fallback_text="[LOGO]"))
    payload = app._render()["image"]
    assert payload == {
        "id": "img:1",
        "source": {"Path": "assets/logo.png"},
        "fit": "Contain",
        "fallback_text": "[LOGO]",
    }


def test_image_accepts_raw_bytes_and_an_intrinsic_size():
    app = App(
        20,
        5,
        view=lambda: Image(b"\x89PNG", id="img:1", fit="Cover", fallback_text="[X]", intrinsic_size=(32, 16)),
    )
    payload = app._render()["image"]
    assert payload["source"] == {"Bytes": list(b"\x89PNG")}
    assert payload["fit"] == "Cover"
    assert payload["intrinsic_size"] == [32, 16]


def test_image_passes_through_an_already_tagged_source_dict():
    app = App(20, 5, view=lambda: Image({"Path": "logo.png"}, id="img:1", fallback_text="[LOGO]"))
    assert app._render()["image"]["source"] == {"Path": "logo.png"}


def test_image_fallback_text_renders_when_no_real_pixels_are_available():
    # The headless test backend never confirms Kitty-protocol graphics
    # support, so an `Image` always paints `fallback_text` here -- the
    # same forced-legacy-caps path a real terminal falls back to.
    app = App(40, 20, view=lambda: Image("assets/logo.png", id="img:1", fallback_text="[LOGO]"))
    assert app.screen_contains("[LOGO]")


# --- real end-to-end dispatch, through the engine's own focus/typing -------


def test_typing_into_a_text_field_fires_on_change_and_enter_fires_on_submit():
    changed = []
    submitted = []

    def view():
        return TextField(
            "hi",
            id="tf:1",
            on_change=lambda v: changed.append(v),
            on_submit=lambda v: submitted.append(v),
        )

    app = App(40, 20, view=view)
    _focus(app, "tf:1")

    app.push_event({"CharTyped": "!"})
    app.step()
    assert changed == ["hi!"], "a direct FocusChanged seeds the caret at the end of value, like a Tab-in"
    assert submitted == []

    app.push_event(_key_event({"Named": "Enter"}))
    app.step()
    # `view()` never fed the `on_change` edit back into `value` (a
    # controlled field with no app-side state update), so Enter still
    # commits the descriptor's own stale "hi" -- the same core contract
    # `test_text_field_leaf_edits_and_commits_through_the_core_state`
    # (`quadraui-py/tests/test_extra_primitives.py`) pins at the wire level.
    assert submitted == ["hi"]


def test_escape_while_a_text_field_is_focused_fires_on_cancel_instead_of_quitting():
    cancelled = []

    def view():
        return TextField("hi", id="tf:1", on_cancel=lambda: cancelled.append(1))

    app = App(40, 20, view=view)
    _focus(app, "tf:1")

    app.push_event(_key_event({"Named": "Escape"}))
    assert app.step() is True, "a claimed Escape must not also trigger the default quit keys"
    assert cancelled == [1]


def test_escape_with_no_on_cancel_still_falls_through_to_the_default_quit_keys():
    def view():
        return TextField("hi", id="tf:1")

    app = App(40, 20, view=view)
    _focus(app, "tf:1")

    app.push_event(_key_event({"Named": "Escape"}))
    assert app.step() is False, "with no on_cancel registered, Escape must still quit as before"
