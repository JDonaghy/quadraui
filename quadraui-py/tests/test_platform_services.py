"""Black-box coverage for `QuiApp`'s platform-services surface:
`show_file_open_dialog`/`show_file_save_dialog`/`show_folder_dialog` (plus
the `queue_dialog_events` scripting hook they share), `system_theme`, and
`platform_name`.

Every one of these resolves `quadraui::PlatformServices` off this `QuiApp`'s
own headless `TuiBackend` (never a `run_native` window), so every assertion
below is reachable with no real terminal, no real desktop session, and no
native dialog -- the same "auto / headless oracle" story the issue tracking
this file explains. `send_notification`/`open_url`/`reveal_in_file_manager`/
`open_path`/`beep` are fire-and-forget native effects with no assertable
return value; this file only proves they're callable and don't raise on an
obviously-benign input -- their actual visible effect needs a human at a
real terminal, noted in this PR's SMOKE_TESTS instead of asserted here.
`move_to_trash`/`restore_from_trash` are the two exceptions: both have a
directly observable filesystem effect (the file disappears, then
reappears), so this file asserts on that instead of only "didn't raise".

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_platform_services.py
"""

import stat

import pytest

from quadraui import QuiApp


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


# ─── Folder picker (the issue's named acceptance case) ───────────────────


def test_show_folder_dialog_confirms_a_selected_path(tmp_path):
    (tmp_path / "targetdir").mkdir()
    app = QuiApp(60, 20)

    # Filter down to the one subdirectory whose name contains "targ", then
    # confirm it -- same script shape as the Rust-side
    # `show_folder_open_dialog_confirms_a_selected_path` test this mirrors.
    app.queue_dialog_events(
        [_key_char("t"), _key_char("a"), _key_char("r"), _key_char("g"), _key_enter()]
    )

    result = app.show_folder_dialog(initial_dir=str(tmp_path))

    assert result == str(tmp_path / "targetdir")


def test_show_folder_dialog_cancelled_returns_none(tmp_path):
    (tmp_path / "targetdir").mkdir()
    app = QuiApp(60, 20)

    app.queue_dialog_events([_key_escape()])

    assert app.show_folder_dialog(initial_dir=str(tmp_path)) is None


def test_show_folder_dialog_with_nothing_queued_cancels_immediately(tmp_path):
    # No `queue_dialog_events` call at all -- the nested loop's very first
    # synthesized event is Escape, so this must resolve to `None` rather
    # than hang.
    app = QuiApp(10, 10)
    assert app.show_folder_dialog(initial_dir=str(tmp_path)) is None


# ─── File open/save pickers ───────────────────────────────────────────────


def test_show_file_open_dialog_confirms_a_selected_path(tmp_path):
    (tmp_path / "report.txt").write_text("hi")
    app = QuiApp(60, 20)

    app.queue_dialog_events(
        [
            _key_char("r"),
            _key_char("e"),
            _key_char("p"),
            _key_char("o"),
            _key_char("r"),
            _key_char("t"),
            _key_enter(),
        ]
    )

    result = app.show_file_open_dialog(initial_dir=str(tmp_path))

    assert result == str(tmp_path / "report.txt")


def test_show_file_save_dialog_seeds_the_initial_filename(tmp_path):
    app = QuiApp(60, 20)
    app.queue_dialog_events([_key_enter()])

    result = app.show_file_save_dialog(
        initial_dir=str(tmp_path), initial_filename="untitled.txt"
    )

    assert result == str(tmp_path / "untitled.txt")


# ─── System theme / platform identity ──────────────────────────────────────


def test_system_theme_reports_dark_from_colorfgbg(monkeypatch):
    monkeypatch.setenv("COLORFGBG", "15;0")
    app = QuiApp(10, 10)

    theme = app.system_theme()

    assert theme["dark"] is True
    assert theme["accent"] is None
    assert theme["high_contrast"] is False


def test_system_theme_reports_light_from_colorfgbg(monkeypatch):
    monkeypatch.setenv("COLORFGBG", "0;15")
    app = QuiApp(10, 10)

    theme = app.system_theme()

    assert theme["dark"] is False


def test_system_theme_raises_when_colorfgbg_is_unset(monkeypatch):
    monkeypatch.delenv("COLORFGBG", raising=False)
    app = QuiApp(10, 10)

    with pytest.raises(Exception):
        app.system_theme()


def test_platform_name_is_tui():
    app = QuiApp(10, 10)
    assert app.platform_name() == "tui"


# ─── Fire-and-forget native effects ────────────────────────────────────────
#
# No native desktop/terminal session is guaranteed under `pytest` -- these
# only prove the call is reachable and well-typed, not that anything
# actually appeared on screen. See this module's own doc and the owning
# PR's SMOKE_TESTS for the manual-verification story.


