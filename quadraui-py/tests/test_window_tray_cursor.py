"""Black-box coverage for `QuiApp`'s window-control/tray/pointer-cursor/
focus surface: `set_title`/`set_document_edited`/`set_represented_filename`/
`set_decorated`/`minimize` (`quadraui::WindowControl`), `toggle_maximize`
(`quadraui::Backend::toggle_window_maximize`), `close` (requests this
app's own run loop exit), `begin_window_drag`/`begin_window_resize`
(`quadraui::Backend::begin_window_drag`/`begin_window_resize` -- the
client-side-titlebar drag-to-move/edge-resize gestures an app drawing its
own title bar hit-tests and arms itself), `set_tray_icon`/
`set_tray_tooltip`/`set_tray_menu` (`quadraui::backend::TrayService`),
`set_cursor` and `set_focus` (`quadraui::Backend::set_cursor`/
`set_focus`) -- plus their `QuiAppActions` deferred counterparts, for use
from inside a registered handler.

Every one of these resolves off this `QuiApp`'s own headless `TuiBackend`
(never a `run_native` window). `TuiBackend` genuinely implements
`set_title` (OSC 0/2) and `set_cursor` genuinely always answers `False`
(no native pointer concept) -- both asserted directly here. Every other
`WindowControl` method, and the whole `TrayService` surface (TUI has no
tray/status-bar concept at all), inherit `Err(BackendError::Unsupported)`
on this backend -- also asserted directly, the same "lock in the current
behavior" shape `test_accelerators.py`'s
`test_register_global_shortcut_raises_internal_error_on_this_binding` uses
for an analogous backend gap. `toggle_maximize`/`begin_window_drag`/
`begin_window_resize` aren't `WindowControl` methods at all (they live on
`Backend` directly) and always answer `False` on a backend with no window,
same as `set_cursor`. `close` has no backend call behind it at all -- it
only sets a flag `handle`/`tick` read -- so it behaves identically on this
headless backend and a real window. The *visible* effect of a real window
title/tray icon/pointer glyph/minimize/maximize/drag/resize needs a
`run_native` window and a human at a real desktop session -- noted in
this PR's SMOKE_TESTS instead of asserted here.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_window_tray_cursor.py
"""

import pytest

from quadraui import InternalError, InvalidDescriptorError, QuiApp


def _key_char(ch):
    return {
        "KeyPressed": {
            "key": {"Char": ch},
            "modifiers": {"shift": False, "ctrl": False, "alt": False, "cmd": False},
            "repeat": False,
        }
    }


# ─── WindowControl ─────────────────────────────────────────────────────


def test_set_title_succeeds_on_the_headless_backend():
    # TUI's one genuine `WindowControl` capability: `set_title` emits OSC
    # 0/2 and does not raise, unlike every other method on this surface.
    app = QuiApp(10, 10)
    app.set_title("quadraui-files")


def test_set_document_edited_raises_internal_error_on_this_binding():
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_document_edited(True)


def test_set_represented_filename_raises_internal_error_on_this_binding():
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_represented_filename("/tmp/report.pdf")


def test_set_represented_filename_accepts_none_to_clear():
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_represented_filename(None)


def test_set_decorated_raises_internal_error_on_this_binding():
    # No `WindowControl::set_decorated` override on `TuiBackend` -- a
    # terminal has no native chrome to hide, same gap as
    # `set_document_edited`.
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_decorated(False)


def test_minimize_raises_internal_error_on_this_binding():
    # No `WindowControl::minimize` override on `TuiBackend` -- a terminal
    # has no window to iconify, same gap as `set_document_edited`.
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.minimize()


# ─── Window maximize/close ───────────────────────────────────────────


def test_toggle_maximize_returns_false_on_the_headless_backend():
    # `Backend::toggle_window_maximize` lives on `Backend` directly, not
    # `WindowControl` -- no window to toggle, so `False`, not an error,
    # same "no-op on a windowless backend" contract `set_cursor` has.
    app = QuiApp(10, 10)
    assert app.toggle_maximize() is False


def test_close_stops_the_run_loop():
    app = QuiApp(10, 10)
    app.close()
    # No event/tick dispatch needed first: `step`'s own idle branch calls
    # `tick`, which merges in the exit this just requested.
    assert app.run(1) is False


def test_close_from_inside_a_tick_handler_stops_the_run_loop():
    app = QuiApp(10, 10)
    actions = app.actions()
    app.set_tick_handler(lambda: actions.close())
    assert app.run(1) is False


# ─── Client-side titlebar: drag-to-move / edge-resize ────────────────


def test_begin_window_drag_returns_false_with_no_primed_press():
    # No window (headless `TuiBackend`) and no primed press context
    # either -- `Backend::begin_window_drag` answers `False`, not an
    # error, same no-op contract `toggle_maximize` has.
    app = QuiApp(10, 10)
    assert app.begin_window_drag() is False


def test_begin_window_resize_returns_false_with_no_primed_press():
    app = QuiApp(10, 10)
    assert app.begin_window_resize("east") is False


def test_begin_window_resize_rejects_an_unknown_edge():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.begin_window_resize("not-an-edge")


# ─── TrayService ───────────────────────────────────────────────────────


def test_set_tray_icon_raises_internal_error_on_this_binding():
    # `Backend::tray` stays `None` forever on `TuiBackend` -- a terminal has
    # no notification-area/menu-bar concept at all.
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_tray_icon({"Path": "/tmp/icon.png"})


def test_set_tray_icon_rejects_a_malformed_descriptor():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.set_tray_icon({"NotAVariant": "oops"})


def test_set_tray_tooltip_raises_internal_error_on_this_binding():
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_tray_tooltip("quadraui-files")


