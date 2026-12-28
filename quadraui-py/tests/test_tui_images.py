"""Black-box coverage for `QuiApp.run_tui()` painting an `image` leaf with
real pixels: the Kitty graphics protocol on a Kitty-capable terminal, the
half-block mosaic on any other truecolor terminal, and `fallback_text`
everywhere else.

Each test runs a tiny standalone script under a pseudo-terminal, the same
way a user's terminal emulator hosts it, and reads back the raw bytes
`run_tui()` writes. Capability is chosen per test exactly the way the live
runner resolves it at startup:

- `QUADRAUI_TUI_GRAPHICS=kitty` forces Kitty graphics on (`off` forces it
  off), and the pty's `TIOCSWINSZ` pixel size supplies the cell pixel size
  Kitty placement needs;
- `COLORTERM=truecolor` (or its absence) picks the colour depth.

Terminal-identifying variables inherited from the developer's own terminal
(`KITTY_WINDOW_ID`, `TERM_PROGRAM`, `TMUX`, ...) are scrubbed so the result
never depends on where pytest itself runs.

Run against a built wheel/extension, e.g.:

    maturin develop
    pytest quadraui-py/tests/test_tui_images.py
"""

import os
import signal
import struct
import subprocess
import sys
import time
import zlib

import pytest

if sys.platform == "win32":
    pytest.skip("needs a POSIX pty", allow_module_level=True)

import fcntl  # noqa: E402
import pty  # noqa: E402
import select  # noqa: E402
import termios  # noqa: E402

if not hasattr(termios, "TIOCSCTTY"):
    pytest.skip("needs termios.TIOCSCTTY to hand the child a controlling pty", allow_module_level=True)

# Start of a Kitty graphics protocol APC (`ESC _ G`).
KITTY_APC = b"\x1b_G"
# U+10EEEE, the Kitty Unicode placeholder the image's cells carry.
KITTY_PLACEHOLDER = "\U0010eeee".encode("utf-8")
# U+2580 UPPER HALF BLOCK, the glyph every half-block mosaic cell carries.
HALF_BLOCK = "▀".encode("utf-8")
FALLBACK = b"[img]"

_SCRUBBED_ENV = (
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "GHOSTTY_RESOURCES_DIR",
    "GHOSTTY_BIN_DIR",
    "WEZTERM_EXECUTABLE",
    "WEZTERM_PANE",
    "KONSOLE_VERSION",
    "VTE_VERSION",
    "WT_SESSION",
    "TMUX",
    "STY",
    "COLORTERM",
    "QUADRAUI_TUI_GRAPHICS",
)


def _solid_png(width, height, rgb):
    """A minimal RGB PNG of one solid colour, built from the stdlib alone."""

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    row = b"\x00" + bytes(rgb) * width
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(row * height))
        + chunk(b"IEND", b"")
    )


_SCRIPT = """\
import sys
from quadraui import QuiApp

png = list(bytes.fromhex(sys.argv[1]))
app = QuiApp(40, 12)
app.set_render(lambda: {
    "image": {
        "id": "photo",
        "source": {"Bytes": png},
        "intrinsic_size": [8, 8],
        "fit": "Fill",
        "fallback_text": "[img]",
    }
})
app.run_tui(mouse=False)
"""


# The startup queries `run_tui()` writes, and the reply a plain VT-style
# terminal (no Kitty keyboard protocol) sends back for each one. Without a
# reply the runner waits out each query's timeout, and crossterm treats an
# unanswered cursor-position request as an error.
_QUERY_REPLIES = (
    (b"\x1b[6n", b"\x1b[1;1R"),
    (b"\x1b[c", b"\x1b[?62;22c"),
)


def _answer_queries(master, output, scanned):
    """Reply to every startup query in `output` that starts at or after
    offset `scanned`, and return the offset the next scan starts from.

    That offset stops short of the buffer's tail by one byte less than the
    longest query, so a query split across two reads is still found whole
    next time, and never past the end of a query already answered.
    """
    hits = []
    last_end = scanned
    for query, reply in _QUERY_REPLIES:
        at = output.find(query, scanned)
        while at >= 0:
            hits.append((at, reply))
            last_end = max(last_end, at + len(query))
            at = output.find(query, at + len(query))
    for _, reply in sorted(hits):
        os.write(master, reply)
    longest = max(len(query) for query, _ in _QUERY_REPLIES)
    return max(last_end, len(output) - (longest - 1))


