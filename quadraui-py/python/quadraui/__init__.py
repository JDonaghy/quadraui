"""Python bindings over quadraui's TUI driver, headless or real.

``QuiApp`` is a cell-grid app: register a ``render`` callback with
``set_render(callback)`` that returns a layout tree of dict-shaped
descriptors (button, text display, list, tree, data table, tab bar,
``progress``/``spinner``/``image``/..., or a ``"row"``/``"column"``
container nesting any number of them), then either read the rendered frame
back headlessly with ``screen()`` / ``screen_contains()``, or call
``run_tui()`` to hand the same descriptors to a real terminal -- raw mode,
alternate screen, live redraw on real keyboard/resize events -- until a
registered handler raises to quit.

Every error ``QuiApp`` raises itself (as opposed to one a registered
Python callback raised, which passes through unchanged) is a
``QuadrauiError`` subclass: ``InvalidDescriptorError``,
``InvalidDimensionsError``, ``InvalidCharError``,
``PanicError``, ``PoisonedError``, ``InternalError``,
``NativeAlreadyRunError``, ``NoDisplayError``, ``NotOnMainThreadError``,
``InvalidAppIdError``, ``InvalidFontRoleError``, ``UnsupportedError``, and
``ReentrantCallError`` (a restricted ``QuiApp`` method -- one with a
matching ``QuiAppActions`` method, e.g. ``show_overlay`` --  called
from inside that same app's own registered handler/tick/render callback;
use the ``actions()`` handle passed to the handler instead).
A descriptor-decode failure (``quadraui_binding_core::DecodeError``) raises
one of ``InvalidDescriptorError``'s own subclasses -- ``MissingFieldError``,
``UnknownVariantError``, ``TypeMismatchError``, ``UnknownKeyError``,
``VersionMismatchError``, or ``DecodeFailedError``, chosen by the decoder's
own variant, each with a ``code`` class attribute and a message naming the
full path into the layout tree the problem was found at.

``QuiApp``'s platform-services methods -- ``check_for_update``/
``download_and_stage``/``apply_on_quit`` (auto-update), ``begin_power_save_block``/
``end_power_save_block`` (the sleep/suspend inhibitor), ``set_login_item``/
``login_item_enabled`` (launch at login), ``set_as_default_protocol_client``/
``is_default_protocol_client``/``remove_as_default_protocol_client`` (OS
protocol registration), ``begin_drag_out`` (OS-level drag-out of this app's
window), and ``add_recent_document``/``clear_recent_documents``/
``set_dock_menu``/``set_jump_list`` (recent docs, the Dock icon menu, and the
Windows jump list) -- each raise ``UnsupportedError`` on a backend with no
implementation (the headless ``TuiBackend`` implements none of them) rather
than silently no-opping. The void-returning ones among them (every one
except ``check_for_update``, ``download_and_stage``,
``begin_power_save_block``, ``login_item_enabled``, and
``is_default_protocol_client``, which each return a value a caller needs
right away) have a matching method on the ``QuiAppActions`` handle
``QuiApp.actions()`` returns, for use from inside a registered handler.

``quadraui.app_path(kind)`` resolves a standard, per-app filesystem location
(``"user_data"``, ``"app_config"``, ``"app_cache"``, ``"logs"``, ``"temp"``,
``"downloads"``, ``"documents"``, ``"home"``) with no live ``QuiApp`` needed;
``quadraui.set_app_identifier(identifier)`` sets the process-global
identifier the app-scoped kinds resolve under.
``quadraui.install_crash_handler(cfg)`` installs a process-global panic hook
that writes a crash record on an uncaught panic, from a ``cfg`` dict whose
keys (``"app_version"``, ``"upload_endpoint"``, ``"metadata"``,
``"log_dir"``) are all optional.
``quadraui.describe_key_binding(binding)`` returns a short, platform-neutral
English verb name (``"Rename"``, ``"Move to Trash"``, ...) for a universal
``wire.KeyBinding`` value, or ``None`` for a ``{"Literal": ...}`` binding,
which has no universal verb name of its own.
``quadraui.icon_for_path(path, size_px)``/``thumbnail_for_path(path, size_px)``
return the OS's own by-type icon / a content preview for a file, as PNG
bytes, or ``None`` if nothing is available. Both are module-level
functions, not ``QuiApp`` methods, and both release the GIL while they
run: on macOS and Linux they shell out to ``qlmanage``/``gio`` and may
touch disk, so call them from a worker thread or ``asyncio``'s executor to
keep that blocking work off the thread driving your UI -- a ``QuiApp``
instance is pinned to the thread that created it (see ``QuiApp.waker()``'s
own doc above), so there is no app-bound way to do this off-thread, which
is why these take no ``QuiApp`` argument at all.

``QuiApp.viewport()``, ``line_height()``, ``char_width()``,
``chrome_line_height()``, ``scales_text_rows()``, ``snap_height(h)``, ``measure_text(text, role)``,
and ``backend_caps()`` expose the headless backend's own layout metrics and
declared capabilities, so an app can size and scroll content against real
measurements instead of a hardcoded guess.

``QuiApp.waker()`` returns a ``QuiAppWaker`` -- unlike ``QuiApp`` itself,
which is pinned to the thread that created it, this handle is safe to pass
to a background thread so it can call ``post(value)``/``wake()`` to deliver
a value back into the app's event stream as a ``{"User": value}`` event
and wake whichever loop currently owns it, without exiting. Its
``post_after(delay_ms, value)``/``wake_after(delay_ms)`` schedule the same
delivery after a delay, from any thread, as a lightweight stand-in for a
timer. ``request_icon(path, size_px)``/``request_thumbnail(path, size_px)``
run the module-level ``icon_for_path``/``thumbnail_for_path`` lookup on a
spawned background thread and deliver the result the same way, as
``{"path": path, "bytes": <PNG bytes or None>}`` -- the way to fetch a file
icon/thumbnail without ever blocking the thread that calls them, which the
synchronous functions can still do for a couple of seconds on some paths.

``QuiApp.arm_wake_notify(callback)``/``disarm_wake_notify()`` register (or
clear) a no-argument callable fired every time any ``QuiAppWaker`` handle
this app has ever handed out delivers a ``post``/``wake``/``post_after``/
``wake_after``/``request_icon``/``request_thumbnail`` -- the low-level hook
``quadraui.asyncio.run(app)`` (an
alias for the ``quadraui.aio`` module -- see its own module doc) arms to
step promptly from a running asyncio loop instead of only on a fixed poll
interval. Most callers reach for ``quadraui.asyncio.run``/
``await app.run_async()`` directly rather than this pair.

``run_native()`` dispatches a ``"WindowClose"`` event to a registered
handler when the window manager's close button (or Alt-F4, or the red
traffic-light button on macOS) asks to close the window, same as any other
event -- and unlike every other event, its default is to let the close
proceed: a handler that returns ``None`` (no explicit ``return``) or
``False`` does not block it, same as having no handler registered at all.
Only an explicit ``return True`` vetoes the close and leaves the window
open, e.g. to show an "unsaved changes?" prompt first. A terminal opened
via ``run_tui()`` has no close button to dispatch this for; quitting there
is entirely up to whatever keystroke a registered handler chooses to raise
on.

``QuiApp.run_shell(width, height, config, ...)`` builds a ``QuiShellApp``
instead: a headless VS Code-style app frame (activity bar + sidebar +
optional bottom-panel tab strip) around Python-registered content and
event handlers, driven by the same ``step``/``run`` discipline as ``QuiApp``
itself. ``config`` is a ``dict`` (``"title"``, ``"panels"``, ``"position"``,
``"bottom_panel"``, ...); sidebar show/hide/resize and bottom-panel tab
switching are handled by the shell chrome itself and reported back via
``set_on_shell_event``/``set_on_bottom_panel_event``.

``QuiApp.theme()``/``set_theme(overrides)`` and ``style()``/``set_style(overrides)``
read and partially override the backend's colour palette and non-colour
geometry tokens; ``overrides`` only needs to name the fields being changed
-- everything else keeps its current value. ``set_nerd_fonts(enabled)``/
``nerd_fonts_enabled()``, ``set_editor_font(family, size_pt)``,
``set_ui_font(font_desc)``, ``register_font_from_memory(bytes)``,
``set_nerd_font_fallback(family)``, ``has_font_family(family)``, and
``set_caret_shape(shape)`` configure fonts and the hardware caret. All of
these take effect immediately and are replayed onto a real backend a later
``run_tui``/``run_native`` call constructs. A handler can react to a
``SystemThemeChanged`` event by recording it and calling ``set_theme``
once ``step``/``run`` returns (not from inside the handler itself -- the
same restriction as mutating any other ``QuiApp`` state mid-callback).

``quadraui.__version__`` reports the installed distribution's version (read
from the wheel's own packaging metadata), the same string that appears in
``pyproject.toml``'s ``[project] version`` at release time.
"""

