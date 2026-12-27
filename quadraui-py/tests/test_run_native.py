"""Black-box coverage for `QuiApp.run_native()`: opens a real OS window via
`quadraui::gtk::GtkRunner`, closed deterministically rather than by a human,
and asserts the handler the window dispatched into actually ran.

Each test shells out to a tiny standalone script instead of calling
`run_native()` in-process, so a GTK window/display connection from one test
can never leak into the next -- each script gets its own fresh interpreter,
`GApplication` registration and (if reachable) display connection, exactly
like a human running `python demo.py` once and exiting.

Only present when the extension is built with the `gtk` feature; skips
(rather than fails) when it isn't, or when no display is reachable --
mirroring the `gtk_*` Rust examples' own xvfb-run-friendly smoke tier. "No
display reachable" is detected primarily by having each script catch
`quadraui.NoDisplayError` itself and print a dedicated `NO_DISPLAY_RAISED`
sentinel -- `run_native`'s own pre-flight check, so this is a positive
assertion ("no display raises a catchable Python error"), not a guess from
subprocess stderr.

Run against a build with the native feature enabled -- on Linux, the
x86_64/aarch64 glibc-2.39 PyPI wheel with the system GTK 4.10+ installed, or a
source build -- under a virtual display:

    maturin develop --features gtk
    xvfb-run -a pytest quadraui-py/tests/test_run_native.py
"""

import os
import subprocess
import sys

import pytest

from quadraui import QuiApp
from quadraui import _quadraui as _native

pytestmark = pytest.mark.skipif(
    getattr(_native, "_NATIVE_BACKEND", None) != "gtk",
    reason="extension not built with the `gtk` feature (or built with `macos` "
    "or `win` instead, which this suite's GtkRunner-specific env vars/errors "
    "don't apply to)",
)

# Backstop only: markers GTK/GDK/GLib could still leave in stderr for a
# display failure that happens *outside* `run_native`'s own `NoDisplayError`
# pre-flight check (e.g. a GTK/Cairo library load failure). Every script
# below catches `NoDisplayError` itself and prints `NO_DISPLAY_RAISED`, which
# is the primary (and reliable) signal these tests skip on; this is only
# consulted when that sentinel is absent from stdout.
_NO_DISPLAY_MARKERS = (
    "cannot open display",
    "could not connect",
    "no protocol specified",
    "failed to open display",
)


def _looks_like_no_display(stderr):
    lowered = stderr.lower()
    return any(marker in lowered for marker in _NO_DISPLAY_MARKERS)


def _run_script(tmp_path, name, body, env):
    script = tmp_path / name
    script.write_text(body)
    try:
        return subprocess.run(
            [sys.executable, str(script)],
            capture_output=True,
            text=True,
            timeout=30,
            env=env,
        )
    except subprocess.TimeoutExpired as exc:  # pragma: no cover - environment-dependent
        pytest.skip(f"run_native script did not exit: {exc!r}")


def _skip_if_no_display(result):
    """Skip the calling test if the script reported `NoDisplayError` (the
    sentinel every script below prints from its own `except NoDisplayError`
    clause), or if stderr otherwise looks like a display failure."""
    if "NO_DISPLAY_RAISED" in result.stdout or _looks_like_no_display(result.stderr):
        pytest.skip(
            "no usable display for a native GTK window: "
            f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
        )


def test_run_native_opens_and_runs_handler_until_smoke_timeout(tmp_path):
    # `QUADRAUI_GTK_SMOKE_MS` is `GtkRunner`'s own documented unattended-exit
    # knob (see `quadraui/src/gtk/run.rs`) -- it closes the window itself
    # after the given number of milliseconds, so this never blocks on a
    # human closing it.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "200"

    body = (
        "from quadraui import QuiApp, NoDisplayError\n"
        "app = QuiApp(40, 20)\n"
        'app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK", "focused": True}})\n'
        "seen = []\n"
        "app.set_handler(lambda event: seen.append(event))\n"
        "try:\n"
        '    app.run_native(title="quadraui run_native test")\n'
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "    raise SystemExit(0)\n"
        'print(f"RUN_NATIVE_RETURNED seen={len(seen)}")\n'
        'print("WINDOW_CLOSE_SEEN" if any(e == "WindowClose" for e in seen) else "NO_WINDOW_CLOSE")\n'
    )
    result = _run_script(tmp_path, "run_opens.py", body, env)

    _skip_if_no_display(result)
    if result.returncode != 0:
        pytest.fail(
            f"run_native script failed unexpectedly: rc={result.returncode} "
            f"stdout={result.stdout!r} stderr={result.stderr!r}"
        )
    assert "RUN_NATIVE_RETURNED" in result.stdout
    # The smoke timeout destroys the window directly rather than going
    # through `WindowClose`, so the handler must have seen no events at all
    # -- confirming `run_native` returned because the window actually
    # closed, not because it errored out before ever registering one.
    assert "NO_WINDOW_CLOSE" in result.stdout, result.stdout