def test_send_notification_does_not_raise():
    app = QuiApp(10, 10)
    app.send_notification("Title", "Body")
    app.send_notification("Title", "Body", urgent=True, silent=True, tag="t1")


def test_beep_does_not_raise():
    app = QuiApp(10, 10)
    app.beep()


@pytest.mark.usefixtures("working_trash")
def test_move_to_trash_moves_a_real_file(tmp_path):
    victim = tmp_path / "doomed.txt"
    victim.write_text("bye")
    app = QuiApp(10, 10)

    app.move_to_trash(str(victim))

    assert not victim.exists()


@pytest.mark.usefixtures("working_trash")
def test_restore_from_trash_puts_the_file_back(tmp_path):
    victim = tmp_path / "doomed.txt"
    victim.write_text("bye")
    app = QuiApp(10, 10)

    app.move_to_trash(str(victim))
    assert not victim.exists()

    app.restore_from_trash(str(victim))

    assert victim.exists()
    assert victim.read_text() == "bye"


def test_restore_from_trash_on_a_path_never_trashed_raises():
    app = QuiApp(10, 10)

    with pytest.raises(Exception):
        app.restore_from_trash("/tmp/quadraui-1924-never-trashed-does-not-exist.txt")


def test_run_in_terminal_on_a_headless_app_raises_unsupported():
    # This `QuiApp` never called `run_tui`, so its backend never
    # negotiated a real terminal to suspend -- `run_in_terminal` must
    # raise rather than silently no-op or spawn anything.
    app = QuiApp(10, 10)

    with pytest.raises(Exception):
        app.run_in_terminal(["true"])


def test_run_in_terminal_rejects_empty_argv():
    app = QuiApp(10, 10)

    with pytest.raises(Exception):
        app.run_in_terminal([])


# ─── list_handlers / choose_handler / open_with ──────────────────────────
#
# Real only on freedesktop.org-Unix, via the `xdg-mime`/`gio` CLIs -- see
# `quadraui::platform::handlers`'s own doc. `$PATH`/`$XDG_DATA_DIRS` are
# stubbed through `monkeypatch` (auto-restored after each test, same as
# `test_system_theme_reports_dark_from_colorfgbg`'s `$COLORFGBG` override
# above) so these assertions are deterministic regardless of what desktop
# tooling the host running this test actually has installed.


def _write_stub_handler_tools(tmp_path):
    """Stubs `xdg-mime`/`gio` under `tmp_path` to answer a single
    deterministic handler app ("Stub Editor"). Returns `(bin_dir,
    data_dir)` for the caller to point `$PATH`/`$XDG_DATA_DIRS` at.
    """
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
def test_list_handlers_reports_a_real_handler_through_a_path_stub(tmp_path, monkeypatch):
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(10, 10)

    assert app.list_handlers(str(scratch)) == [
        {"id": "stub-editor.desktop", "name": "Stub Editor", "is_default": True}
    ]


@pytest.mark.usefixtures("freedesktop_handlers")
def test_choose_handler_confirms_the_default_app_through_a_path_stub(tmp_path, monkeypatch):
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(10, 10)
    app.queue_dialog_events([_key_enter()])

    assert app.choose_handler(str(scratch)) == {
        "id": "stub-editor.desktop",
        "name": "Stub Editor",
        "is_default": True,
    }


@pytest.mark.usefixtures("freedesktop_handlers")
def test_choose_handler_escape_resolves_to_none(tmp_path, monkeypatch):
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(10, 10)
    app.queue_dialog_events([_key_escape()])

    assert app.choose_handler(str(scratch)) is None


@pytest.mark.usefixtures("freedesktop_handlers")
def test_open_with_delegates_to_the_stubbed_launcher(tmp_path, monkeypatch):
    # Fire-and-forget, like `open_path`/`beep` above -- this only proves
    # it's callable and doesn't raise against the stub.
    bin_dir, data_dir = _write_stub_handler_tools(tmp_path)
    monkeypatch.setenv("PATH", str(bin_dir))
    monkeypatch.setenv("XDG_DATA_DIRS", str(data_dir))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(10, 10)
    app.open_with(str(scratch), "stub-editor.desktop")


def test_list_handlers_raises_when_no_opener_tool_is_installed(tmp_path, monkeypatch):
    empty_bin = tmp_path / "empty-bin"
    empty_bin.mkdir()
    monkeypatch.setenv("PATH", str(empty_bin))
    scratch = tmp_path / "scratch.txt"
    scratch.write_text("hi")

    app = QuiApp(10, 10)

    with pytest.raises(Exception):
        app.list_handlers(str(scratch))