import sys
from importlib.metadata import PackageNotFoundError
from importlib.metadata import version as _metadata_version

# Loads the compiled extension -- the GTK-enabled build when the system can
# load it, the GTK-free one otherwise -- and registers it as
# `quadraui._quadraui`, so every `from ._quadraui import ...` below (and in
# `aio`) reaches that one module. See `_ext`'s module doc.
from . import _ext
from . import aio as asyncio

# `from . import aio as asyncio` above only binds `quadraui.asyncio` as an
# *attribute* of this package -- `import quadraui; quadraui.asyncio.run(...)`
# resolves through it, but `import quadraui.asyncio` and
# `from quadraui.asyncio import run` both go through the import system's own
# submodule lookup on `__path__` first, which finds no `asyncio.py` there and
# raises `ModuleNotFoundError` before ever consulting this attribute.
# Registering the same module object under its dotted name in `sys.modules`
# makes every import form resolve to the identical `aio` module.
sys.modules[f"{__name__}.asyncio"] = asyncio

from ._quadraui import (
    CodeEditorHandle,
    DecodeFailedError,
    InternalError,
    InvalidAppIdError,
    InvalidCharError,
    InvalidDescriptorError,
    InvalidDimensionsError,
    InvalidFontRoleError,
    MissingFieldError,
    NativeAlreadyRunError,
    NoDisplayError,
    NotOnMainThreadError,
    PanicError,
    PoisonedError,
    QuadrauiError,
    QuiApp,
    QuiAppWaker,
    QuiShellApp,
    ReentrantCallError,
    RenderCtx,
    StaleRenderCtxError,
    TypeMismatchError,
    UnknownKeyError,
    UnknownVariantError,
    UnsupportedError,
    VersionMismatchError,
    app_path,
    chat_apply,
    current_ctx,
    describe_key_binding,
    icon_for_path,
    install_crash_handler,
    markdown_to_styled,
    set_app_identifier,
    thumbnail_for_path,
    workspace_apply,
)