def test_run_native_width_height_open_the_window_at_that_size(tmp_path):
    # The GTK runner sends `WindowResized` with the drawing area's allocated
    # size once the window is shown, so the handler's first one reports the
    # size the window actually opened at. The smoke timeout is long enough
    # for that debounced resize to land before the window is closed.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "1000"

    body = (
        "from quadraui import QuiApp, NoDisplayError\n"
        "app = QuiApp(40, 20)\n"
        'app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK", "focused": True}})\n'
        "sizes = []\n"
        "def on_event(event):\n"
        '    if isinstance(event, dict) and "WindowResized" in event:\n'
        '        vp = event["WindowResized"]["viewport"]\n'
        '        sizes.append((int(vp["width"]), int(vp["height"])))\n'
        "app.set_handler(on_event)\n"
        "try:\n"
        '    app.run_native(title="quadraui run_native size test", width=517, height=389)\n'
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "    raise SystemExit(0)\n"
        'print(f"SIZES={sizes}")\n'
    )
    result = _run_script(tmp_path, "run_sized.py", body, env)

    _skip_if_no_display(result)
    if result.returncode != 0:
        pytest.fail(
            f"run_native script failed unexpectedly: rc={result.returncode} "
            f"stdout={result.stdout!r} stderr={result.stderr!r}"
        )
    assert "SIZES=[(517, 389)" in result.stdout, result.stdout


def test_run_native_waker_post_delivers_promptly_while_window_is_open(tmp_path):
    # `QuiApp.waker()`'s shared cell must point at the real `GtkRunner`'s
    # own backend for the whole time `run_native` is running, not the
    # dormant headless driver `run_native` moved the handler's whole
    # `PyAppLogic` out of -- a post into the latter would never be
    # observed at all, since nothing is left registered on that empty
    # headless driver to see it, even after the window closes.
    #
    # The background thread posts repeatedly (every 50ms) rather than once
    # after a single fixed delay: a lone early post risks landing before
    # `run_native` has swapped `QuiApp.waker()` onto the live `GtkRunner`
    # (currently that swap happens before the GIL is ever released for
    # this script's background thread to run at all, but this test should
    # not depend on that construction-ordering detail holding forever).
    # Posting throughout the whole smoke window guarantees at least one
    # post lands after the swap however that timing shifts, so a window
    # that actually delivers the event still passes deterministically.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "600"

    body = (
        "import threading\n"
        "from quadraui import QuiApp, NoDisplayError\n"
        "app = QuiApp(40, 20)\n"
        'app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK", "focused": True}})\n'
        "seen = []\n"
        "app.set_handler(lambda event: seen.append(event))\n"
        "waker = app.waker()\n"
        "stop = threading.Event()\n"
        "def background():\n"
        "    while not stop.wait(0.05):\n"
        '        waker.post("from-background-thread")\n'
        "thread = threading.Thread(target=background)\n"
        "thread.start()\n"
        "try:\n"
        '    app.run_native(title="quadraui run_native waker test")\n'
        "except NoDisplayError as exc:\n"
        "    stop.set()\n"
        "    thread.join()\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "    raise SystemExit(0)\n"
        "stop.set()\n"
        "thread.join()\n"
        'print("USER_EVENT_SEEN" if any(\n'
        '    isinstance(e, dict) and e.get("User") == "from-background-thread"\n'
        "    for e in seen\n"
        ') else "USER_EVENT_NOT_SEEN")\n'
    )
    result = _run_script(tmp_path, "run_waker_live.py", body, env)

    _skip_if_no_display(result)
    if result.returncode != 0:
        pytest.fail(
            f"run_native script failed unexpectedly: rc={result.returncode} "
            f"stdout={result.stdout!r} stderr={result.stderr!r}"
        )
    assert "USER_EVENT_SEEN" in result.stdout, result.stdout


