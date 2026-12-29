"""Black-box coverage for `QuiApp.actions()`'s `QuiAppActions` handle: the
way a registered event handler queues `show_overlay`/`dismiss_overlay`/
`send_notification`/`open_path`/`reveal_in_file_manager`/`move_to_trash`/
`restore_from_trash`/`run_in_terminal`/`define_style` (the methods `QuiApp` itself restricts to top-level script
code, since a handler already holds this app's one mutable borrow for the
whole dispatch that invoked it) and has it applied right after that
dispatch finishes, instead of raising `ReentrantCallError` the way calling
the matching `QuiApp` method directly from inside the handler would.
`apply_tab_activated` is the one method here with no restricted `QuiApp`
counterpart at all -- see its own doc.

`clipboard_write_text`/`clipboard_read_text`/`clipboard_read_primary_selection`/
`clipboard_read_image`/`clipboard_read_file_list`/`clipboard_write_file_list`
are the exception to "queued, applied after dispatch": they touch this
app's own standalone clipboard backend, never the live `(Backend,
PyAppLogic)` pair a handler's dispatch holds borrowed, so they apply
immediately and are usable from inside a handler for that reason alone --
calling the matching `QuiApp` clipboard method directly from inside a
handler raises PyO3's raw `RuntimeError: Already borrowed` instead (no
`ReentrantCallError` guard covers those, unlike `show_overlay`/...).

`choose_handler` is a second exception, in the opposite direction: a
chosen handler app is a value the queuing call itself cannot hand back
(there is no caller left by the time it applies), so its resolution
instead reaches the same registered handler as a second, synthetic
`"ChooseHandlerResolved"` dispatch rather than a queued action's usual
fire-and-forget apply.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_deferred_actions.py
"""

import pytest

from quadraui import InternalError, QuiApp


def _key_char(ch):
    return {
        "KeyPressed": {
            "key": {"Char": ch},
            "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False},
            "repeat": False,
        }
    }


def _key_enter():
    return {
        "KeyPressed": {
            "key": {"Named": "Enter"},
            "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False},
            "repeat": False,
        }
    }


def _key_escape():
    return {
        "KeyPressed": {
            "key": {"Named": "Escape"},
            "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False},
            "repeat": False,
        }
    }


def test_show_overlay_message_dialog_queued_from_a_handler_is_painted_after_step():
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.show_overlay(
            "message_dialog",
            {"title": "Confirm", "body": "Really?", "buttons": [{"id": "ok", "label": "OK"}]},
        )

    app.set_handler(on_event)
    assert not app.screen_contains("Confirm")

    # Nothing in this app's own dispatch raises -- a direct
    # `app.show_overlay("message_dialog", ...)` call from inside `on_event`
    # would raise `ReentrantCallError` instead.
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.screen_contains("Confirm")
    assert app.screen_contains("OK")


def test_show_overlay_toast_queued_from_a_handler_is_painted_after_step():
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.show_overlay("toast", {"id": "toast:saved", "title": "Saved", "body": ""})

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.screen_contains("Saved")


def test_show_overlay_tooltip_queued_from_a_handler_is_painted_after_step():
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.show_overlay(
            "tooltip", {"id": "tip:hint", "text": "Hello tip"}, (0.0, 2.0, 10.0, 1.0)
        )

    app.set_handler(on_event)
    assert not app.screen_contains("Hello tip")

    # A direct `app.show_overlay("tooltip", ...)` call from inside
    # `on_event` would raise `ReentrantCallError` instead.
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.screen_contains("Hello tip")