def _run_tui_under_pty(tmp_path, env_overrides, until, timeout=15.0):
    """Run `_SCRIPT` on a fresh 40x12 pty and return everything it wrote.

    Stops reading as soon as `until(output)` is true, or after `timeout`
    seconds, then kills the child: the app has no quit binding, and the
    first painted frame is all these tests look at.
    """
    script = tmp_path / "show_image.py"
    script.write_text(_SCRIPT)
    png_hex = _solid_png(8, 8, (0, 0, 255)).hex()

    env = {k: v for k, v in os.environ.items() if k not in _SCRUBBED_ENV}
    env.update(env_overrides)

    master, slave = pty.openpty()
    # 40 cols x 12 rows at 8x16 px per cell, so `TIOCGWINSZ` reports a
    # usable cell pixel size without a `CSI 16 t` round trip.
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 12, 40, 320, 192))
    proc = subprocess.Popen(
        [sys.executable, str(script), png_hex],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        env=env,
        start_new_session=True,
        # Make the pty the child's controlling terminal, so crossterm's
        # `/dev/tty` fallback reaches it rather than nothing.
        preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0),
    )
    os.close(slave)

    output = b""
    scanned = 0
    deadline = time.monotonic() + timeout
    try:
        while time.monotonic() < deadline and not until(output):
            ready, _, _ = select.select([master], [], [], 0.1)
            if not ready:
                if proc.poll() is not None:
                    break
                continue
            try:
                chunk = os.read(master, 65536)
            except OSError:
                break
            if not chunk:
                break
            output += chunk
            scanned = _answer_queries(master, output, scanned)
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGKILL)
        # A killed child's exit closes its pty slave, and on macOS that close
        # blocks until the output still queued on the slave has been read off
        # the master. Keep draining until the child is gone, so a large
        # unread frame (a Kitty graphics payload) cannot hang the wait.
        reap_deadline = time.monotonic() + 10
        while proc.poll() is None and time.monotonic() < reap_deadline:
            ready, _, _ = select.select([master], [], [], 0.1)
            if ready:
                try:
                    if not os.read(master, 65536):
                        break
                except OSError:
                    break
        proc.wait(timeout=10)
        os.close(master)
    return output


def test_kitty_capable_terminal_paints_kitty_graphics_not_fallback_text(tmp_path):
    output = _run_tui_under_pty(
        tmp_path,
        {
            "TERM": "xterm-kitty",
            "COLORTERM": "truecolor",
            "QUADRAUI_TUI_GRAPHICS": "kitty",
        },
        until=lambda out: KITTY_APC in out and KITTY_PLACEHOLDER in out,
    )
    assert KITTY_APC in output, f"no Kitty graphics APC in run_tui output: {output!r}"
    assert KITTY_PLACEHOLDER in output, f"no Unicode placeholder cells in run_tui output: {output!r}"
    assert FALLBACK not in output, output


def test_truecolor_terminal_without_kitty_paints_half_block_mosaic(tmp_path):
    output = _run_tui_under_pty(
        tmp_path,
        {
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "QUADRAUI_TUI_GRAPHICS": "off",
        },
        until=lambda out: HALF_BLOCK in out,
    )
    assert HALF_BLOCK in output, f"no half-block mosaic cells in run_tui output: {output!r}"
    # The mosaic carries the PNG's own colour as a 24-bit SGR.
    assert b"38;2;0;0;255" in output or b"48;2;0;0;255" in output, output
    assert KITTY_APC not in output, output
    assert FALLBACK not in output, output


def test_terminal_without_truecolor_paints_fallback_text(tmp_path):
    output = _run_tui_under_pty(
        tmp_path,
        {
            "TERM": "xterm-256color",
            "QUADRAUI_TUI_GRAPHICS": "off",
        },
        until=lambda out: FALLBACK in out,
    )
    assert FALLBACK in output, f"fallback text never painted: {output!r}"
    assert HALF_BLOCK not in output, output
    assert KITTY_APC not in output, output