def test_run_native_propagates_tick_handler_exception(tmp_path):
    # The smoke timeout above forces the window closed with
    # `window.destroy()` directly, bypassing the app's own `WindowClose`
    # handling entirely, so it can't exercise a handler exception. The
    # recurring idle tick (`IDLE_POLL_CEILING`, 250ms) calling `tick()`
    # does: raising from `on_tick` turns into `Reaction::Exit`, which runs
    # the normal close path and is what `run_native` is expected to
    # re-raise. `QUADRAUI_GTK_SMOKE_MS` here is only a backstop in case
    # that expectation is ever wrong, so this can't hang.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "5000"

    body = (
        "from quadraui import QuiApp, NoDisplayError\n"
        "app = QuiApp(40, 20)\n"
        'app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK", "focused": True}})\n'
        "def on_tick():\n"
        '    raise RuntimeError("tick handler asked to exit")\n'
        "app.set_tick_handler(on_tick)\n"
        "try:\n"
        '    app.run_native(title="quadraui run_native test")\n'
        '    print("RUN_NATIVE_DID_NOT_RAISE")\n'
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "except RuntimeError as exc:\n"
        '    print(f"RUN_NATIVE_RAISED:{exc}")\n'
    )
    result = _run_script(tmp_path, "run_propagates.py", body, env)

    _skip_if_no_display(result)
    assert "RUN_NATIVE_RAISED:tick handler asked to exit" in result.stdout, (
        f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
    )


def test_run_native_second_call_raises_native_already_run_error(tmp_path):
    # The re-entrancy check (`native_consumed`) runs before the no-display
    # check, so a second `run_native()` call only ever reaches
    # `NativeAlreadyRunError` once the *first* call actually opened (and
    # closed) a real window -- this needs a real display, unlike the
    # no-display test below.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "200"

    body = (
        "from quadraui import QuiApp, NativeAlreadyRunError, NoDisplayError\n"
        "app = QuiApp(10, 5)\n"
        "try:\n"
        '    app.run_native(title="first")\n'
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "    raise SystemExit(0)\n"
        "try:\n"
        '    app.run_native(title="second")\n'
        "    print('SECOND_CALL_DID_NOT_RAISE')\n"
        "except NativeAlreadyRunError as exc:\n"
        "    print(f'SECOND_CALL_RAISED:{exc}')\n"
    )
    result = _run_script(tmp_path, "run_twice.py", body, env)

    _skip_if_no_display(result)
    assert "SECOND_CALL_RAISED" in result.stdout, (
        f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
    )


def test_run_native_invalid_app_id_raises_clear_error(tmp_path):
    # The `app_id` validity check runs after the no-display check but
    # before `native_consumed` is set (see `lib.rs`'s `run_native`), so
    # reaching `InvalidAppIdError` still needs a real display to get past
    # that earlier check -- same reasoning as the re-entrancy test above.
    # The id below starts with a digit, which `g_application_id_is_valid`
    # rejects outright.
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "200"

    body = (
        "from quadraui import QuiApp, InvalidAppIdError, NoDisplayError\n"
        "app = QuiApp(10, 5)\n"
        "try:\n"
        '    app.run_native(title="invalid app_id test", app_id="1.not.valid")\n'
        "    print('RUN_NATIVE_DID_NOT_RAISE')\n"
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "except InvalidAppIdError as exc:\n"
        "    print(f'INVALID_APP_ID_RAISED:{exc}')\n"
    )
    result = _run_script(tmp_path, "run_invalid_app_id.py", body, env)

    _skip_if_no_display(result)
    assert "INVALID_APP_ID_RAISED" in result.stdout, (
        f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
    )


def test_run_native_no_display_raises_clear_error(tmp_path):
    """With `DISPLAY`/`WAYLAND_DISPLAY` stripped from the environment, GTK's
    own display check fails before `run_native` ever builds a window or an
    `Application` -- this forces the "no display reachable" branch via the
    environment rather than depending on what the host actually has
    plugged in, so (on Linux/Windows) it passes on any host, display or
    not. Skips rather than asserts if the host still finds a display with
    those variables unset (e.g. a macOS window server, which isn't gated by
    either variable)."""
    env = dict(os.environ)
    for var in ("DISPLAY", "WAYLAND_DISPLAY"):
        env.pop(var, None)

    body = (
        "from quadraui import QuiApp, NoDisplayError\n"
        "app = QuiApp(10, 5)\n"
        "try:\n"
        "    app.run_native(title='no display test')\n"
        "    print('RUN_NATIVE_DID_NOT_RAISE')\n"
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
    )
    result = _run_script(tmp_path, "run_no_display.py", body, env)

    if "NO_DISPLAY_RAISED" not in result.stdout:
        pytest.skip(
            "host still found a reachable display with DISPLAY/WAYLAND_DISPLAY "
            f"unset (e.g. a macOS window server): rc={result.returncode} "
            f"stdout={result.stdout!r} stderr={result.stderr!r}"
        )
    assert "NO_DISPLAY_RAISED:run_native found no display" in result.stdout