def test_show_overlay_and_dismiss_overlay_open_and_close_every_kind_from_a_handler():
    """`actions.show_overlay(kind, descriptor, anchor)` queues the matching
    `DeferredAction` for every one of `QuiApp.show_overlay`'s nine kinds,
    and `actions.dismiss_overlay(id)` queues its close -- both from inside
    a handler, where the matching `QuiApp.show_overlay`/
    `QuiApp.dismiss_overlay` call would raise `ReentrantCallError`."""
    app = QuiApp(60, 30)
    actions = app.actions()

    def _anchor(x, y, width=1.0, height=1.0, side="Bottom"):
        return {
            "rect": {"x": x, "y": y, "width": width, "height": height},
            "preferred": side,
            "margin": 0.0,
        }

    cases = [
        (
            "context_menu",
            {
                "items": [
                    {"id": "a", "label": {"spans": [{"text": "A", "fg": None, "bg": None}]}}
                ]
            },
            (2.0, 2.0, 0.0, 0.0),
            "A",
        ),
        (
            "message_dialog",
            {"title": "Confirm", "body": "Really?", "buttons": [{"id": "ok", "label": "OK"}]},
            None,
            "Confirm",
        ),
        ("toast", {"id": "toast:1", "title": "Saved", "body": ""}, None, "Saved"),
        ("tooltip", {"id": "tip:1", "text": "Hint"}, (0.0, 2.0, 10.0, 1.0), "Hint"),
        (
            "completions",
            {
                "id": "comp:1",
                "selected_idx": 0,
                "items": [{"label": {"spans": [{"text": "X", "fg": None, "bg": None}]}}],
            },
            (0.0, 2.0, 0.0, 0.0),
            "X",
        ),
        (
            "float",
            {"id": "float:1", "anchor": _anchor(2.0, 2.0)},
            (10.0, 3.0, 0.0, 0.0),
            "┌",
        ),
        (
            "rich_text_popup",
            {
                "id": "rtp:1",
                "lines": [{"spans": [{"text": "Rich", "fg": None, "bg": None}]}],
                "line_text": ["Rich"],
                "max_visible_rows": 3,
            },
            (0.0, 2.0, 0.0, 0.0),
            "Rich",
        ),
        (
            "popover",
            {
                "float": {"id": "popover:1", "anchor": _anchor(1.0, 2.0)},
                "content": {"id": "p-btn", "button": {"id": "p-btn", "label": "PopBtn"}},
            },
            (24.0, 8.0, 0.0, 0.0),
            "PopBtn",
        ),
        (
            "layout_dialog",
            {
                "dialog": {"id": "dialog:1", "title": "Prefs"},
                "content": {"id": "d-btn", "button": {"id": "d-btn", "label": "DlgBtn"}},
            },
            (40.0, 6.0, 0.0, 0.0),
            "Prefs",
        ),
    ]

    for kind, descriptor, anchor, needle in cases:
        queued_id = []

        # Queued from `set_tick_handler` rather than `set_handler` +
        # `push_key_event`: several of these kinds (`"layout_dialog"`,
        # `"popover"`) seed keyboard focus onto their own content and
        # swallow an unmapped key before it ever reaches a registered
        # `UiEvent` handler, which would leave `on_event`/`on_dismiss`
        # below never actually called. An idle tick carries no event at
        # all, so it always runs regardless of what currently holds focus.
        def on_open(kind=kind, descriptor=descriptor, anchor=anchor, queued_id=queued_id):
            queued_id.append(actions.show_overlay(kind, descriptor, anchor))

        app.set_tick_handler(on_open)
        app.run(1)

        if needle is not None:
            assert app.screen_contains(needle), f"{kind!r} overlay did not paint {needle!r}"

        # `dismiss_overlay`'s own vocabulary: `kind` itself is the
        # recognized sentinel for every kind but `"toast"` (which has no
        # fixed slot -- its sentinel is the toast's own returned id,
        # `queued_id[0]`, same as `QuiApp.dismiss_overlay`'s own doc).
        dismiss_id = queued_id[0] if kind == "toast" else kind

        def on_dismiss(dismiss_id=dismiss_id):
            actions.dismiss_overlay(dismiss_id)

        app.set_tick_handler(on_dismiss)
        app.run(1)

        if needle is not None:
            assert not app.screen_contains(
                needle
            ), f"{kind!r} overlay still painted {needle!r} after dismiss_overlay"


def test_send_notification_queued_from_a_handler_does_not_raise():
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.send_notification("Title", "Body", urgent=True, silent=True, tag="t1")

    app.set_handler(on_event)

    # No observable error surface for `send_notification` -- a direct
    # `app.send_notification(...)` call from inside `on_event` would raise
    # `ReentrantCallError` instead; this only proves the deferred path
    # doesn't.
    app.push_key_event(ord("a"))
    app.run(1)