def _tray_menu_items():
    return [
        {"id": "quit", "label": {"spans": [{"text": "Quit", "fg": None, "bg": None}]}},
    ]


def test_set_tray_menu_raises_internal_error_on_this_binding():
    app = QuiApp(10, 10)
    with pytest.raises(InternalError):
        app.set_tray_menu(_tray_menu_items())


def test_set_tray_menu_rejects_a_malformed_descriptor():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.set_tray_menu([{"not": "an item"}])


# ─── Pointer cursor ─────────────────────────────────────────────────────


def test_set_cursor_returns_false_on_the_headless_backend():
    # No native pointer concept on TUI -- `Backend::set_cursor` always
    # answers `False`, not an error, same as a windowed backend before its
    # window exists.
    app = QuiApp(10, 10)
    assert app.set_cursor("pointer") is False
    assert app.set_cursor("grabbing") is False
    assert app.set_cursor("resize", edge="east") is False


def test_set_cursor_rejects_an_unknown_shape():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.set_cursor("not-a-shape")


def test_set_cursor_resize_without_an_edge_raises():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.set_cursor("resize")


def test_set_cursor_rejects_an_unknown_edge():
    app = QuiApp(10, 10)
    with pytest.raises(InvalidDescriptorError):
        app.set_cursor("resize", edge="not-an-edge")


# ─── Keyboard focus ─────────────────────────────────────────────────────


def test_set_focus_reports_whether_it_actually_changed_anything():
    app = QuiApp(10, 10)
    app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK"}})
    app.screen()
    assert app.set_focus("demo:ok") is True, "moving onto a fresh id must report a change"
    assert app.set_focus("demo:ok") is False, "setting the same id again must report no change"


# ─── `QuiAppActions` deferred counterparts ───────────────────────────────


def test_set_title_queued_from_a_handler_does_not_raise_already_borrowed():
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.set_title("quadraui-files: report.pdf")

    app.set_handler(on_event)

    # A direct `app.set_title(...)` call from inside `on_event` would raise
    # `ReentrantCallError` instead -- this only proves the deferred path
    # doesn't.
    app.push_key_event(ord("a"))
    app.run(1)


def test_set_cursor_queued_from_a_handler_does_not_raise():
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.set_cursor("col_resize")

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)


def test_set_focus_queued_from_a_handler_does_not_raise():
    # Same shape as `actions().set_cursor`'s own parity test above --
    # `QuiAppActions.set_focus` has no return value either (see that
    # method's own doc), so this only proves the deferred path is
    # reachable from a handler at all.
    app = QuiApp(10, 10)
    app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK"}})
    app.screen()
    actions = app.actions()

    def on_event(_event):
        actions.set_focus("demo:ok")

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)


def test_set_decorated_queued_from_a_handler_reraises_its_error():
    # Same shape as `test_set_document_edited_queued_from_a_handler_reraises_its_error`
    # below -- `set_decorated` is a `WindowControl` method too.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.set_decorated(False)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    with pytest.raises(InternalError):
        app.run(1)


def test_minimize_queued_from_a_handler_reraises_its_error():
    # Same shape as `test_set_document_edited_queued_from_a_handler_reraises_its_error`
    # below -- `minimize` is a `WindowControl` method too.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.minimize()

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    with pytest.raises(InternalError):
        app.run(1)


def test_toggle_maximize_queued_from_a_handler_does_not_raise():
    # `toggle_maximize` never fails (it's `Backend::toggle_window_maximize`,
    # which returns a plain `bool`, never a `ServiceResult`) -- same
    # "reachable from a handler, no return value" shape as
    # `test_set_cursor_queued_from_a_handler_does_not_raise`.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.toggle_maximize()

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)


def test_close_queued_from_a_handler_stops_the_run_loop():
    # The inline-close-button scenario `QuiApp.close`'s own doc names:
    # requested from inside the registered event handler (not a `tick`
    # callback, covered separately above), it still ends the run loop on
    # this same dispatch.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.close()

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    assert app.run(1) is False


def test_begin_window_drag_queued_from_a_handler_does_not_raise():
    # Same "reachable from a handler, no return value" shape as
    # `test_toggle_maximize_queued_from_a_handler_does_not_raise`.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.begin_window_drag()

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)


def test_begin_window_resize_queued_from_a_handler_rejects_an_unknown_edge():
    # Decoding happens synchronously inside the queueing call itself, same
    # as `test_set_tray_menu_queued_from_a_handler_rejects_a_malformed_descriptor`.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        with pytest.raises(InvalidDescriptorError):
            actions.begin_window_resize("not-an-edge")

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)


def test_set_document_edited_queued_from_a_handler_reraises_its_error():
    # `with_window`/`with_tray`'s `Err(BackendError::Unsupported)` on this
    # backend still surfaces -- `flush_deferred_actions` records it onto
    # `pending_error`, and `run` re-raises it once the dispatch that
    # queued it finishes, same as a failing `open_path`/`move_to_trash`.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        actions.set_document_edited(True)

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    with pytest.raises(InternalError):
        app.run(1)


def test_set_tray_menu_queued_from_a_handler_rejects_a_malformed_descriptor():
    # Decoding happens synchronously inside the queueing call itself, from
    # the handler's own call frame -- a malformed descriptor still raises
    # right there, not deferred to `flush_deferred_actions`.
    app = QuiApp(10, 10)
    actions = app.actions()

    def on_event(_event):
        with pytest.raises(InvalidDescriptorError):
            actions.set_tray_menu([{"not": "an item"}])

    app.set_handler(on_event)
    app.push_key_event(ord("a"))
    app.run(1)