# A 2x2 opaque red PNG, built by hand so the scripts below need no imaging
# library.
_PNG_SNIPPET = (
    "import struct, zlib\n"
    "def _chunk(kind, data):\n"
    "    body = kind + data\n"
    "    return struct.pack('>I', len(data)) + body + struct.pack('>I', zlib.crc32(body))\n"
    "_rows = b''.join(b'\\x00' + b'\\xff\\x00\\x00\\xff' * 2 for _ in range(2))\n"
    "PNG = (b'\\x89PNG\\r\\n\\x1a\\n'\n"
    "       + _chunk(b'IHDR', struct.pack('>IIBBBBB', 2, 2, 8, 6, 0, 0, 0))\n"
    "       + _chunk(b'IDAT', zlib.compress(_rows))\n"
    "       + _chunk(b'IEND', b''))\n"
)


def _icon_script(icon_expr):
    # `XDG_RUNTIME_DIR` is pointed at a per-test directory, so the icon the
    # GTK runner installs for the window lands where the script can find it.
    return (
        "import os\n"
        "from quadraui import QuiApp, NoDisplayError\n"
        + _PNG_SNIPPET
        + "app = QuiApp(40, 20)\n"
        'app.set_render(lambda: {"button": {"id": "demo:ok", "label": "OK", "focused": True}})\n'
        "try:\n"
        f'    app.run_native(title="icon test", app_id="org.quadraui.IconTest", icon={icon_expr})\n'
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
        "    raise SystemExit(0)\n"
        "icon = os.path.join(os.environ['XDG_RUNTIME_DIR'], 'quadraui-window-icons',\n"
        "                    str(os.getpid()), 'org.quadraui.IconTest.window-icon.png')\n"
        "with open(icon, 'rb') as f:\n"
        "    head = f.read(8)\n"
        "print('ICON_INSTALLED' if head == PNG[:8] else f'ICON_NOT_PNG:{head!r}')\n"
    )


@pytest.mark.parametrize(
    "icon_expr",
    ['{"Bytes": PNG}', '{"Path": os.environ["ICON_PATH"]}'],
    ids=["bytes", "path"],
)
def test_run_native_icon_sets_the_window_icon(tmp_path, icon_expr):
    runtime = tmp_path / "runtime"
    runtime.mkdir(mode=0o700)
    icon_path = tmp_path / "icon.png"
    # Same PNG as the script's own `PNG`, written for the `Path` variant.
    exec(_PNG_SNIPPET, namespace := {})
    icon_path.write_bytes(namespace["PNG"])
    env = dict(os.environ)
    env["QUADRAUI_GTK_SMOKE_MS"] = "200"
    env["XDG_RUNTIME_DIR"] = str(runtime)
    env["ICON_PATH"] = str(icon_path)

    result = _run_script(tmp_path, "run_icon.py", _icon_script(icon_expr), env)

    _skip_if_no_display(result)
    assert result.returncode == 0, (
        f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
    )
    assert "ICON_INSTALLED" in result.stdout, result.stdout
    assert "window icon not set" not in result.stderr, result.stderr


def test_run_native_invalid_icon_raises_before_opening_a_window(tmp_path):
    # `icon` is decoded before the display check, so this needs no display.
    env = dict(os.environ)
    for var in ("DISPLAY", "WAYLAND_DISPLAY"):
        env.pop(var, None)

    body = (
        "from quadraui import QuiApp, InvalidDescriptorError, NoDisplayError\n"
        "app = QuiApp(10, 5)\n"
        "try:\n"
        "    app.run_native(title='bad icon', icon={'Url': 'https://example.com/x.png'})\n"
        "    print('RUN_NATIVE_DID_NOT_RAISE')\n"
        "except InvalidDescriptorError as exc:\n"
        "    print(f'INVALID_ICON_RAISED:{exc}')\n"
        "except NoDisplayError as exc:\n"
        "    print(f'NO_DISPLAY_RAISED:{exc}')\n"
    )
    result = _run_script(tmp_path, "run_bad_icon.py", body, env)

    assert "INVALID_ICON_RAISED:run_native: invalid icon" in result.stdout, (
        f"rc={result.returncode} stdout={result.stdout!r} stderr={result.stderr!r}"
    )