@pytest.mark.usefixtures("working_trash")
def test_move_to_trash_queued_from_a_handler_actually_moves_the_file(tmp_path):
    victim = tmp_path / "doomed.txt"
    victim.write_text("bye")
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.move_to_trash(str(victim))

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert not victim.exists()


@pytest.mark.usefixtures("working_trash")
def test_restore_from_trash_queued_from_a_handler_actually_restores_the_file(
    tmp_path,
):
    victim = tmp_path / "doomed.txt"
    victim.write_text("bye")
    app = QuiApp(10, 10)
    actions = app.actions()

    # Trash it first via a direct `QuiApp` call (no handler borrow in play
    # yet at this point), then queue the restore from inside a handler --
    # exactly the undo-toast shape `restore_from_trash` exists for.
    app.move_to_trash(str(victim))
    assert not victim.exists()

    def on_event(_event):
        actions.restore_from_trash(str(victim))

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert victim.exists()
    assert victim.read_text() == "bye"


def _write_stub_handler_tools(tmp_path):
    """Stubs `xdg-mime`/`gio` under `tmp_path` to answer a single
    deterministic handler app ("Stub Editor"), the same technique
    `test_platform_services.py`'s own helper of this name uses. Returns
    `(bin_dir, data_dir)` for the caller to point `$PATH`/`$XDG_DATA_DIRS`
    at via `monkeypatch`.
    """
    import stat

    apps_dir = tmp_path / "applications"
    apps_dir.mkdir()
    (apps_dir / "stub-editor.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=Stub Editor\nExec=stub-editor %F\n"
    )
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    (bin_dir / "xdg-mime").write_text("#!/bin/sh\necho text/plain\n")
    (bin_dir / "gio").write_text(
        "#!/bin/sh\n"
        'if [ "$1" = "mime" ]; then\n'
        "  printf 'Default application for \u2018%s\u2019: stub-editor.desktop\\n' \"$2\"\n"
        "  printf 'Registered applications:\\n'\n"
        "  printf '\\tstub-editor.desktop\\n'\n"
        "fi\n"
        "exit 0\n"
    )
    for name in ("xdg-mime", "gio"):
        path = bin_dir / name
        path.chmod(path.stat().st_mode | stat.S_IEXEC | stat.S_IXGRP | stat.S_IXOTH)
    return bin_dir, tmp_path


@pytest.mark.usefixtures("freedesktop_handlers")
def test_list_handlers_from_a_handler_matches_the_direct_result(tmp_path, monkeypatch):
    # `list_handlers` is a query with a value to hand back immediately,
    # not a command to queue -- same exception
    # `test_clipboard_read_file_list_from_a_handler_matches_the_direct_result`
    # above already names for the clipboard methods.
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(40, 20)
    actions = app.actions()
    results = []

    def on_event(_event):
        results.append(actions.list_handlers(str(scratch)))

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    expected = [{"id": "stub-editor.desktop", "name": "Stub Editor", "is_default": True}]
    assert results == [expected]
    assert app.list_handlers(str(scratch)) == expected


@pytest.mark.usefixtures("freedesktop_handlers")
def test_open_with_queued_from_a_handler_delegates_to_the_stubbed_launcher(
    tmp_path, monkeypatch
):
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.open_with(str(scratch), "stub-editor.desktop")

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)  # must not raise


@pytest.mark.usefixtures("freedesktop_handlers")
def test_choose_handler_queued_from_a_handler_delivers_the_resolution_to_the_handler(
    tmp_path, monkeypatch
):
    # Unlike every other method here, `choose_handler` needs a value back
    # -- there is no caller left by the time the queued path applies to
    # hand the chosen app to, so the result instead reaches the same
    # registered handler as a second, synthetic dispatch.
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(40, 20)
    actions = app.actions()
    events = []

    def on_event(event):
        events.append(event)
        if "KeyPressed" in event:
            actions.choose_handler(str(scratch))

    app.set_handler(on_event)
    app.queue_dialog_events([_key_enter()])
    app.push_key_event(ord("a"))
    app.run(1)  # must not raise -- a direct `app.choose_handler(...)` call
    # from inside `on_event` would raise `ReentrantCallError` instead.

    resolved = [event for event in events if "ChooseHandlerResolved" in event]
    assert resolved == [
        {
            "ChooseHandlerResolved": {
                "path": str(scratch),
                "handler": {
                    "id": "stub-editor.desktop",
                    "name": "Stub Editor",
                    "is_default": True,
                },
            }
        }
    ]