_quadraui = _ext.ext

if _ext.native_unavailable_reason is not None and not hasattr(QuiApp, "run_native"):

    def _run_native_unavailable(
        self: QuiApp,
        title: "str | None" = None,
        app_id: "str | None" = None,
        icon_name: "str | None" = None,
        single_instance: bool = False,
        client_side_titlebar: bool = False,
    ) -> None:
        """Raises ``UnsupportedError`` naming why no native backend loaded."""
        raise UnsupportedError(_ext.native_unavailable_reason)

    _run_native_unavailable.__name__ = "run_native"
    _run_native_unavailable.__qualname__ = "QuiApp.run_native"
    setattr(QuiApp, "run_native", _run_native_unavailable)

try:
    # Reads the version PyPI's own installer metadata recorded for this
    # distribution -- the wheel's `quadraui-<version>.dist-info/`, written
    # from `pyproject.toml`'s `[project] version` at build time -- rather
    # than hardcoding a second copy of the version string here that could
    # drift from the one that actually got published.
    __version__ = _metadata_version("quadraui")
except PackageNotFoundError:
    # `python/quadraui/` imported straight off a source checkout with no
    # `pip install`/`maturin develop` run first (no `dist-info` to read)
    # -- e.g. a doctest runner pointed at this tree directly. Not the
    # normal path; every CI job and every documented install command goes
    # through `maturin develop`/`pip install`, which both write the
    # `dist-info` this `try` is for.
    __version__ = "0+unknown"

__all__ = [
    "asyncio",
    "__version__",
    "QuiApp",
    "QuiAppWaker",
    "QuiShellApp",
    "CodeEditorHandle",
    "QuadrauiError",
    "InvalidDescriptorError",
    "MissingFieldError",
    "UnknownVariantError",
    "TypeMismatchError",
    "UnknownKeyError",
    "VersionMismatchError",
    "DecodeFailedError",
    "InvalidDimensionsError",
    "InvalidCharError",
    "PanicError",
    "PoisonedError",
    "InternalError",
    "NativeAlreadyRunError",
    "NoDisplayError",
    "NotOnMainThreadError",
    "InvalidAppIdError",
    "InvalidFontRoleError",
    "UnsupportedError",
    "ReentrantCallError",
    "RenderCtx",
    "StaleRenderCtxError",
    "current_ctx",
    "app_path",
    "chat_apply",
    "workspace_apply",
    "markdown_to_styled",
    "set_app_identifier",
    "install_crash_handler",
    "describe_key_binding",
    "icon_for_path",
    "thumbnail_for_path",
]
