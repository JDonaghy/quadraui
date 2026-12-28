"""Shared fixtures for the `quadraui-py` suite that gate a test on a host
capability the headless test run may not have.

- `freedesktop_handlers`: `list_handlers` / `choose_handler` / `open_with`
  are real only on freedesktop.org Unix (`quadraui::platform::handlers` is
  `cfg(all(unix, not(target_os = "macos")))`); on macOS and Windows they
  answer `Unsupported` by design, so the `xdg-mime`/`gio`-stub tests skip.
- `working_trash`: `move_to_trash` on macOS goes through Finder via Apple
  Events, which a sandboxed or non-GUI session may not be authorised to
  send. One probe per session decides; any other failure still fails.
"""

import os
import sys

import pytest

from quadraui import InternalError, QuiApp

_FREEDESKTOP = os.name == "posix" and sys.platform != "darwin"


@pytest.fixture
def freedesktop_handlers():
    if not _FREEDESKTOP:
        pytest.skip(
            "per-file handler apps are real only on freedesktop.org Unix; "
            f"this host is {sys.platform}"
        )


@pytest.fixture(scope="session")
def _trash_probe(tmp_path_factory):
    probe = tmp_path_factory.mktemp("trash-probe") / "probe.txt"
    probe.write_text("probe")
    try:
        QuiApp(10, 10).move_to_trash(str(probe))
    except InternalError as err:
        if "Not authorized to send Apple events" in str(err):
            return f"this session may not drive Finder's trash: {err}"
        raise
    return None


@pytest.fixture
def working_trash(_trash_probe):
    if _trash_probe is not None:
        pytest.skip(_trash_probe)