@pytest.mark.usefixtures("freedesktop_handlers")
def test_choose_handler_escape_resolves_the_handler_to_none(tmp_path, monkeypatch):
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(40, 20)
    actions = app.actions()
    events = []

    def on_event(event):
        events.append(event)
        if "KeyPressed" in event:
            actions.choose_handler(str(scratch))

    app.set_handler(on_event)
    app.queue_dialog_events([_key_escape()])
    app.push_key_event(ord("a"))
    app.run(1)

    resolved = [event for event in events if "ChooseHandlerResolved" in event]
    assert resolved == [{"ChooseHandlerResolved": {"path": str(scratch), "handler": None}}]


def test_show_folder_dialog_queued_from_a_handler_calls_on_result_with_the_chosen_dir(tmp_path):
    # A direct `app.show_folder_dialog(...)` call from inside `on_event`
    # raises `ReentrantCallError`; the actions handle queues the picker
    # and hands the result to `on_result` once the dispatch returns.
    (tmp_path / "targetdir").mkdir()
    app = QuiApp(60, 20)
    actions = app.actions()
    results = []

    def on_event(event):
        if "KeyPressed" in event:
            actions.show_folder_dialog(on_result=results.append, initial_dir=str(tmp_path))

    app.set_handler(on_event)
    app.queue_dialog_events(
        [_key_char("t"), _key_char("a"), _key_char("r"), _key_char("g"), _key_enter()]
    )
    app.push_key_event(ord("a"))
    app.run(1)

    assert results == [str(tmp_path / "targetdir")]


def test_show_folder_dialog_cancelled_from_a_handler_calls_on_result_with_none(tmp_path):
    app = QuiApp(60, 20)
    actions = app.actions()
    results = []

    def on_event(event):
        if "KeyPressed" in event:
            actions.show_folder_dialog(on_result=results.append, initial_dir=str(tmp_path))

    app.set_handler(on_event)
    app.queue_dialog_events([_key_escape()])
    app.push_key_event(ord("a"))
    app.run(1)

    assert results == [None]


def test_show_file_open_and_save_dialogs_queued_from_a_handler_report_in_order(tmp_path):
    (tmp_path / "report.txt").write_text("hi")
    app = QuiApp(60, 20)
    actions = app.actions()
    results = []

    def on_event(event):
        if "KeyPressed" in event:
            actions.show_file_open_dialog(on_result=results.append, initial_dir=str(tmp_path))
            actions.show_file_save_dialog(
                on_result=results.append,
                initial_dir=str(tmp_path),
                initial_filename="out.csv",
            )

    app.set_handler(on_event)
    app.queue_dialog_events([_key_char(ch) for ch in "report"] + [_key_enter(), _key_enter()])
    app.push_key_event(ord("a"))
    app.run(1)

    assert results == [str(tmp_path / "report.txt"), str(tmp_path / "out.csv")]


def test_show_folder_dialog_on_result_can_queue_a_follow_up_action(tmp_path):
    # An action queued by `on_result` applies in the same step, so a
    # "picked X" dialog shows without waiting for another event.
    app = QuiApp(60, 20)
    actions = app.actions()

    def done(path):
        actions.show_overlay(
            "message_dialog",
            {"title": "Picked", "body": str(path), "buttons": [{"id": "ok", "label": "OK"}]},
        )

    def on_event(event):
        if "KeyPressed" in event:
            actions.show_folder_dialog(on_result=done, initial_dir=str(tmp_path))

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.screen_contains("Picked")


def test_show_folder_dialog_rejects_a_non_callable_on_result():
    app = QuiApp(10, 10)
    with pytest.raises(TypeError):
        app.actions().show_folder_dialog(on_result=5)


def test_show_folder_dialog_on_result_exception_raises_from_step(tmp_path):
    app = QuiApp(60, 20)
    actions = app.actions()

    def boom(_path):
        raise ValueError("on_result failed")

    def on_event(event):
        if "KeyPressed" in event:
            actions.show_folder_dialog(on_result=boom, initial_dir=str(tmp_path))

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    with pytest.raises(ValueError, match="on_result failed"):
        app.run(1)


def test_run_in_terminal_queued_from_a_handler_raises_when_headless():
    # Same headless-degrade contract as the direct `QuiApp.run_in_terminal`
    # call (`test_platform_services.py`): no `run_tui` session means no
    # real terminal was ever negotiated, so the queued action still fails
    # once applied -- it just fails via `app.run(1)` instead of raising
    # immediately, the same deferred-apply timing every other
    # `QuiAppActions` method here has.
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.run_in_terminal(["true"])

    app.set_handler(on_event)
    app.push_key_event(ord("a"))

    with pytest.raises(InternalError):
        app.run(1)


def test_multiple_actions_queued_from_one_dispatch_all_apply():
    app = QuiApp(40, 20)
    actions = app.actions()

    def on_event(_event):
        actions.show_overlay("toast", {"id": "toast:a", "title": "Alpha", "body": ""})
        actions.show_overlay("toast", {"id": "toast:b", "title": "Bravo", "body": ""})

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.screen_contains("Alpha")
    assert app.screen_contains("Bravo")


def test_define_style_queued_from_a_handler_repaints_the_classed_node():
    """`actions.define_style(name, overrides)` -- the deferred counterpart
    to `QuiApp.define_style`, which raises `ReentrantCallError` if called
    directly from a handler, the same guard every other method here
    sidesteps."""
    app = QuiApp(10, 1)
    app.define_style("card", {"bg": "#112233"})

    def render():
        return {
            "row": [
                {
                    "id": "td",
                    "text_display": {"id": "td", "lines": [{"spans": [{"text": "x"}]}]},
                    "class": "card",
                }
            ]
        }

    app.set_render(render)
    actions = app.actions()
    assert app.cell_colors(0, 0)[1] == (17, 34, 51)

    def on_event(_event):
        # A direct `app.define_style(...)` call from inside `on_event`
        # would raise `ReentrantCallError` instead.
        actions.define_style("card", {"bg": "#445566"})

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.cell_colors(0, 0)[1] == (68, 85, 102)


def test_apply_tab_activated_persists_without_a_click_or_pinning_the_descriptor():
    """`actions.apply_tab_activated(id, index)` makes `index` the engine's
    own stored active tab for `id`, the same persisted change a real
    `TabBar`/`TabActivated` click makes -- without a click, and without the
    render callback ever marking any tab `is_active` (it never does here,
    so the descriptor stays uncontrolled throughout, the shape
    `examples/file_manager.py`'s own `_details_pane` relies on)."""

    def render():
        return {
            "tab_bar": {
                "id": "deferred-test:tabs",
                "tabs": [{"label": "Tab 1"}, {"label": "Tab 2"}],
            }
        }

    app = QuiApp(40, 20, render=render)
    actions = app.actions()
    # A `TabBar` slot is tracked (and so present in the snapshot) from its
    # very first render, same as every other widget kind -- but with
    # nothing active yet, since the descriptor above never marks one.
    assert app.widget_state("deferred-test:tabs").get("active_tab") is None

    def on_event(_event):
        actions.apply_tab_activated("deferred-test:tabs", 1)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert app.widget_state("deferred-test:tabs")["active_tab"] == 1


# ── Clipboard methods: applied immediately, not queued ──────────────────


def test_direct_clipboard_write_text_from_a_handler_raises_already_borrowed():
    """Calling `QuiApp.clipboard_write_text` directly on `app` from inside
    its own handler re-enters the same pyclass instance `app.run` already
    holds borrowed for this dispatch -- PyO3's own raw `RuntimeError`, not
    `ReentrantCallError`, since no `guard_against_reentrant_call` wraps the
    clipboard methods. This is the failure `actions.clipboard_write_text`
    (below) exists to avoid."""
    app = QuiApp(40, 20)
    errors = []

    def on_event(_event):
        try:
            app.clipboard_write_text("should not get here")
        except RuntimeError as err:
            errors.append(err)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert len(errors) == 1
    assert "borrow" in str(errors[0]).lower()


def test_clipboard_write_text_is_usable_from_a_handler():
    app = QuiApp(40, 20)
    actions = app.actions()
    calls = []

    def on_event(_event):
        actions.clipboard_write_text("quadraui-py clipboard-from-handler marker")
        calls.append(True)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert calls == [True]


def test_direct_clipboard_read_text_from_a_handler_raises_already_borrowed():
    """`QuiApp.clipboard_read_text` has the same re-entrancy hazard
    `test_direct_clipboard_write_text_from_a_handler_raises_already_borrowed`
    documents for `clipboard_write_text` -- `actions.clipboard_read_text`
    (below) is the way around it for an Edit > Paste handler that needs
    clipboard text to hand to its own document state."""
    app = QuiApp(40, 20)
    errors = []

    def on_event(_event):
        try:
            app.clipboard_read_text()
        except RuntimeError as err:
            errors.append(err)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert len(errors) == 1
    assert "borrow" in str(errors[0]).lower()


def test_clipboard_read_text_from_a_handler_matches_the_direct_result():
    app = QuiApp(40, 20)
    actions = app.actions()
    results = []

    def on_event(_event):
        results.append(actions.clipboard_read_text())

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert len(results) == 1
    assert results[0] is None or isinstance(results[0], str)
    assert results[0] == app.clipboard_read_text() or results[0] is None


def test_clipboard_write_then_read_text_from_a_handler_does_not_raise():
    # Not an exact roundtrip assertion: a real system clipboard (arboard,
    # a background `wl-copy`/`xclip`/`xsel` write still in flight from an
    # earlier test's own write) can legitimately interleave with this
    # write, so only the shape (`str` or `None`) and "did not raise" are
    # asserted here -- same tolerance `test_clipboard.py`'s own roundtrip
    # test documents.
    app = QuiApp(40, 20)
    actions = app.actions()
    results = []

    def on_event(_event):
        actions.clipboard_write_text("quadraui-py actions clipboard roundtrip marker")
        results.append(actions.clipboard_read_text())

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert len(results) == 1
    assert results[0] is None or isinstance(results[0], str)


def test_clipboard_read_primary_selection_and_read_image_are_usable_from_a_handler():
    # Mirrors `test_clipboard_read_file_list_from_a_handler_matches_the_direct_result`
    # below: both collapse to `None` on the headless `TuiBackend` this
    # binding's clipboard always wraps, deterministically.
    app = QuiApp(40, 20)
    actions = app.actions()
    results = []

    def on_event(_event):
        results.append(actions.clipboard_read_primary_selection())
        results.append(actions.clipboard_read_image())

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert results == [None, None]


def test_clipboard_read_file_list_from_a_handler_matches_the_direct_result():
    # The headless `TuiBackend` this binding's clipboard always wraps has
    # no file-list channel at all, so both the deferred-free `actions`
    # call and the direct `QuiApp` call collapse to `None`, deterministically
    # (see `test_clipboard.py`'s own "richer clipboard formats" section).
    app = QuiApp(40, 20)
    actions = app.actions()
    results = []

    def on_event(_event):
        results.append(actions.clipboard_read_file_list())

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert results == [None]
    assert app.clipboard_read_file_list() is None


def test_clipboard_write_file_list_from_a_handler_raises_internal_error_not_already_borrowed():
    app = QuiApp(40, 20)
    actions = app.actions()
    errors = []

    def on_event(_event):
        try:
            actions.clipboard_write_file_list(["/tmp/a.txt"])
        except InternalError as err:
            errors.append(err)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)

    assert len(errors) == 1


def test_clipboard_methods_on_actions_do_not_require_app_run_to_apply():
    # Unlike every other `QuiAppActions` method, the clipboard ones never
    # go through `flush_deferred_actions` -- calling them outside a
    # handler, with no `app.run`/`app.step` in between, still takes effect
    # immediately rather than silently queuing for later.
    app = QuiApp(40, 20)
    actions = app.actions()
    actions.clipboard_write_text("quadraui-py clipboard-from-actions-directly marker")
    with pytest.raises(InternalError):
        actions.clipboard_write_file_list(["/tmp/a.txt"])
