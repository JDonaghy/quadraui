//! PyO3 bindings over `quadraui`'s headless TUI driver, plus the real
//! terminal and native-window runners that take it over.
//!
//! The language-neutral hit testing, semantic event synthesis, text-input/
//! focus/drag controllers, retained descriptor model, render -> frame
//! assembly, and descriptor wire decode (layout trees, render frames,
//! additive-primitive descriptors, `run_shell`'s `ShellConfig`) this
//! binding drives all live in `quadraui_binding_core` (see that crate's
//! module doc) — this file is the PyO3 leaf around it: `depythonize` a
//! Python `dict` into a `pythonize::Depythonizer`, hand that to the core
//! decoder, and map its `DecodeError` to `InvalidDescriptorError`, plus
//! [`PyAppLogic`]'s callback bridge and the `QuiApp` surface below.
//!
//! [`QuiApp`] wraps a `quadraui::tui::testing::TuiDriver` running an
//! in-crate [`AppLogic`] whose only way to show a descriptor is the
//! `render` callback (`QuiApp(..., render=...)` or `set_render`) — see
//! below.
//!
//! `push_event`/`push_key_event` queue a [`UiEvent`] (decoded from a Python
//! dict, or synthesized from a key code); `step`/`run` drain that queue
//! through [`PyAppLogic::handle`], releasing the GIL for the run loop itself
//! and re-acquiring it only for the duration of each registered Python
//! callback (`set_handler`/`set_tick_handler`/`set_render`). An exception
//! raised inside a callback is captured and re-raised out of `step`/`run`
//! rather than lost. A callback can also request exit without raising, by
//! returning `False` (see [`reaction_from_return`]) — useful for a handler
//! that wants to stop the loop as part of its normal control flow rather
//! than via an exception.
//!
//! A registered event handler runs while the run loop holds the one
//! mutable borrow of this app's [`PyAppLogic`] for the whole step, so it
//! cannot call back into `QuiApp` on the same instance — PyO3's runtime
//! borrow guard rejects that second borrow. The `render` callback
//! (`QuiApp(..., render=...)` or `set_render`) is the way around that: it
//! takes no arguments and returns a `dict` mapping slot names (`"button"`,
//! `"text_display"`, `"list"`, `"tree"`, `"data_table"`, `"tab_bar"`) to a
//! descriptor `dict` (or `None`/omitted to draw nothing in that slot this
//! frame). [`PyAppLogic::render`] calls it once per frame — the same frame
//! the runner already repaints after every dispatched event or tick — so an
//! app keeps its live state in a plain Python object the event handler
//! mutates directly and the render callback reads back out, instead of
//! mutating `QuiApp` itself. The render callback must not call back into
//! `QuiApp` either; like the event handler, it only returns data.
//!
//! Every error this binding can raise itself (as opposed to one a
//! registered Python callback raised, which passes through unchanged) is a
//! [`QuadrauiError`] subclass — see the `errors` section below. A Rust
//! panic reaching a driver call is caught at the [`QuiApp::guarded`]
//! boundary, raised as [`PanicError`] instead of unwinding into Python, and
//! poisons the handle so every later call raises [`PoisonedError`] rather
//! than touching a driver that may have panicked mid-mutation.
//!
//! When built with the `gtk`, `macos`, or `win` feature, [`QuiApp::run_native`]
//! opens a real OS window instead of driving the headless driver: it moves
//! this app's whole [`PyAppLogic`] (wrapped in [`NativeAppLogic`]) into a
//! `quadraui::gtk::GtkRunner`, `quadraui::macos::MacRunner`, or
//! `quadraui::win::WinRunner` respectively (`gtk` wins over `macos`, and
//! both win over `win`, when more than one is enabled on the same build —
//! only one is ever enabled for real, since each targets a different OS),
//! pumped from a loop that also releases the GIL for the duration of each
//! wait and re-acquires it per callback, the same discipline `run` uses for
//! the headless loop. `GtkRunner` calls `activate` directly instead of
//! parsing the host process's own argv — the right entry point for an
//! embedded interpreter, which has no `gio::Application`-shaped argv of its
//! own to hand over. `MacRunner` requires its caller to already be on the
//! main thread (a `MainThreadMarker` check `run_native` makes itself,
//! raising [`NotOnMainThreadError`] rather than letting the AppKit call
//! beneath it panic off-thread). `WinRunner::new_with`/`pump` need no
//! equivalent preflight — Win32 has no display/main-thread precondition
//! this binding has to check up front — but both are `unsafe`, with a
//! single-thread construct-and-step contract `run_native`'s pump loop
//! satisfies simply by doing both inside the same `py.detach` closure.
//!
//! [`QuiApp::run_tui`] is `run_native`'s terminal counterpart: it moves this
//! app's whole [`PyAppLogic`] into a real `quadraui::tui::TuiRunner`, which
//! takes over the controlling terminal (raw mode, alternate screen, real
//! crossterm keyboard/resize events) and restores it on exit — no new Cargo
//! feature gates it, because the `quadraui` dependency's `tui` feature
//! (which already compiles in both `testing::TuiDriver` and the real
//! `TuiRunner`) is unconditionally on for this whole crate; the headless
//! driver `QuiApp` otherwise wraps needs it too.
//!
//! [`QuiApp::waker`] returns a [`QuiAppWaker`] — unlike `QuiApp` itself
//! (`unsendable`, pinned to its creating thread), this handle is safe to
//! hand to a background thread (a worker thread, an asyncio loop running
//! elsewhere, a subprocess-watcher thread, a timer), which calls its
//! `post`/`wake` methods to deliver a value back into the app's event
//! stream as a `{"User": value}` event and wake whichever loop currently
//! owns it, without exiting — see that type's doc for the per-call-path
//! coverage (`step`/`run`, and `run_tui` for its own duration).
//!
//! [`QuiApp::actions`] returns a [`QuiAppActions`] — the handler-side
//! escape hatch for the overlay/OS-call/window-control methods this
//! module doc's "cannot call back into `QuiApp`" note above otherwise
//! rules out from inside a handler: `show_overlay`, `dismiss_overlay`,
//! `send_notification`,
//! `open_path`, `reveal_in_file_manager`, `move_to_trash`,
//! `restore_from_trash`, `set_title`, `set_document_edited`,
//! `set_represented_filename`, `set_tray_icon`, `set_tray_tooltip`,
//! `set_tray_menu`, `set_cursor`, `set_theme`. Each method on it decodes and
//! queues the same
//! action its `QuiApp` namesake would apply immediately;
//! [`PyAppLogic::handle`]/[`PyAppLogic::tick`] drain that queue via
//! [`flush_deferred_actions`] right after the dispatch that queued it
//! finishes, applying each action as a direct Rust call instead of a
//! second PyO3 borrow of `QuiApp` itself, against whichever live
//! [`Backend`] that `handle`/`tick` call was itself given — the headless
//! driver for `step`/`run`, the live terminal for `run_tui`, and the live
//! window for `run_native` (`gtk`/`macos`/`win`) alike, since all four
//! paths call through the same [`AppLogic`] trait methods.
// Needed for `CapturedWaker`'s `Cell` on the `macos`/`win` features (see
// that type alias's own doc), and for the `exit_requested: Rc<Cell<bool>>`
// `run_native`'s real `target_os = "macos"` arm and its `#[cfg(test)]`
// coverage for the downgrade `NativeExitPolicy` (aliased below as
// `NativeAppLogic`) performs on that feature. Used unconditionally
// whenever this feature gate is active, including the non-native-`target_os`
// typecheck arms, since `CapturedWaker` itself is defined and referenced at
// that same gate.
mod code_editor;

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
#[cfg(test)]
use pyo3::types::PyTuple;
use pyo3::types::{PyDict, PyList};

use quadraui::shell::ShellRequest;
use quadraui::shell_adapter::{shell_app_logic, ShellHost};
use quadraui::tui::testing::{driver_with_shell, TuiDriver};
use quadraui::tui::{RunConfig, StepOutcome, TuiBackend, TuiRunner};
#[cfg(test)]
use quadraui::AcceleratorScope;
use quadraui::DrawsPrimitives;
#[cfg(test)]
use quadraui::Key;
use quadraui::KeyBinding;
#[cfg(test)]
use quadraui::Modifiers;
#[cfg(test)]
use quadraui::MouseButton;
#[cfg(test)]
use quadraui::NamedKey;
#[cfg(test)]
use quadraui::Point;
use quadraui::{
    A11yChild, A11yInfo, Accelerator, AcceleratorId, AppLogic, Backend, BackendCaps,
    BottomPanelEvent, ContextMenu, ContextMenuItem, FileDialogOptions, GlobalShortcutId,
    ImageSource, LayoutCtx, Notification, PointerShape, Reaction, Rect, RgbaImage, ServiceResult,
    ShellApp, ShellConfig, ShellContext, ShellEvent, ShellLayout, Theme, UiEvent, UserPayload,
    WidgetId,
};
use quadraui::{CanvasRegion, DrawOp};

// The language-neutral `event -> hit -> semantic -> render` engine this
// binding is a thin PyO3 leaf over -- see
// `quadraui-binding-core/src/lib.rs`'s module doc. Imported under their
// bare names (rather than a `qbc::` path prefix) so this file's own call
// sites, most of which predate the crate split, need no further change.
use quadraui_binding_core::decode_style_overrides;
use quadraui_binding_core::drag::DragGestureWireEvent;
use quadraui_binding_core::hit::drag_roles_by_widget_id;
use quadraui_binding_core::validate_style_set_name;
#[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
use quadraui_binding_core::NativeExitPolicy;
use quadraui_binding_core::{
    add_recent_document, begin_drag_out, begin_power_save_block, callback_reaction, caret_shape,
    clear_recent_documents, click_down_up_events, color_depth_name, draw_bands,
    end_power_save_block, finish_tree_frame, font_role, guarded as core_guarded,
    is_default_protocol_client, key_pressed_event, login_item_enabled, menu_for_surface,
    merge_overrides, paint_tree_region, pointer_shape, record_pending_error,
    remove_as_default_protocol_client, render_overlays, resolve_app_path,
    set_as_default_protocol_client, set_dock_menu, set_jump_list, set_login_item, step_driver,
    take_pending_error as core_take_pending_error, text_display_from_lines, theme_color_value,
    update_apply_on_quit, update_check_for_update, update_download_and_stage,
    widget_state_snapshot, window_close_reaction, with_tray, with_window, BindingHost, DecodeError,
    ErasedShellDriver, EventSink, GuardedFailure, HitDetail, InteractionEngine, LayoutLeaf,
    LayoutNode, LeafDescriptor, OverrideError, RenderOutput, ServiceError, ShellRequests,
    StyleContext, UpdateInfoWire, WindowCloseHandling,
};
use quadraui_binding_core::{
    apply_deferred_action, apply_pending_layout_dialog_content, decode_overlay, DeferredAction,
    DeferredError,
};
use quadraui_binding_core::{
    ScriptWidget, ScriptedA11y, ScriptedConstraints, ScriptedInputEvent, ScriptedPaint,
    ScriptedPrimitive, ScriptedProps, ScriptedSize, ScriptedState,
};

/// A [`Backend::waker`] closure, shared (and swapped, by `QuiApp::run_tui`
/// and `QuiApp::run_native`) between a [`QuiApp`] and every [`QuiAppWaker`]
/// handed out by [`QuiApp::waker`]. Factored into a named alias rather than
/// spelled out inline on both of those — `clippy::type_complexity` rejects
/// the bare nested `Arc<Mutex<Arc<dyn Fn(...) + Send + Sync>>>` spelling
/// under `-D warnings`.
type SharedWaker = Arc<Mutex<Arc<dyn Fn(UserPayload) + Send + Sync>>>;

/// The no-argument Python callable [`QuiApp::arm_wake_notify`] registers,
/// shared with every [`QuiAppWaker`] handle [`QuiApp::waker`] has ever
/// returned — [`fire_wake_notify`] calls it (re-acquiring the GIL via
/// `Python::attach`) every time a `post`/`wake`/`post_after`/`wake_after`
/// call delivers, from whatever thread that happened on, so arming it once
/// covers every handle regardless of which one a background thread calls
/// through. `None` until `arm_wake_notify` is called, and again after
/// `disarm_wake_notify`. `quadraui-py/python/quadraui/aio.py`'s `run` arms
/// this once per run to step promptly instead of only on its own fallback
/// poll interval — the pyo3 analog of `quadraui-node`'s `WakeNotify`
/// (`ThreadsafeFunction` there, a plain `Py<PyAny>` re-acquiring the GIL
/// here, since pyo3 has no `ThreadsafeFunction` equivalent).
type WakeNotify = Arc<Mutex<Option<Py<PyAny>>>>;

/// A single [`Backend::waker`] closure, captured once by
/// [`PyAppLogic::setup`] and read back exactly once by [`QuiApp::run_native`]'s
/// `macos`/`win` arms, which — unlike `gtk`'s own `GtkRunner::waker()` — expose
/// no post-construction accessor to reach a live `MacRunner`/`WinRunner`'s
/// backend once its `AppLogic` has moved in. `Cell` rather than
/// [`SharedWaker`]'s `Mutex`: this never needs to be `Sync`, since it is only
/// ever written (inside `setup`, on the same thread constructing the runner)
/// and taken (right after that same constructor call returns) from plain,
/// single-threaded Rust code, never from a background thread the way a live
/// `QuiAppWaker` clone is.
#[cfg(any(feature = "macos", feature = "win"))]
type CapturedWaker = Rc<Cell<Option<Arc<dyn Fn(UserPayload) + Send + Sync>>>>;

/// Restores a [`SharedWaker`] cell to its previous value when dropped —
/// used by [`QuiApp::run_tui`]/[`QuiApp::run_native`] around their
/// `current_waker` swap so the restore runs whether the pump loop returns
/// normally *or* panics and unwinds through this scope. Without it, a panic
/// there would poison the app (via [`QuiApp::guarded`]'s `catch_unwind`) but
/// leave `current_waker` pointing at this dropped runner's backend; most
/// `QuiApp` methods then immediately raise `PoisonedError` and never touch
/// it again, but [`QuiApp::waker`] bypasses `guarded` by design (see its
/// own poisoned check) and would otherwise still hand out a handle whose
/// `post`/`wake` silently post into a queue nothing drains anymore.
struct RestoreWakerOnDrop<'a> {
    current_waker: &'a SharedWaker,
    previous: Option<Arc<dyn Fn(UserPayload) + Send + Sync>>,
}

impl Drop for RestoreWakerOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            *self.current_waker.lock().unwrap_or_else(|e| e.into_inner()) = previous;
        }
    }
}

create_exception!(
    _quadraui,
    QuadrauiError,
    PyException,
    "Base class for every exception this binding raises itself. Mirrors \
    the `QUI_ERR_*` taxonomy `quadraui-ffi` exposes at its C boundary -- a \
    specific subclass corresponds to one `QUI_ERR_*` code."
);

create_exception!(
    _quadraui,
    InvalidDescriptorError,
    QuadrauiError,
    "A descriptor dict passed to `push_event` or a render callback did \
    not decode into the shape it was expected to have (mirrors \
    `QUI_ERR_INVALID_JSON`). [`decode_error_to_py`] raises one of the \
    subclasses below for every `quadraui_binding_core::DecodeError` \
    variant, chosen by matching the enum, never by parsing this \
    exception's own message; this base class itself is only ever raised \
    directly by the dozens of other `InvalidDescriptorError::new_err(...)` \
    call sites in this module that have no `DecodeError` behind them at \
    all."
);

create_exception!(
    _quadraui,
    MissingFieldError,
    InvalidDescriptorError,
    "A descriptor dict was missing a field this decoder requires (mirrors \
    `quadraui_binding_core::DecodeError::MissingField`). Its `code` class \
    attribute is `\"missing_field\"`."
);

create_exception!(
    _quadraui,
    UnknownVariantError,
    InvalidDescriptorError,
    "A field held a value outside the specific set this decoder accepts \
    (mirrors `quadraui_binding_core::DecodeError::UnknownVariant`). Its \
    `code` class attribute is `\"unknown_variant\"`."
);

create_exception!(
    _quadraui,
    TypeMismatchError,
    InvalidDescriptorError,
    "A field held a value of the wrong JSON shape (mirrors \
    `quadraui_binding_core::DecodeError::TypeMismatch`). Its `code` class \
    attribute is `\"type_mismatch\"`."
);

create_exception!(
    _quadraui,
    UnknownKeyError,
    InvalidDescriptorError,
    "A dict carried a key this decoder does not recognize there (mirrors \
    `quadraui_binding_core::DecodeError::UnknownKey`). Its `code` class \
    attribute is `\"unknown_key\"`."
);

create_exception!(
    _quadraui,
    VersionMismatchError,
    InvalidDescriptorError,
    "A render callback's `\"wire_version\"` is newer than this host \
    understands (mirrors `quadraui_binding_core::DecodeError::VersionMismatch`). \
    Its `code` class attribute is `\"version_mismatch\"`."
);

create_exception!(
    _quadraui,
    DecodeFailedError,
    InvalidDescriptorError,
    "A descriptor decode failed in a way none of the more specific \
    subclasses above names -- a lower-level `serde`/`serde_json` \
    deserialize error handed back verbatim, or a bespoke cross-field \
    validation this crate performs itself (a duplicate leaf id, an \
    out-of-range \"ratio\") -- mirrors \
    `quadraui_binding_core::DecodeError::Borrow`. Its `code` class \
    attribute is `\"decode_failed\"`."
);

create_exception!(
    _quadraui,
    InvalidDimensionsError,
    QuadrauiError,
    "A `width`/`height` argument to `QuiApp` or `resize` was zero \
    (mirrors `QUI_ERR_INVALID_DIMENSIONS`)."
);

create_exception!(
    _quadraui,
    InvalidCharError,
    QuadrauiError,
    "`push_key_event` was given a code point that is not a Unicode scalar \
    value (mirrors `QUI_ERR_INVALID_CHAR`)."
);

create_exception!(
    _quadraui,
    PanicError,
    QuadrauiError,
    "A Rust panic was caught at the binding boundary; the `QuiApp` it \
    happened on is now poisoned (mirrors `QUI_ERR_PANIC`)."
);

create_exception!(
    _quadraui,
    PoisonedError,
    QuadrauiError,
    "A `QuiApp` is unusable because an earlier call on it panicked and \
    was caught (mirrors `QUI_ERR_POISONED`)."
);

create_exception!(
    _quadraui,
    InternalError,
    QuadrauiError,
    "A failure internal to this binding rather than caused by a caller's \
    input, e.g. being unable to convert an event back into a Python value \
    (mirrors `QUI_ERR_INTERNAL`)."
);

create_exception!(
    _quadraui,
    NativeAlreadyRunError,
    QuadrauiError,
    "`run_native` was called a second time on a `QuiApp` that already ran \
    it once. The first call moves this app's handlers and descriptors into \
    the native window it opens; once that window closes, this `QuiApp` has \
    nothing left to show, so a second call raises instead of silently \
    opening an empty window with no handlers."
);

create_exception!(
    _quadraui,
    NoDisplayError,
    QuadrauiError,
    "On the `gtk` feature, `run_native` was called with no display \
    reachable (no `DISPLAY`/`WAYLAND_DISPLAY`). Raised instead of letting \
    GTK's own init path fail in a way this binding can't catch. macOS has \
    no equivalent preflight — see `NotOnMainThreadError` for the one \
    precondition that feature does check up front."
);

create_exception!(
    _quadraui,
    NotOnMainThreadError,
    QuadrauiError,
    "On the `macos` feature, `run_native` was called from a thread other \
    than the one the interpreter started on. AppKit only opens windows on \
    the main thread; `MacRunner::new_with` enforces this with an \
    `expect()` that panics instead of degrading gracefully, so this \
    binding checks `objc2::MainThreadMarker::new()` itself first and \
    raises this instead of letting that panic cross the PyO3 boundary."
);

create_exception!(
    _quadraui,
    InvalidAppIdError,
    QuadrauiError,
    "`run_native`'s `app_id` argument is not a syntactically valid \
    `GApplication` id (see `quadraui::gtk::app_id_is_valid`). Raised \
    instead of letting GLib's own `g_application_id_is_valid` assertion \
    trip an uncatchable `GLib-GIO-CRITICAL` once the id reaches \
    `Application::builder()`."
);

create_exception!(
    _quadraui,
    InvalidFontRoleError,
    QuadrauiError,
    "`measure_text`'s `role` argument was neither \"chrome\" nor \
    \"editor\" -- the only two `FontRole` variants a caller can name."
);

create_exception!(
    _quadraui,
    StaleRenderCtxError,
    QuadrauiError,
    "A `RenderCtx`'s `measure_text`/`line_height`/`char_width` was called \
    after the `render`/`view` call that constructed it has already \
    returned -- a `RenderCtx` is only valid for the duration of that one \
    call (it proxies the live backend painting that frame), so a script \
    that stashes it in a module global and calls it later gets this \
    instead of a stale measurement."
);

create_exception!(
    _quadraui,
    UnsupportedError,
    QuadrauiError,
    "A platform-services call (auto-update, the power-save blocker, launch- \
    at-login, protocol registration, drag-out, recent documents/dock menu/ \
    jump list, ...) has no implementation on this app's current backend -- \
    `quadraui_binding_core::services::ServiceError::Unsupported` (mirrors \
    `QUI_ERR_UNSUPPORTED`). Raised instead of silently no-opping or \
    panicking, so a caller can tell \"this backend doesn't do that\" apart \
    from a genuine failure (`InternalError`) or a bad argument \
    (`InvalidDescriptorError`)."
);

create_exception!(
    _quadraui,
    ReentrantCallError,
    QuadrauiError,
    "A `QuiApp` method restricted to top-level script code (one with a \
    matching `QuiAppActions` method -- `show_overlay`, `set_title`, \
    ...) was called re-entrantly, from inside that same app's own \
    registered event/tick/render callback. PyO3 refuses the second \
    mutable borrow this requires with a generic `RuntimeError: Already \
    borrowed`, raised while extracting the method's own `self` argument -- \
    before any of this crate's code, including the guard that raises this \
    exception, ever runs. Every one of those restricted methods takes \
    `slf: Py<Self>` plus an explicit `py: Python<'_>` instead of the usual \
    `&mut self` so it can attempt that borrow itself, via \
    [`guard_against_reentrant_call`], and raise this instead on failure. \
    The napi-rs analog lives in `quadraui-node`'s own \
    `toQuadrauiError`/`wrapNativeErrors` (see that package's `js/index.ts`), \
    which translates the matching generic napi-rs rejection the same way."
);

/// The [`AppLogic`] a [`QuiApp`] drives: a thin PyO3 leaf around
/// [`BindingHost`] (its per-kind widget map and the backend-settings replay
/// store — see that type's own doc) plus the Python-specific callback
/// fields below. `render_callback`, when registered, overrides
/// [`BindingHost`]'s static widgets for every render —
/// each frame asks it for a fresh set of descriptors instead.
#[derive(Default)]
struct PyAppLogic {
    /// The host-side slot/replay state this binding is a thin PyO3 leaf
    /// over — see [`BindingHost`]'s own doc.
    host: BindingHost,
    /// Registered via `QuiApp::set_handler` / the `on_event` constructor
    /// argument; called with the pythonized event payload for every
    /// dispatched `UiEvent`.
    handler: Option<Py<PyAny>>,
    /// Registered via `QuiApp::set_tick_handler`; called with no arguments
    /// whenever the runner advances with no event queued.
    on_tick: Option<Py<PyAny>>,
    /// Registered via `QuiApp::set_render` / the `render` constructor
    /// argument; called with no arguments once per frame and expected to
    /// return a `dict` mapping slot names to a descriptor `dict` (or
    /// `None`/omitted to draw nothing in that slot). This is the only way an
    /// app's displayed state can change after the runner has taken over the
    /// event loop, since the event handler that mutates that state cannot
    /// itself re-borrow this `QuiApp`.
    render_callback: Option<Py<PyAny>>,
    /// Shell chrome only: called with no arguments for the sidebar panel's
    /// layout tree, painted into the sidebar body.
    sidebar_callback: Option<Py<PyAny>>,
    /// Shell chrome only: called with no arguments for the active
    /// bottom-panel tab's layout tree, painted under the tab strip.
    bottom_panel_callback: Option<Py<PyAny>>,
    /// Shell chrome only: called with no arguments for the title bar's
    /// layout tree.
    title_bar_callback: Option<Py<PyAny>>,
    /// Shell chrome only: called with no arguments for the status bar's
    /// layout tree.
    status_bar_callback: Option<Py<PyAny>>,
    /// Shell changes the app asked for, applied by the shell after the next
    /// event or tick; shared with the [`QuiShellControl`] handle.
    shell_requests: Rc<RefCell<ShellRequests>>,
    /// Shell chrome only: receives each pythonized `ShellEvent`.
    on_shell_event: Option<Py<PyAny>>,
    /// Shell chrome only: receives each pythonized `BottomPanelEvent`.
    on_bottom_panel_event: Option<Py<PyAny>>,
    /// Set by `handle`/`tick` when the Python callback they invoke raises.
    /// `step_once` takes this and re-raises it out of `step`/`run` instead
    /// of letting it vanish at the `AppLogic` boundary.
    ///
    /// `Rc<RefCell<_>>` rather than a bare `Option<PyErr>` so `run_native`
    /// can keep reading it after handing this whole `PyAppLogic` by value
    /// to `quadraui::gtk::run_with` — it clones the `Rc` first, and that
    /// clone keeps observing writes `handle`/`tick` make to the moved
    /// original for as long as the native loop runs.
    pending_error: Rc<RefCell<Option<PyErr>>>,
    /// The language-neutral `event -> hit -> semantic` orchestration engine
    /// (hit map, divider/scrollbar drag state, text-input cursor cache,
    /// menu-bar/context-menu controllers) this binding is a thin PyO3 leaf
    /// over — see `quadraui_binding_core::engine`'s module doc.
    /// [`AppLogic::render`] feeds it this frame's painted hits via
    /// [`InteractionEngine::set_hits`]; [`handle`] forwards to
    /// [`InteractionEngine::handle`] with a [`PyEventSink`] that bridges
    /// back into the registered Python handler.
    engine: InteractionEngine,
    /// Actions a [`QuiAppActions`] method queued (typically called from
    /// inside the registered event handler, mid-dispatch) and not yet
    /// applied. Drained by [`flush_deferred_actions`] right after the
    /// dispatch that queued them finishes — see that function's doc for why
    /// a queued action must be applied as a direct Rust call rather than
    /// through another `QuiApp` method call.
    deferred_actions: Rc<RefCell<VecDeque<DeferredAction>>>,
    /// Paths queued by [`QuiAppActions::choose_handler`], drained by
    /// [`flush_choose_handler_requests`] right after [`flush_deferred_actions`].
    /// Kept separate from [`Self::deferred_actions`] rather than becoming
    /// another [`DeferredAction`] variant: resolving a queued path needs
    /// [`Self::handler`] to deliver the result, and `apply_deferred_action`
    /// is backend-generic with no binding-specific callback to reach.
    choose_handler_queue: Rc<RefCell<VecDeque<PathBuf>>>,
    /// File/folder pickers queued by [`QuiAppActions::show_folder_dialog`]/
    /// [`QuiAppActions::show_file_open_dialog`]/
    /// [`QuiAppActions::show_file_save_dialog`], drained by
    /// [`flush_dialog_requests`]. Separate from [`Self::deferred_actions`]
    /// for the same reason as [`Self::choose_handler_queue`]: each request
    /// carries a Python `on_result` callback to hand the picked path to.
    dialog_queue: Rc<RefCell<VecDeque<DialogRequest>>>,
    /// Set by `QuiApp::close` / `QuiAppActions::close` — read by
    /// [`AppLogic::handle`]/[`AppLogic::tick`] after each dispatch and
    /// merged into a [`Reaction::Exit`] the same way a handler explicitly
    /// returning an exit value already works (see `run_native`'s own doc
    /// for "a `Reaction::Exit` returned for any event other than
    /// `WindowClose`"). Shared, not drained like [`Self::deferred_actions`]:
    /// once requested, every subsequent dispatch keeps seeing it set,
    /// which is harmless since [`Reaction::merge`] with `Exit` is
    /// idempotent and the runner tears the app down on the very next
    /// `Reaction::Exit` it sees.
    pending_exit: Rc<Cell<bool>>,
    /// Captured by [`AppLogic::setup`] off the live `backend` every runner
    /// hands it exactly once, synchronously, before returning
    /// (`TuiRunner::new`/`GtkRunner::new_with`/`MacRunner::new_with`/
    /// `WinRunner::new_with` all call `app.setup(&mut backend)` before this
    /// whole `PyAppLogic` moves anywhere else). `TuiRunner`/`GtkRunner`
    /// expose their own post-construction `.backend().waker()`/`.waker()`
    /// accessor `run_tui`/`run_native`'s `gtk` arm reads instead and never
    /// touch this field; `MacRunner`/`WinRunner` expose no such accessor
    /// once the `AppLogic` has moved in, so this is the only window in
    /// which anything outside the runner can still get at that session's
    /// waker — `run_native`'s `macos`/`win` arms clone this `Rc` before
    /// `MacRunner::new_with`/`WinRunner::new_with` moves the rest of this
    /// struct, then `take()` it right after that call returns.
    #[cfg(any(feature = "macos", feature = "win"))]
    captured_waker: CapturedWaker,
}

impl PyAppLogic {
    /// Drives [`Self::host`]'s hover-tooltip tracker for this dispatch —
    /// [`BindingHost::drive_hover_tooltip`] fed [`BindingHost::now_ms`]'s
    /// own real wall clock, or a test-pinned value once `QuiApp.set_test_clock_ms`
    /// has set [`BindingHost::test_clock_ms`] (see that field's own doc) —
    /// and [`Self::host`]'s own `style.tooltip_delay_ms`/`tooltip_auto_dismiss_ms`
    /// (or the behaviour-preserving defaults when no style has been set).
    /// Called from both [`AppLogic::handle`] (so a hover change is noticed
    /// the same frame) and [`AppLogic::tick`] (so the delay still elapses
    /// with the pointer held still and no further event arriving).
    ///
    /// `backend` is forwarded to [`BindingHost::drive_hover_tooltip`] so
    /// its own pending/auto-dismiss wake reaches `backend.request_frame_in`
    /// directly, surviving even when this call's returned [`Reaction`]
    /// gets merged away by a same-frame `Reaction::Redraw` from `handle`'s
    /// own dispatch.
    fn drive_hover_tooltip(&mut self, backend: &mut dyn Backend) -> Reaction {
        let now_ms = self.host.now_ms();
        let style = self.host.style.unwrap_or_default();
        self.host.drive_hover_tooltip(
            &mut self.engine,
            backend,
            now_ms,
            style.tooltip_delay_ms,
            style.tooltip_auto_dismiss_ms,
        )
    }

    /// [`Reaction::Exit`] once `QuiApp::close`/`QuiAppActions::close` has
    /// set [`Self::pending_exit`], else [`Reaction::Continue`] — merged
    /// onto every [`AppLogic::handle`]/[`AppLogic::tick`] return so a
    /// close requested from deep inside application code (not the literal
    /// value the top-level handler/tick callback returns) still ends the
    /// run loop on this same dispatch, the same way a handler explicitly
    /// returning an exit value already does.
    fn pending_exit_reaction(&self) -> Reaction {
        if self.pending_exit.get() {
            Reaction::Exit
        } else {
            Reaction::Continue
        }
    }
}

/// Rects, under shell chrome, that get their own node tree besides the main
/// content.
#[derive(Default)]
struct ExtraRegions {
    sidebar: Option<Rect>,
    bottom_panel: Option<Rect>,
    title_bar: Option<Rect>,
    status_bar: Option<Rect>,
}

impl PyAppLogic {
    fn render_in(&self, backend: &mut dyn Backend, area: Rect, extras: &ExtraRegions) {
        let mut hits = Vec::new();
        let Some(callback) = self.render_callback.as_ref() else {
            self.engine
                .paint_with_widget_state(|| draw_bands(backend, &self.host.widgets, &mut hits));
            // No render callback: nothing painted through `paint_layout`
            // this frame, so there is no layout-tree leaf tooltip to
            // resolve -- clears out anything a previously registered
            // callback's tree may have left behind.
            self.host.set_leaf_tooltips(HashMap::new());
            render_overlays(&self.engine, backend, hits);
            return;
        };
        // The theme every `"class"` key in this frame's tree resolves its
        // built-in sets against -- read once, before the callback runs, so
        // every node in the tree resolves against the same palette.
        let theme = backend.theme();
        let styles = StyleContext::new(&self.host.style_sets, &theme);
        // Installs a fresh `RenderCtx` over `backend` for the span of the
        // callback call below, so `quadraui.current_ctx()` (and the
        // `App` wrapper's `view(ctx)`) can reach real text measurement and
        // the live theme/style/surface facts -- see the `RenderCtx` module
        // section's own doc. `&mut *backend` reborrows rather than moves:
        // `backend` is still needed by `draw_bands`/`paint_layout` below,
        // once this scope -- and the callback it wraps -- has returned.
        // Construction failure (Python allocation failure, in practice)
        // degrades to no ctx for this frame rather than skipping the
        // render outright.
        let ctx_scope = Python::attach(|py| RenderCtxScope::enter(py, &mut *backend))
            .map_err(|err| record_error(&self.pending_error, err))
            .ok();
        let render_result = render_output_from_callback(
            callback,
            &self.pending_error,
            styles,
            &self.host.wire_diagnostics,
        );
        // Dropped before `backend` is touched again below -- see
        // `RenderCtxScope`'s own doc for why this must happen before, not
        // after, `draw_bands`/`paint_layout` resume using it directly.
        // Explicitly reacquiring the GIL for the drop (rather than a bare
        // `drop(ctx_scope)`) matters because this whole method runs inside
        // `py.detach` from every real caller (`Self::run`/the pump loops):
        // without it, `RenderCtxScope::drop`'s `Rc` decrement -- and the one
        // `CURRENT_RENDER_CTX`'s `Py<RenderCtx>` does right after -- would
        // run with the GIL released, racing a worker thread's cyclic GC pass
        // dropping the *other* clone of the same `Rc` (held by a `RenderCtx`
        // a script's render callback leaked into a reference cycle) under
        // the GIL at the same instant. See `RenderCtx`'s own `unsafe impl
        // Send`/`Sync` SAFETY comment for the invariant this upholds.
        Python::attach(|_| drop(ctx_scope));
        // Replaces this frame's retained draggable/drop-target roles with
        // whatever this decode just recorded (cumulative across every
        // decode this session, per `DecodeDiagnostics::drag_roles`'s own
        // doc) -- so a `MouseDown`/`MouseMoved`/`MouseUp` the engine
        // handles against this same frame's hit map can arm and continue a
        // `GestureDrag` for a leaf this decode marked `draggable`/
        // `drop_target`.
        self.engine.set_drag_roles(drag_roles_by_widget_id(
            &self.host.wire_diagnostics.drag_roles(),
        ));
        // `App.show_dialog`'s own re-walk of its content, queued by the
        // callback just above (via `QuiAppActions::set_layout_dialog_content`)
        // every render while the dialog stays open, applied here -- not left
        // for `flush_deferred_actions`'s own post-dispatch drain -- so the
        // overlay this same frame's `render_overlays` call paints below is
        // never a frame stale. See
        // `apply_pending_layout_dialog_content`'s own doc.
        if let Err(err) = apply_pending_layout_dialog_content(
            &self.deferred_actions,
            &self.engine,
            &self.host,
            &theme,
            "show_dialog",
        ) {
            record_error(&self.pending_error, deferred_error_to_py(err));
        }
        let mut leaf_tooltips = HashMap::new();
        // The shell regions' trees are painted before the main
        // view so its overlays land on top.
        for (extra_callback, rect) in [
            (self.sidebar_callback.as_ref(), extras.sidebar),
            (self.bottom_panel_callback.as_ref(), extras.bottom_panel),
            (self.title_bar_callback.as_ref(), extras.title_bar),
            (self.status_bar_callback.as_ref(), extras.status_bar),
        ] {
            let (Some(extra_callback), Some(rect)) = (extra_callback, rect) else {
                continue;
            };
            let styles = StyleContext::new(&self.host.style_sets, &theme);
            let output = render_output_from_callback(
                extra_callback,
                &self.pending_error,
                styles,
                &self.host.wire_diagnostics,
            );
            self.engine.set_drag_roles(drag_roles_by_widget_id(
                &self.host.wire_diagnostics.drag_roles(),
            ));
            if let Some(RenderOutput::Tree(mut node)) = output {
                paint_tree_region(
                    &self.engine,
                    backend,
                    rect,
                    &mut node,
                    &mut hits,
                    &mut leaf_tooltips,
                );
            }
        }
        match render_result {
            Some(RenderOutput::Flat(frame)) => {
                // Every widget paints from the state its own input
                // handling walked (a list's cursor, a text input's caret).
                self.engine
                    .paint_with_widget_state(|| draw_bands(backend, &frame.widgets, &mut hits));
                self.host.set_leaf_tooltips(leaf_tooltips);
            }
            Some(RenderOutput::Tree(mut node)) => {
                paint_tree_region(
                    &self.engine,
                    backend,
                    area,
                    &mut node,
                    &mut hits,
                    &mut leaf_tooltips,
                );
                finish_tree_frame(&self.engine, &self.host, backend, hits, leaf_tooltips);
                return;
            }
            None => {}
        }
        render_overlays(&self.engine, backend, hits);
    }
}

/// What a [`QuiApp`] drives: the plain app, or the same app inside shell
/// chrome (activity bar, sidebar, bottom panel). Every callback, engine and
/// queue field lives on the one [`PyAppLogic`] either way, reached through
/// [`Self::logic`]/[`Self::logic_mut`].
enum AppHost {
    Plain(Box<PyAppLogic>),
    Shell(Box<dyn ShellHost>),
}

impl Default for AppHost {
    fn default() -> Self {
        AppHost::Plain(Box::default())
    }
}

impl AppHost {
    fn logic(&self) -> &PyAppLogic {
        match self {
            AppHost::Plain(logic) => logic,
            AppHost::Shell(host) => {
                &host
                    .app_any()
                    .downcast_ref::<ShellContent>()
                    .expect("a shell host always wraps a ShellContent")
                    .0
            }
        }
    }

    fn logic_mut(&mut self) -> &mut PyAppLogic {
        match self {
            AppHost::Plain(logic) => logic,
            AppHost::Shell(host) => {
                &mut host
                    .app_any_mut()
                    .downcast_mut::<ShellContent>()
                    .expect("a shell host always wraps a ShellContent")
                    .0
            }
        }
    }
}

impl AppLogic for AppHost {
    type AreaId = ();

    fn setup(&mut self, backend: &mut dyn Backend) {
        match self {
            AppHost::Plain(logic) => logic.setup(backend),
            AppHost::Shell(host) => host.setup(backend),
        }
    }

    fn render(&self, backend: &mut dyn Backend, area: ()) {
        match self {
            AppHost::Plain(logic) => logic.render(backend, area),
            AppHost::Shell(host) => host.render(backend, area),
        }
    }

    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        match self {
            AppHost::Plain(logic) => logic.handle(event, backend),
            AppHost::Shell(host) => host.handle(event, backend),
        }
    }

    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        match self {
            AppHost::Plain(logic) => logic.tick(backend),
            AppHost::Shell(host) => host.tick(backend),
        }
    }

    fn take_injected_events(&mut self) -> Vec<UiEvent> {
        match self {
            AppHost::Plain(logic) => logic.take_injected_events(),
            AppHost::Shell(host) => host.take_injected_events(),
        }
    }

    fn extra_tab_stops(&self, area: ()) -> Vec<(WidgetId, Rect)> {
        match self {
            AppHost::Plain(logic) => logic.extra_tab_stops(area),
            AppHost::Shell(host) => host.extra_tab_stops(area),
        }
    }

    fn frame_tree(&self, area: ()) -> quadraui::frame_tree::FrameTree {
        match self {
            AppHost::Plain(logic) => logic.frame_tree(area),
            AppHost::Shell(host) => host.frame_tree(area),
        }
    }
}

impl WindowCloseHandling for AppHost {
    fn has_window_close_handler(&self) -> bool {
        self.logic().has_window_close_handler()
    }
}

/// The [`ShellApp`] a shell-chrome [`QuiApp`] wraps: it paints the app's
/// render callback into the shell's main content bounds, and forwards every
/// event the chrome does not consume to the app's own handler.
struct ShellContent(PyAppLogic);

impl ShellContent {
    /// Calls `callback` with `event` pythonized, recording any failure as the
    /// session's pending error.
    fn emit<T: serde::Serialize>(
        &self,
        pick: impl FnOnce(&PyAppLogic) -> Option<&Py<PyAny>>,
        event: &T,
        what: &str,
    ) {
        let Some(callback) = pick(&self.0) else {
            return;
        };
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, event) {
                Ok(value) => value,
                Err(err) => {
                    return record_error(
                        &self.0.pending_error,
                        InternalError::new_err(format!("failed to pythonize {what}: {err}")),
                    );
                }
            };
            if let Err(err) = callback.call1(py, (payload,)) {
                record_error(&self.0.pending_error, err);
            }
        });
    }
}

impl ShellApp for ShellContent {
    fn setup(&mut self, backend: &mut dyn Backend) {
        self.0.setup(backend);
    }

    fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
        let bottom_panel = layout.bottom_panel_bounds.map(|bounds| {
            // The tab strip takes the panel's top row; the active tab's tree
            // fills the rest.
            let lh = backend.chrome_line_height();
            let strip = if lh > 1.0 {
                lh.max(backend.style().tab_height)
            } else {
                lh
            };
            Rect::new(
                bounds.x,
                bounds.y + strip,
                bounds.width,
                (bounds.height - strip).max(0.0),
            )
        });
        let extras = ExtraRegions {
            sidebar: layout.sidebar_content_bounds,
            bottom_panel,
            title_bar: layout.title_bar_bounds,
            status_bar: layout.status_bar_bounds,
        };
        let main = layout.main_content_clear_of_grip(backend.chrome_line_height());
        self.0.render_in(backend, main, &extras);
    }

    fn paints_title_bar(&self) -> bool {
        self.0.title_bar_callback.is_some()
    }

    fn handle(
        &mut self,
        event: UiEvent,
        backend: &mut dyn Backend,
        _ctx: &ShellContext,
    ) -> Reaction {
        self.0.handle(event, backend)
    }

    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        self.0.tick(backend)
    }

    fn extra_tab_stops(&self) -> Vec<(WidgetId, Rect)> {
        self.0.engine.tab_stops()
    }

    fn take_requested_panel(&mut self) -> Option<WidgetId> {
        self.0.shell_requests.borrow_mut().take_panel()
    }

    fn take_requested_bottom_panel_tab(&mut self) -> Option<WidgetId> {
        self.0.shell_requests.borrow_mut().take_tab()
    }

    fn take_requested_shell_ops(&mut self) -> Vec<ShellRequest> {
        self.0.shell_requests.borrow_mut().take_ops()
    }

    fn on_shell_event_ctx(&mut self, event: &ShellEvent, _ctx: &ShellContext) {
        self.emit(|l| l.on_shell_event.as_ref(), event, "shell event");
    }

    fn on_bottom_panel_event(&mut self, event: &BottomPanelEvent) {
        self.emit(
            |l| l.on_bottom_panel_event.as_ref(),
            event,
            "bottom-panel event",
        );
    }
}

impl WindowCloseHandling for PyAppLogic {
    fn has_window_close_handler(&self) -> bool {
        self.handler.is_some()
    }
}

// ─── Render context for script widgets ──────────────────────────
//
// A Rust widget's own `Backend::draw_*`/`*_layout` gets real text
// measurement, cell-grid-vs-pixel surface facts and the live theme/style
// straight from its `&mut dyn Backend` parameter. A Python `render`/`view`
// callback has no such parameter -- `PyAppLogic::render` calls it with no
// arguments (`render_output_from_callback`'s `callback.call0`), the same
// contract every existing script already relies on. [`RenderCtx`] is the
// seam that gives a callback the same capabilities anyway, without
// changing that contract: `PyAppLogic::render` builds one fresh each frame
// a render callback runs, stashes it in [`CURRENT_RENDER_CTX`] for the
// span of that one `call0`, and clears it again immediately after --
// [`current_ctx`] (exposed as `quadraui.current_ctx()`) is how a callback
// running on this thread reaches it; `quadraui.app.runtime.App` forwards
// the same object to the script's own `view(ctx)` positionally (detecting
// whether `view` accepts one -- see that module's own doc), which is the
// "ctx object passed to render" shape a script-widget render context
// needs; a script using the native `QuiApp.set_render`/`QuiApp(render=...)`
// entry point directly (bypassing the `App` wrapper) calls
// `quadraui.current_ctx()` itself instead.
//
// `measure_text`/`line_height`/`char_width` are the one part of this that
// must stay live for the real duration of the call -- they ask the actual
// backend painting this frame, not a cached number -- so [`RenderCtx`]
// holds a raw pointer to it rather than a snapshot, guarded by
// [`RenderCtx::backend`]'s own `None` sentinel so a script that keeps the
// object past its one valid frame (stashed in a module global, say) gets
// [`StaleRenderCtxError`] instead of a dangling dereference.
// `theme_token`/`style_token`/`cell_grid`/`scale` have no such liveness
// need -- `Theme`/`Style` are `Copy`, so [`RenderCtx`] just snapshots them
// once at construction and answers from that snapshot for as long as the
// object itself survives.

thread_local! {
    /// Set by [`RenderCtxScope::enter`] for the duration of one
    /// `PyAppLogic::render` call, read back by [`current_ctx`]. A plain
    /// `thread_local!` is correct here, not a global: `QuiApp` is
    /// `#[pyclass(unsendable)]`, pinned to the one Python thread that
    /// constructed it (see that attribute's own doc on this type), so
    /// every render this app ever drives -- headless, `run_tui`, or
    /// `run_native` -- happens on that same thread. `RefCell`, not
    /// `Cell<Option<Py<RenderCtx>>>`: `Py<T>` isn't `Copy`, which `Cell::get`
    /// would need.
    static CURRENT_RENDER_CTX: RefCell<Option<Py<RenderCtx>>> = const { RefCell::new(None) };
}

/// The [`RenderCtx`] for whichever `render`/`view` callback is currently
/// executing on this thread, or `None` outside of one -- including from a
/// `handle`/`tick` callback, which paints no frame of its own, and from any
/// call before the first render. See the module section's own doc for who
/// calls this and why.
#[pyfunction]
fn current_ctx(py: Python<'_>) -> Option<Py<RenderCtx>> {
    CURRENT_RENDER_CTX.with(|cell| cell.borrow().as_ref().map(|ctx| ctx.clone_ref(py)))
}

/// Render-time capabilities a script `render`/`view` callback needs from
/// the live backend painting this frame -- real text measurement,
/// cell-grid-vs-pixel surface facts, and read-only theme/style token
/// lookup by name -- mirroring what a Rust widget already gets through its
/// own `&mut dyn Backend` parameter. See the module section's own doc for
/// the full contract and why `measure_text`/`line_height`/`char_width`
/// alone need [`Self::backend`]'s liveness guard.
///
/// Deliberately **not** `#[pyclass(unsendable)]`, unlike `QuiApp` and the
/// other native-handle pyclasses in this file. A script `render`/`view`
/// callback runs on whichever thread drives the app (always the one
/// `QuiApp` is pinned to), the same thread [`RenderCtxScope::enter`]
/// constructs this on every frame -- a short-lived object, by design, that
/// a script is never meant to keep past the call that handed it out. But
/// "never meant to" isn't "never does": a script that stashes it in a
/// closure, or one that's merely part of a reference cycle another closure
/// forms (`render.__globals__['render'] is render`, the same shape
/// `QuiAppActions`' own cross-thread-drop test below works around), keeps
/// it reachable only through Python's cyclic GC once the render call
/// returns -- and that collection can run on *any* thread currently
/// holding the GIL, not necessarily this one. `unsendable`'s own
/// cross-thread-drop guard treats that as a hard violation and panics,
/// even though nothing here was ever truly sent across threads: every
/// access to the `Rc`'s refcount, and every call to
/// [`Self::with_backend`], happens while CPython holds the GIL -- which
/// serializes it globally, across every OS thread, the same way a single
/// `Mutex` would (unlike the raw `Rc<dyn Fn()>` handles
/// `crate::runtime::UserEventQueue`'s own doc warns against wrapping in a
/// bare `unsafe impl Send`: those are touched by a native UI toolkit's main
/// loop, with no GIL or anything else serializing access to them).
/// [`Self::creation_thread`] closes the one real gap that leaves open --
/// a script explicitly handing this object to another thread *while the
/// render call that created it is still running* -- by refusing a live
/// backend access from any thread but that one, the same
/// [`StaleRenderCtxError`] a post-render access already raises.
#[pyclass(module = "quadraui")]
struct RenderCtx {
    /// `Some` for exactly the duration of the render call that constructed
    /// this -- cleared by [`RenderCtxScope`]'s `Drop` right after the
    /// callback returns (even if it raised). The shared `Rc<Cell<_>>`
    /// (rather than a plain field) is what lets that `Drop` reach in and
    /// invalidate this specific `RenderCtx` even though Python may still
    /// be holding its own reference to the `Py<RenderCtx>` handed out.
    ///
    /// # Safety
    ///
    /// While `Some`, the pointer is valid for the lifetime of the
    /// `&mut dyn Backend` [`PyAppLogic::render`] was called with --
    /// [`RenderCtxScope::enter`] derives it from exactly that reference
    /// and nothing but that same scope's `Drop` ever clears it, so no
    /// access through [`Self::with_backend`] ever happens once the
    /// reference it came from could have gone out of scope. Dereferenced
    /// only after [`Self::creation_thread`] confirms the calling thread is
    /// the one that created it, so the pointer is never read from a thread
    /// other than the one whose stack frame it still points into.
    backend: Rc<Cell<Option<*mut dyn Backend>>>,
    theme: quadraui::Theme,
    style: quadraui::Style,
    cell_grid: bool,
    scale: f32,
    /// The thread [`RenderCtxScope::enter`] ran on, i.e. the only thread
    /// [`Self::backend`]'s pointer is ever valid to dereference from. See
    /// this struct's own doc for why this guard -- not `unsendable` -- is
    /// what keeps a live-backend access thread-confined.
    creation_thread: std::thread::ThreadId,
}

// SAFETY: the two `!Send` ingredients here are `Rc` (non-atomic refcount)
// and the raw `*mut dyn Backend` inside it. Both are only ever touched while
// the calling thread holds the GIL, which serializes every such touch
// globally across OS threads the same way a single `Mutex` would: CPython
// requires the GIL for every refcount change and every `tp_dealloc`, and
// `Self::with_backend` dereferences the pointer only after confirming the
// calling thread is `Self::creation_thread`. The one place that would
// otherwise violate "only touched under the GIL" is `RenderCtxScope::drop`
// -- it drops both this struct's own `Rc` clone and (via
// `CURRENT_RENDER_CTX`) the other clone the scope installed -- so every
// caller of `RenderCtxScope::enter` must drop the returned scope inside an
// explicit `Python::attach`, not a bare `drop`, even when the method it's
// in otherwise runs with the GIL released (`PyAppLogic::render_in` does
// this; see its own call site). With that in place, two OS threads never
// touch the `Rc` at once, and `Sync` holds for the same reason: a `&self`
// call from two threads can't race because the GIL lets only one of them
// run at a time.
unsafe impl Send for RenderCtx {}
unsafe impl Sync for RenderCtx {}

impl RenderCtx {
    /// Runs `body` against the live backend if [`Self::backend`] is still
    /// `Some` *and* the calling thread is [`Self::creation_thread`], else
    /// raises [`StaleRenderCtxError`] naming the calling method (`what`).
    fn with_backend<T>(&self, what: &str, body: impl FnOnce(&dyn Backend) -> T) -> PyResult<T> {
        if std::thread::current().id() != self.creation_thread {
            return Err(StaleRenderCtxError::new_err(format!(
                "{what}: this RenderCtx can only be used on the thread that received it from \
                 the render call that created it"
            )));
        }
        match self.backend.get() {
            // SAFETY: see `Self::backend`'s own doc.
            Some(ptr) => Ok(body(unsafe { &*ptr })),
            None => Err(StaleRenderCtxError::new_err(format!(
                "{what}: this RenderCtx is only valid for the duration of the render call \
                 that created it"
            ))),
        }
    }
}

#[pymethods]
impl RenderCtx {
    /// Real `(width, height)`, in the live backend's native units, of
    /// `text` rendered in `role`'s font -- [`Backend::measure_text`].
    /// `role` is `"chrome"` (the default) or `"editor"`; on TUI this
    /// returns the same cell-count width (height always `1.0`) for either.
    /// Raises `InvalidFontRoleError` for any other `role` value, or
    /// `StaleRenderCtxError` if called after the render call that handed
    /// out this `RenderCtx` has already returned.
    #[pyo3(signature = (text, role="chrome"))]
    fn measure_text(&self, text: &str, role: &str) -> PyResult<(f32, f32)> {
        let role = font_role(role)
            .map_err(|err| InvalidFontRoleError::new_err(format!("measure_text: {err}")))?;
        self.with_backend("measure_text", |backend| backend.measure_text(text, role))
    }

    /// Height of one standard text row, in the live backend's native units
    /// -- [`Backend::line_height`].
    fn line_height(&self) -> PyResult<f32> {
        self.with_backend("line_height", |backend| backend.line_height())
    }

    /// Approximate monospace character width, in the live backend's native
    /// units -- [`Backend::char_width`].
    fn char_width(&self) -> PyResult<f32> {
        self.with_backend("char_width", |backend| backend.char_width())
    }

    /// Whether the live backend's native unit is a whole terminal cell
    /// (`True` on TUI) rather than a sub-cell pixel/DIP (`False` on every
    /// pixel backend) -- [`Backend::cell_grid`]. A snapshot taken when this
    /// `RenderCtx` was constructed, not a live backend call -- safe to read
    /// even after the render call that handed out this `RenderCtx` has
    /// returned. A plain method, not a `#[getter]` property -- this
    /// crate's `.pyi`-stub generator (`scripts/gen_wire_types.py`) has no
    /// case for a PyO3 property, and every other `RenderCtx` method is
    /// already called, not read, so there's no existing property
    /// convention here to match either.
    fn cell_grid(&self) -> bool {
        self.cell_grid
    }

    /// The live backend's DPI scale -- [`quadraui::Viewport::scale`]'s
    /// value as of this `RenderCtx`'s construction. `1.0` on TUI and on an
    /// unscaled pixel display. A snapshot, like [`Self::cell_grid`].
    fn scale(&self) -> f32 {
        self.scale
    }

    /// Looks up colour role `name` (one of [`quadraui::Theme`]'s own field
    /// names -- `"background"`, `"accent_fg"`, `"selected_bg"`, ...) on the
    /// theme active when this `RenderCtx` was constructed, as a
    /// `{"r":.., "g":.., "b":.., "a":..}` dict, or `None` if `name` isn't a
    /// real field. A snapshot, like [`Self::cell_grid`] -- reads the same
    /// value all frame no matter how many times it's called.
    ///
    /// This is how a descriptor whose colour fields are literal `Color`
    /// values -- e.g. [`quadraui::StatusBarSegment`]'s `fg`/`bg` -- follows
    /// the active theme from Python: resolve the field it wants (say
    /// `theme_token("foreground")`) into that dict and assign it straight
    /// to `fg`/`bg` inside the `view`/`status_bar_view` callback that
    /// builds the bar, which reruns every frame with a fresh `RenderCtx`.
    fn theme_token(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        match quadraui_binding_core::theme_token(&self.theme, name) {
            Some(value) => pythonize::pythonize(py, &value)
                .map(|v| Some(v.unbind()))
                .map_err(|err| InternalError::new_err(format!("theme_token: {err}"))),
            None => Ok(None),
        }
    }

    /// Looks up geometry token `name` (one of [`quadraui::Style`]'s own
    /// field names -- `"focus_ring_width"`, `"padding"`,
    /// `"corner_radius"`, ...) on the style active when this `RenderCtx`
    /// was constructed, or `None` if `name` isn't a real field. A
    /// snapshot, like [`Self::theme_token`].
    fn style_token(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        match quadraui_binding_core::style_token(&self.style, name) {
            Some(value) => pythonize::pythonize(py, &value)
                .map(|v| Some(v.unbind()))
                .map_err(|err| InternalError::new_err(format!("style_token: {err}"))),
            None => Ok(None),
        }
    }
}

/// Builds a fresh [`RenderCtx`] over `backend` and installs it into
/// [`CURRENT_RENDER_CTX`] for as long as this guard lives, restoring
/// whatever was there before (always `None` in practice -- renders never
/// nest) and invalidating the `RenderCtx`'s own backend pointer on `Drop`,
/// which runs even if the render callback in between panicked or raised --
/// so a script that stashes the `RenderCtx` it was handed into a module
/// global and calls a method on it later gets a clean
/// `StaleRenderCtxError` instead of a dangling `&mut dyn Backend`
/// dereference.
struct RenderCtxScope {
    backend: Rc<Cell<Option<*mut dyn Backend>>>,
    previous: Option<Py<RenderCtx>>,
}

impl RenderCtxScope {
    fn enter(py: Python<'_>, backend: &mut dyn Backend) -> PyResult<Self> {
        let theme = backend.theme();
        let style = backend.style();
        let cell_grid = backend.cell_grid();
        let scale = backend.viewport().scale;
        // SAFETY: `backend`'s real lifetime is this call's own stack frame,
        // shorter than the `'static` `RenderCtx`'s pyclass field type
        // requires (`Cell<T>` is invariant, so an ordinary `as`/unsizing
        // cast of a shorter-lived reference is rejected outright). This
        // `transmute` erases that lifetime rather than asserting it, which
        // is exactly why `RenderCtxScope::drop` below must clear this cell
        // before this function returns and `backend` goes out of scope —
        // see `RenderCtx::backend`'s own doc for the invariant that keeps
        // the erasure sound.
        let backend_ptr: *mut dyn Backend =
            unsafe { std::mem::transmute::<&mut dyn Backend, *mut dyn Backend>(backend) };
        let backend_cell: Rc<Cell<Option<*mut dyn Backend>>> =
            Rc::new(Cell::new(Some(backend_ptr)));
        let ctx = RenderCtx {
            backend: backend_cell.clone(),
            theme,
            style,
            cell_grid,
            scale,
            creation_thread: std::thread::current().id(),
        };
        let ctx = Py::new(py, ctx)?;
        let previous = CURRENT_RENDER_CTX.with(|cell| cell.borrow_mut().replace(ctx));
        Ok(Self {
            backend: backend_cell,
            previous,
        })
    }
}

impl Drop for RenderCtxScope {
    fn drop(&mut self) {
        self.backend.set(None);
        CURRENT_RENDER_CTX.with(|cell| *cell.borrow_mut() = self.previous.take());
    }
}

/// Maps a registered handler/tick callback's return value to a [`Reaction`]
/// via [`callback_reaction`]: returning `False` requests the same exit a
/// raised exception would, with no exception needed; returning anything
/// else (including the common case of no explicit `return`, i.e. `None`)
/// continues. Checked with `extract::<bool>`, which only matches an actual
/// Python `bool` — an int `0`, an empty string, or any other "falsy" value
/// keeps running rather than exiting, so only an explicit `return False`
/// opts in.
fn reaction_from_return(value: &Bound<'_, PyAny>) -> Reaction {
    callback_reaction(value.extract::<bool>().ok())
}

/// Wraps [`reaction_from_return`], promoting an ordinary `Continue` to
/// `Redraw` whenever `render_callback_present` — i.e. a render callback is
/// registered on this app. Mirrors [`callback_reaction_for_render`]'s
/// policy: see that function's doc for why. In short, a Python handler's
/// mutation of its own plain-Python state can't be observed by
/// `PyAppLogic::handle`/`tick`, so once a render callback is registered
/// every non-exit dispatch must be treated as one that might have changed
/// something visible.
fn reaction_for_callback(value: &Bound<'_, PyAny>, render_callback_present: bool) -> Reaction {
    match reaction_from_return(value) {
        Reaction::Continue if render_callback_present => Reaction::Redraw,
        other => other,
    }
}

/// Maps a registered handler's return value to a [`Reaction`] for a
/// `WindowClose` dispatch specifically, via [`window_close_reaction`] — the
/// opposite default from [`reaction_from_return`]. A `WindowClose` handler's
/// job is to decide whether the window may close, so the no-opinion case (no
/// explicit `return`, i.e. `None` — by far the common case for a handler
/// that just logs or ignores the event, like `examples/file_manager.py`'s
/// quit wrapper) must let the close proceed, exactly like having no handler
/// registered at all; only an explicit `return True` vetoes it and leaves
/// the window open. Checked with `extract::<bool>`, so a non-`bool` return
/// (an int, a string, any other "truthy" value) does not accidentally veto
/// a close the author never meant to block.
fn reaction_from_window_close_return(
    value: &Bound<'_, PyAny>,
    render_callback_present: bool,
) -> Reaction {
    window_close_reaction(value.extract::<bool>().ok(), render_callback_present)
}

/// Records `err` into `pending_error`, but only if no earlier error in the
/// same dispatch already claimed the slot — [`record_pending_error`]'s
/// "first error wins" contract. Without this, a handler raise (recorded
/// first) followed by the render callback also raising while painting the
/// same frame would have the render error silently clobber the handler's
/// — the one a caller actually wants to see, since it is closer to the
/// root cause.
fn record_error(pending_error: &Rc<RefCell<Option<PyErr>>>, err: PyErr) {
    record_pending_error(&mut pending_error.borrow_mut(), err);
}

/// Decodes `QuiApp::set_cursor`'s `shape`/`edge` strings into a
/// [`PointerShape`] via [`quadraui_binding_core::pointer_shape`], raising
/// `InvalidDescriptorError` prefixed with `what`.
fn parse_pointer_shape(what: &str, shape: &str, edge: Option<&str>) -> PyResult<PointerShape> {
    pointer_shape(shape, edge)
        .map_err(|err| InvalidDescriptorError::new_err(format!("{what}: {err}")))
}

/// Decodes one `show_overlay(kind, descriptor, anchor)` call through
/// [`quadraui_binding_core::decode_overlay`] into the action that opens the
/// overlay and the id it is dismissed by; a malformed call raises
/// `InvalidDescriptorError`.
fn decode_show_overlay(
    kind: &str,
    descriptor: &Bound<'_, PyDict>,
    anchor: Option<(f32, f32, f32, f32)>,
) -> PyResult<(DeferredAction, String)> {
    let value = pyany_to_json(descriptor.as_any())
        .map_err(|err| InvalidDescriptorError::new_err(format!("show_overlay: {err}")))?;
    decode_overlay(
        "show_overlay",
        kind,
        &value,
        anchor.map(|(a, b, c, d)| [a, b, c, d]),
    )
    .map_err(InvalidDescriptorError::new_err)
}

/// Maps a [`ServiceResult`] failure to `InternalError`, prefixed with
/// `what` -- the same shape `open_path`/`move_to_trash`/... already use
/// for `PlatformServices`' own `ServiceResult`-returning methods.
fn service_result(what: &str, result: ServiceResult<()>) -> PyResult<()> {
    result.map_err(|err| InternalError::new_err(format!("{what}: {err:?}")))
}

/// Runs `f` against the lazily constructed, lifetime-persistent clipboard
/// `TuiBackend` behind `cell` -- shared by [`QuiApp::clipboard_backend`]
/// and [`QuiAppActions`]'s own clipboard methods, which hold a clone of
/// the same `Rc` so a handler can reach the clipboard without re-borrowing
/// the `QuiApp` pyclass instance itself. See [`QuiApp`]'s `clipboard`
/// field doc for why the backend is constructed once and kept alive
/// rather than fresh per call.
fn with_clipboard_backend<R>(
    cell: &Rc<RefCell<Option<TuiBackend>>>,
    f: impl FnOnce(&TuiBackend) -> R,
) -> R {
    let mut slot = cell.borrow_mut();
    let backend = slot.get_or_insert_with(TuiBackend::new);
    f(backend)
}

/// Maps a [`quadraui_binding_core::services`] call's [`ServiceError`] to
/// this binding's own exception taxonomy, prefixed with `what` -- the one
/// place every `quadraui-py` platform-services method (update, power-save
/// blocker, launch-at-login, protocol registration, drag-out, recent
/// documents/dock menu/jump list, `app_path`, `install_crash_handler`)
/// routes its `Err` through, so a new method added there never needs its
/// own ad hoc mapping. [`ServiceError::Unsupported`] becomes
/// [`UnsupportedError`] (this backend has no implementation at all --
/// distinct from a genuine failure); [`ServiceError::Failure`] becomes
/// [`InternalError`] (the backend tried and it broke);
/// [`ServiceError::InvalidArgument`] becomes [`InvalidDescriptorError`] (a
/// wire argument -- an enum-name string, a descriptor dict -- never even
/// reached a service call).
fn service_error_to_py(what: &str, err: ServiceError) -> PyErr {
    match err {
        ServiceError::Unsupported => {
            UnsupportedError::new_err(format!("{what}: unsupported on this backend"))
        }
        ServiceError::Failure(context) => InternalError::new_err(format!("{what}: {context}")),
        ServiceError::InvalidArgument(message) => {
            InvalidDescriptorError::new_err(format!("{what}: {message}"))
        }
        // `ServiceError` is `#[non_exhaustive]`: a future core variant this
        // leaf doesn't know about yet still raises a typed exception
        // rather than failing to compile.
        other => InternalError::new_err(format!("{what}: {other}")),
    }
}

/// Maps a [`quadraui_binding_core::DecodeError`] to this binding's own
/// exception taxonomy -- one subclass of [`InvalidDescriptorError`] per
/// variant, chosen by matching the enum directly rather than parsing its
/// rendered message. The exception's message is [`DecodeError::to_string`]
/// unchanged (`"<what>: at <path>: <problem>"`), so an author sees exactly
/// which widget in the tree a nested decode failed on; its *class* and
/// `code` class attribute (set once at module init, in `_quadraui`) are
/// what a caller matches on instead of grepping that message. The raised
/// instance also carries a `path` attribute holding [`DecodeError::path`]
/// verbatim (e.g. `"render › split#body › panel#chrome"`), so a caller can
/// locate the offending node programmatically instead of parsing it back
/// out of the message.
fn decode_error_to_py(err: DecodeError) -> PyErr {
    let path = err.path().to_string();
    let message = err.to_string();
    let py_err = match err {
        DecodeError::MissingField { .. } => MissingFieldError::new_err(message),
        DecodeError::UnknownVariant { .. } => UnknownVariantError::new_err(message),
        DecodeError::TypeMismatch { .. } => TypeMismatchError::new_err(message),
        DecodeError::UnknownKey { .. } => UnknownKeyError::new_err(message),
        DecodeError::VersionMismatch { .. } => VersionMismatchError::new_err(message),
        DecodeError::Borrow { .. } => DecodeFailedError::new_err(message),
        // `DecodeError` is `#[non_exhaustive]`: a future core variant this
        // leaf doesn't know about yet still raises the common base class
        // rather than failing to compile.
        _ => InvalidDescriptorError::new_err(message),
    };
    Python::attach(|py| {
        // Best-effort: a descriptor exception always decodes to a concrete
        // instance here, so `setattr` only fails if Python itself is out of
        // memory -- not worth turning this already-error path into a
        // second, unrelated one.
        let _ = py_err.value(py).setattr("path", path);
    });
    py_err
}

/// Builds a [`ContextMenu`] for [`quadraui::backend::TrayService::set_menu`], which takes a
/// `&ContextMenu` rather than a bare item list -- thin wrapper over
/// [`quadraui_binding_core::menu_for_surface`], named `"qui-tray-menu"`.
fn tray_menu(items: Vec<ContextMenuItem>) -> ContextMenu {
    menu_for_surface(WidgetId::new("qui-tray-menu"), items)
}

impl AppLogic for PyAppLogic {
    type AreaId = ();

    /// Replays [`Self::host`]'s accelerators and backend-settings fields
    /// onto `backend` -- [`BindingHost::setup`] -- so a chord/theme/style/
    /// font set before `run_tui`/`run_native` moved this `PyAppLogic` into
    /// a freshly constructed `TuiBackend`/`GtkBackend`/`MacBackend`/
    /// `WinBackend` still applies to that live backend, not just the
    /// dormant headless one `QuiApp::step`/`run` drive directly. Every real
    /// runner (`TuiRunner::new_with`, `GtkRunner`'s `activate`,
    /// `MacRunner::new`, `WinRunner::new_with`) calls
    /// `app.setup(&mut backend)` right after building its backend and
    /// before the first frame, so this hook reaches all four.
    ///
    /// Also stashes `backend`'s own [`Backend::waker`] into
    /// [`Self::captured_waker`] on the `macos`/`win` features -- see that
    /// field's own doc for why.
    fn setup(&mut self, backend: &mut dyn Backend) {
        self.host.setup(backend);
        #[cfg(any(feature = "macos", feature = "win"))]
        self.captured_waker.set(Some(backend.waker()));
    }

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        self.render_in(
            backend,
            Rect::new(0.0, 0.0, viewport.width, viewport.height),
            &ExtraRegions::default(),
        );
    }

    /// Delegates to [`InteractionEngine::tab_stops`], which derives this
    /// frame's tab stops directly from the hit map `render` just fed it via
    /// [`InteractionEngine::set_hits`].
    fn extra_tab_stops(&self, _area: ()) -> Vec<(WidgetId, Rect)> {
        self.engine.tab_stops()
    }

    /// The thin PyO3 leaf around [`InteractionEngine::handle`]: an app with
    /// no registered handler skips the engine entirely (so an app that
    /// never calls `set_handler` never pays for any of this engine's
    /// state), otherwise this wraps the registered Python handler in a
    /// [`PyEventSink`] and forwards everything else to the engine, which
    /// owns the full `event -> hit -> semantic` orchestration (menu-bar/
    /// context-menu routing, divider/scrollbar drag, click-to-focus,
    /// focus-scoped key/paste routing, and semantic event substitution --
    /// including a region click or a focused key press reaching a
    /// `ScriptedPrimitive<PyScriptWidget>` leaf's own `on_event`, through
    /// its `Interactive::handle` on the generic widget routing, with the same modal-stack
    /// precedence `dispatch_overlays` already gives every built-in modal
    /// surface). `App.__init__` always calls `set_handler`, so this is
    /// `None` only for a `PyAppLogic` built outside that wrapper.
    ///
    /// Drains [`QuiAppActions`]'s deferred queue via
    /// [`flush_deferred_actions`], then [`QuiAppActions::choose_handler`]'s
    /// own queue via [`flush_choose_handler_requests`], right after
    /// dispatch, against this same `backend` — whichever live [`Backend`]
    /// the caller (headless driver, `run_tui`'s terminal, or `run_native`'s
    /// window) is driving — and folds the result into the returned
    /// [`Reaction`] via [`Reaction::merge`] so a queued action that
    /// actually applied something still gets its repaint even when the
    /// handler itself returned `Continue`.
    fn handle(&mut self, event: UiEvent, backend: &mut dyn Backend) -> Reaction {
        let reaction = match self.handler.as_ref() {
            None => Reaction::Continue,
            Some(handler) => {
                let mut sink = PyEventSink {
                    handler,
                    pending_error: &self.pending_error,
                    render_callback_present: self.render_callback.is_some(),
                };
                self.engine.handle(event, backend, &mut sink)
            }
        };
        let reaction = reaction.merge(self.drive_hover_tooltip(backend));
        let applied = flush_queued_requests(backend, self);
        reaction
            .merge(if applied {
                Reaction::Redraw
            } else {
                Reaction::Continue
            })
            .merge(self.pending_exit_reaction())
    }

    /// Same [`flush_deferred_actions`]/[`flush_choose_handler_requests`]
    /// drain as [`Self::handle`] — a deferred action can be queued from a
    /// `tick` callback too, since `QuiApp::actions()` is obtained once and
    /// shared with whatever callback the app registers, not just the event
    /// handler.
    fn tick(&mut self, backend: &mut dyn Backend) -> Reaction {
        let reaction = match self.on_tick.as_ref() {
            None => Reaction::Continue,
            Some(on_tick) => {
                let render_callback_present = self.render_callback.is_some();
                Python::attach(|py| match on_tick.call0(py) {
                    Ok(result) => reaction_for_callback(result.bind(py), render_callback_present),
                    Err(err) => {
                        record_error(&self.pending_error, err);
                        Reaction::Exit
                    }
                })
            }
        };
        let reaction = reaction.merge(self.drive_hover_tooltip(backend));
        let applied = flush_queued_requests(backend, self);
        reaction
            .merge(if applied {
                Reaction::Redraw
            } else {
                Reaction::Continue
            })
            .merge(self.pending_exit_reaction())
    }
}

/// Bridges [`quadraui_binding_core::EventSink`] to this binding's
/// registered Python event handler: pythonizes `event` (attaching
/// `hit_detail` under the `"hit"` key when present), calls the handler, and
/// translates its return value into a [`Reaction`]. [`InteractionEngine::handle`]
/// calls this once per dispatched event (twice for a `MouseDown`/
/// `DoubleClick` that also changes focus: once for the synthetic
/// `FocusChanged`, once for the click itself), so every call site goes
/// through identical error handling.
struct PyEventSink<'a> {
    handler: &'a Py<PyAny>,
    pending_error: &'a Rc<RefCell<Option<PyErr>>>,
    render_callback_present: bool,
}

impl EventSink for PyEventSink<'_> {
    fn dispatch(&mut self, event: &UiEvent, hit_detail: Option<&HitDetail>) -> Reaction {
        // `UiEvent::User`'s `Serialize` deliberately errors (its payload is
        // an opaque `Arc<dyn Any>` with no wire representation to invent —
        // see `UserPayload`'s own doc) — matched here, before the
        // `pythonize` call below ever sees it, so a wake delivered through
        // `QuiAppWaker::post`/`::wake` (or a native tray/timer wake with no
        // Python-side payload at all) reaches the handler as a plain
        // `{"User": value}` dict instead of pythonize's error turning into
        // a recorded `InternalError` and `Reaction::Exit` that silently
        // kills the app the first time anything wakes it this way.
        // `UserPayload::downcast_ref` recovers the original `Py<PyAny>`
        // this binding's own `QuiAppWaker` wrapped it in; a payload from a
        // non-Python producer (a GTK tray wake, a future JS binding
        // sharing this same engine) downcasts to `None` and surfaces as
        // `{"User": None}` rather than crashing. No `hit_detail` ever
        // accompanies a `User` event (it carries no screen position), so
        // the "hit" dict key below never applies here.
        if let UiEvent::User(payload) = event {
            return Python::attach(|py| {
                let user_value = payload
                    .downcast_ref::<Py<PyAny>>()
                    .map_or_else(|| py.None(), |py_obj| py_obj.clone_ref(py));
                let dict = PyDict::new(py);
                if let Err(err) = dict.set_item("User", user_value) {
                    record_error(self.pending_error, err);
                    return Reaction::Exit;
                }
                match self.handler.call1(py, (dict,)) {
                    Ok(result) => {
                        reaction_for_callback(result.bind(py), self.render_callback_present)
                    }
                    Err(err) => {
                        record_error(self.pending_error, err);
                        Reaction::Exit
                    }
                }
            });
        }
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, event) {
                Ok(value) => value,
                Err(err) => {
                    record_error(
                        self.pending_error,
                        InternalError::new_err(format!("failed to pythonize event: {err}")),
                    );
                    return Reaction::Exit;
                }
            };
            if let Some(detail) = hit_detail {
                match payload.cast::<PyDict>() {
                    Ok(dict) => match pythonize::pythonize(py, detail) {
                        Ok(detail_value) => {
                            if let Err(err) = dict.set_item("hit", detail_value) {
                                record_error(self.pending_error, err);
                                return Reaction::Exit;
                            }
                        }
                        Err(err) => {
                            record_error(
                                self.pending_error,
                                InternalError::new_err(format!(
                                    "failed to pythonize hit detail: {err}"
                                )),
                            );
                            return Reaction::Exit;
                        }
                    },
                    Err(_) => {
                        record_error(
                            self.pending_error,
                            InternalError::new_err(
                                "failed to attach hit detail: pythonized event payload was not a dict"
                                    .to_string(),
                            ),
                        );
                        return Reaction::Exit;
                    }
                }
            }
            match self.handler.call1(py, (payload,)) {
                // `WindowClose` is the one event whose no-opinion default
                // (no explicit `return`, i.e. `None`) must let the close
                // proceed rather than continue — see
                // `reaction_from_window_close_return`'s doc.
                Ok(result) if matches!(event, UiEvent::WindowClose) => {
                    reaction_from_window_close_return(result.bind(py), self.render_callback_present)
                }
                Ok(result) => reaction_for_callback(result.bind(py), self.render_callback_present),
                Err(err) => {
                    record_error(self.pending_error, err);
                    Reaction::Exit
                }
            }
        })
    }

    /// Pythonizes `event` (a [`DragGestureWireEvent`], already
    /// `#[serde(tag = "kind")]`-tagged) and hands it to the same registered
    /// handler [`Self::dispatch`] calls for every other event — so
    /// `App._dispatch`'s own `kind`-tagged routing (`_dispatch_drag_gesture`)
    /// sees `DragStarted`/`DragOver`/`Dropped`/`DragCancelled` exactly as
    /// [`InteractionEngine::handle`]'s own `GestureDrag` arm/continue/clear
    /// produced them, with no `"hit"` key to attach (this event carries no
    /// [`HitDetail`] of its own).
    fn dispatch_drag_gesture(&mut self, event: DragGestureWireEvent) -> Reaction {
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, &event) {
                Ok(value) => value,
                Err(err) => {
                    record_error(
                        self.pending_error,
                        InternalError::new_err(format!("failed to pythonize drag event: {err}")),
                    );
                    return Reaction::Exit;
                }
            };
            match self.handler.call1(py, (payload,)) {
                Ok(result) => reaction_for_callback(result.bind(py), self.render_callback_present),
                Err(err) => {
                    record_error(self.pending_error, err);
                    Reaction::Exit
                }
            }
        })
    }

    /// Hands the handler a `{"kind": "drag_out", "id": ..., "indices":
    /// [...]}` dict — the same flat `kind`-tagged shape
    /// [`Self::dispatch_drag_gesture`] sends — and reads its return value
    /// as the files to drag out: see [`drag_out_paths_from_return`]. `App`
    /// answers with its `on_drag_out` callback's list; a raw handler that
    /// returns anything but a list starts no drag-out. A raising handler
    /// records its error for the run loop to re-raise and drags nothing.
    fn drag_out_paths(&mut self, source: WidgetId, indices: &[usize]) -> Vec<PathBuf> {
        Python::attach(|py| {
            let payload = PyDict::new(py);
            let built = payload
                .set_item("kind", "drag_out")
                .and_then(|()| payload.set_item("id", source.as_str()))
                .and_then(|()| payload.set_item("indices", indices.to_vec()));
            if let Err(err) = built {
                record_error(self.pending_error, err);
                return Vec::new();
            }
            match self.handler.call1(py, (payload,)) {
                Ok(result) => match drag_out_paths_from_return(result.bind(py)) {
                    Ok(paths) => paths,
                    Err(err) => {
                        record_error(self.pending_error, err);
                        Vec::new()
                    }
                },
                Err(err) => {
                    record_error(self.pending_error, err);
                    Vec::new()
                }
            }
        })
    }
}

/// The files a handler's answer to a `"drag_out"` event names: a `list` or
/// `tuple` of `str`/`os.PathLike` becomes those paths; any other return
/// (`None`, a `bool` reaction) means "no drag-out" and is an empty list.
/// A list holding something that is not a path is a `TypeError`.
fn drag_out_paths_from_return(result: &Bound<'_, PyAny>) -> PyResult<Vec<PathBuf>> {
    if result.is_instance_of::<PyList>() || result.is_instance_of::<pyo3::types::PyTuple>() {
        result.extract::<Vec<PathBuf>>()
    } else {
        Ok(Vec::new())
    }
}

// ── ShellApp / `QuiApp.run_shell` ──────────────────────────────────────────
//
// `ShellApp`/`ShellConfig` (`quadraui::shell`) and the tabbed
// `BottomPanelConfig` (`quadraui::compose::bottom_panel`) give an app a
// VS Code-style frame — activity bar, sidebar, optional bottom-panel tab
// strip — around its own content, with the chrome interaction (panel
// switching, sidebar show/hide/resize, bottom-panel tab clicks) handled
// entirely inside `quadraui::shell_adapter::ShellAdapter` before anything
// reaches this binding. `run_shell` below is this binding's counterpart to
// `QuiApp::new`: it decodes a `ShellConfig` from a Python `dict` (there is
// no `Deserialize` impl on `ShellConfig`/`PanelDefinition`/
// `BottomPanelConfig` upstream — `shell_config_from_dict` below reads the
// handful of fields this binding supports field-by-field instead, the same
// style every other `*_from_dict` helper in this file already uses),
// builds a [`PyShellApp`] around the registered Python callbacks, and
// drives it headlessly via `quadraui::tui::testing::driver_with_shell` —
// the exact stack `quadraui::tui::shell_runner::run_with_shell` uses for a
// real terminal, minus the live event loop.
//
// `driver_with_shell` returns `TuiDriver<impl AppLogic>`: an opaque,
// per-call-site type with no name this file could give a struct field.
// [`QuiShellApp`] stores a `Box<dyn ErasedShellDriver>` instead — the
// blanket impl just below type-erases any `TuiDriver<A>` behind the narrow
// surface `QuiShellApp` actually needs, so `Box::new(driver) as Box<dyn
// ErasedShellDriver>` type-checks at the one call site that knows the
// concrete (opaque) type, with nothing to name anywhere else.
//
// `ShellAdapter`'s own `app: A` field is `pub(crate)` to `quadraui` — not
// reachable from this crate even through `TuiDriver::app_mut()` — so
// `PyShellApp` cannot be reached back out through the driver the way
// `QuiApp::set_handler` reaches `PyAppLogic` via `self.driver.app_mut().logic_mut()`.
// `ShellState` is the side-channel around that: `QuiShellApp` and the
// `PyShellApp` moved into the driver each hold their own `Rc` clone of the
// same `RefCell<ShellState>`, so `QuiShellApp::set_handler` et al. mutate
// it directly, independent of the driver.

/// Registered Python callbacks + the last callback-raised error for one
/// [`QuiShellApp`] session. Shared (via `Rc<RefCell<_>>`) between the
/// [`QuiShellApp`] a caller holds and the [`PyShellApp`] moved into its
/// driver — see this module's "ShellApp / `QuiApp.run_shell`" doc for why
/// a side channel is needed at all.
#[derive(Default)]
struct ShellState {
    /// Invoked with the pythonized event for every event [`PyShellApp::handle`]
    /// receives — i.e. every event the shell chrome itself didn't consume
    /// (see [`crate::ShellApp::handle`]'s doc). `None` leaves such events
    /// unhandled, same as a plain `QuiApp` with no `set_handler` call.
    handler: Option<Py<PyAny>>,
    /// Invoked with no arguments whenever [`PyShellApp::tick`] fires with no
    /// event queued, mirroring [`QuiApp::set_tick_handler`].
    on_tick: Option<Py<PyAny>>,
    /// Invoked with no arguments once per frame; its return value, if a
    /// `list[str]`, becomes the lines of a single-line-per-entry
    /// `TextDisplay` painted into [`crate::ShellLayout::main_content_bounds`].
    /// `None` paints nothing into the main content area — the shell chrome
    /// (activity bar, sidebar, bottom-panel tab strip) still renders either
    /// way, since that is `ShellView`'s own unconditional chrome paint, not
    /// part of [`crate::ShellApp::render_content`].
    render_content: Option<Py<PyAny>>,
    /// Invoked with one pythonized `ShellEvent` dict (via
    /// `pythonize::pythonize`, using `ShellEvent`'s own `Serialize` impl)
    /// whenever [`crate::ShellApp::on_shell_event_ctx`] fires — a panel
    /// switch, the sidebar being hidden/resized, the bottom panel being
    /// resized/hidden, or a bottom-item (no-panel) activity-bar click.
    on_shell_event: Option<Py<PyAny>>,
    /// Invoked with one pythonized `BottomPanelEvent` dict (via
    /// `pythonize::pythonize`, using `BottomPanelEvent`'s own `Serialize`
    /// impl) whenever [`crate::ShellApp::on_bottom_panel_event`] fires — a
    /// tab activated, a tab closed, maximise toggled, or a drag-resize.
    /// Only ever fires when `run_shell`'s `config` included a
    /// `"bottom_panel"` entry.
    on_bottom_panel_event: Option<Py<PyAny>>,
    /// Set by any of the callbacks above when the Python callable they
    /// invoke raises. [`QuiShellApp::step_once`] takes this and re-raises it
    /// out of `step`/`run`, mirroring [`PyAppLogic::pending_error`].
    pending_error: Option<PyErr>,
}

impl ShellState {
    /// Records `err` as this session's pending error, but only if no
    /// earlier error already claimed the slot — [`record_pending_error`]'s
    /// "first error wins" contract, mirroring [`record_error`]'s own use
    /// of it for [`PyAppLogic::pending_error`].
    fn record_error(&mut self, err: PyErr) {
        record_pending_error(&mut self.pending_error, err);
    }
}

/// `WidgetId` string `quadraui::compose::bottom_panel::BottomPanel::tab_bar`
/// gives the `TabBar` it paints — fixed, not per-config, so
/// [`QuiShellApp::bottom_panel_tab_center`] can name it directly.
const BOTTOM_PANEL_TABS_WIDGET_ID: &str = "bottom-panel:tabs";

/// The [`ShellApp`] [`QuiApp::run_shell`] drives: a thin bridge from its
/// four hooks to the Python callables held in a shared [`ShellState`] —
/// see this module's "ShellApp / `QuiApp.run_shell`" doc for why the state
/// is held this way rather than reachable back out through the driver.
struct PyShellApp {
    state: Rc<RefCell<ShellState>>,
}

impl PyShellApp {
    /// Clones out the registered callback named by `pick`, if any, without
    /// holding the `RefCell` borrow across the call into Python that
    /// follows. `pick` is a plain field-accessor closure (`|s| &s.handler`,
    /// ...) rather than a method name, since `ShellState`'s callback fields
    /// aren't behind a common accessor trait.
    fn callback(&self, pick: impl FnOnce(&ShellState) -> &Option<Py<PyAny>>) -> Option<Py<PyAny>> {
        Python::attach(|py| {
            pick(&self.state.borrow())
                .as_ref()
                .map(|cb| cb.clone_ref(py))
        })
    }
}

impl ShellApp for PyShellApp {
    fn render_content(&self, backend: &mut dyn Backend, layout: &ShellLayout) {
        let Some(callback) = self.callback(|s| &s.render_content) else {
            return;
        };
        let bounds = layout.main_content_bounds;
        Python::attach(|py| match callback.call0(py) {
            Ok(result) => {
                if let Ok(lines) = result.extract::<Vec<String>>(py) {
                    let td = text_display_from_lines(WidgetId::new("shell:content"), lines);
                    backend.draw_dyn(bounds, &td, &());
                }
            }
            Err(err) => self.state.borrow_mut().record_error(err),
        });
    }

    fn handle(
        &mut self,
        event: UiEvent,
        _backend: &mut dyn Backend,
        _ctx: &ShellContext,
    ) -> Reaction {
        let Some(callback) = self.callback(|s| &s.handler) else {
            return Reaction::Continue;
        };
        let render_content_present = self.state.borrow().render_content.is_some();
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, &event) {
                Ok(value) => value,
                Err(err) => {
                    self.state
                        .borrow_mut()
                        .record_error(InternalError::new_err(format!(
                            "failed to pythonize event: {err}"
                        )));
                    return Reaction::Exit;
                }
            };
            match callback.call1(py, (payload,)) {
                Ok(result) if matches!(event, UiEvent::WindowClose) => {
                    reaction_from_window_close_return(result.bind(py), render_content_present)
                }
                Ok(result) => reaction_for_callback(result.bind(py), render_content_present),
                Err(err) => {
                    self.state.borrow_mut().record_error(err);
                    Reaction::Exit
                }
            }
        })
    }

    fn on_shell_event_ctx(&mut self, event: &ShellEvent, _ctx: &ShellContext) {
        let Some(callback) = self.callback(|s| &s.on_shell_event) else {
            return;
        };
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, event) {
                Ok(value) => value,
                Err(err) => {
                    self.state
                        .borrow_mut()
                        .record_error(InternalError::new_err(format!(
                            "failed to pythonize shell event: {err}"
                        )));
                    return;
                }
            };
            if let Err(err) = callback.call1(py, (payload,)) {
                self.state.borrow_mut().record_error(err);
            }
        });
    }

    fn on_bottom_panel_event(&mut self, event: &BottomPanelEvent) {
        let Some(callback) = self.callback(|s| &s.on_bottom_panel_event) else {
            return;
        };
        Python::attach(|py| {
            let payload = match pythonize::pythonize(py, event) {
                Ok(value) => value,
                Err(err) => {
                    self.state
                        .borrow_mut()
                        .record_error(InternalError::new_err(format!(
                            "failed to pythonize bottom-panel event: {err}"
                        )));
                    return;
                }
            };
            if let Err(err) = callback.call1(py, (payload,)) {
                self.state.borrow_mut().record_error(err);
            }
        });
    }

    fn tick(&mut self, _backend: &mut dyn Backend) -> Reaction {
        let Some(callback) = self.callback(|s| &s.on_tick) else {
            return Reaction::Continue;
        };
        let render_content_present = self.state.borrow().render_content.is_some();
        Python::attach(|py| match callback.call0(py) {
            Ok(result) => reaction_for_callback(result.bind(py), render_content_present),
            Err(err) => {
                self.state.borrow_mut().record_error(err);
                Reaction::Exit
            }
        })
    }
}

/// Decodes `run_shell`'s `config` dict into a [`ShellConfig`] via the
/// language-neutral decoder in `quadraui_binding_core`, mapping its
/// `DecodeError` to `InvalidDescriptorError`. There is no `Deserialize`
/// impl on `ShellConfig`/`PanelDefinition`/`BottomPanelConfig` upstream, so
/// that decoder reads the subset of `ShellConfig`'s builder surface this
/// binding supports field-by-field instead of depending on one — see its
/// own doc for the recognized key vocabulary. `diagnostics` is
/// `run_shell`'s own `strict`/`on_unknown_key` session — see
/// [`QuiApp::run_shell`]'s own doc.
fn shell_config_from_dict(
    dict: &Bound<'_, PyDict>,
    diagnostics: &quadraui_binding_core::DecodeDiagnostics,
) -> PyResult<ShellConfig> {
    let mut de = pythonize::Depythonizer::from_object(dict.as_any());
    quadraui_binding_core::decode_shell_config(&mut de, diagnostics).map_err(decode_error_to_py)
}

/// Takes and returns this session's pending callback-raised error, if any
/// — the `ShellState` counterpart to [`take_pending_error`].
fn take_pending_shell_error(state: &Rc<RefCell<ShellState>>) -> PyResult<()> {
    core_take_pending_error(&mut state.borrow_mut().pending_error)
}

/// Headless [`ShellApp`]-backed app: a ShellView (activity bar + sidebar +
/// optional bottom-panel tab strip) around Python-registered content and
/// event handlers. Built by [`QuiApp::run_shell`] — there is no public
/// constructor on this type itself, mirroring how `QuiApp::run_native`'s
/// `NativeAppLogic` is only ever reached through `run_native`.
///
/// `unsendable` for the same reason as [`QuiApp`]: it wraps a `TuiDriver`,
/// whose TUI backend handle is `Rc`/`RefCell`-based and not `Send`.
#[pyclass(module = "quadraui", unsendable)]
struct QuiShellApp {
    driver: Box<dyn ErasedShellDriver>,
    state: Rc<RefCell<ShellState>>,
    /// Mirrors [`QuiApp::pending_events`] — queued by `push_event`/
    /// `push_key_event`, drained one per `step_once` call.
    pending_events: VecDeque<UiEvent>,
    /// Mirrors [`QuiApp::poisoned`].
    poisoned: bool,
}

#[pymethods]
impl QuiShellApp {
    /// Registers `handler` as the callable invoked (with the pythonized
    /// event payload) for every event the shell chrome itself didn't
    /// consume. Replaces any previously registered handler.
    fn set_handler(&mut self, handler: Py<PyAny>) {
        self.state.borrow_mut().handler = Some(handler);
    }

    /// Registers `handler` as the no-argument callable invoked by
    /// `step`/`run` whenever it advances with no event queued. Replaces any
    /// previously registered tick handler.
    fn set_tick_handler(&mut self, handler: Py<PyAny>) {
        self.state.borrow_mut().on_tick = Some(handler);
    }

    /// Registers `callback` as the no-argument render callback invoked once
    /// per frame; its return value, if a `list[str]`, becomes the lines of
    /// a `TextDisplay` painted into the shell's main content area. Replaces
    /// any previously registered content callback.
    fn set_render_content(&mut self, callback: Py<PyAny>) {
        self.state.borrow_mut().render_content = Some(callback);
    }

    /// Registers `callback` as the callable invoked with one pythonized
    /// `ShellEvent` dict whenever a panel switch, sidebar show/hide/
    /// resize, or bottom-panel resize/hide occurs.
    fn set_on_shell_event(&mut self, callback: Py<PyAny>) {
        self.state.borrow_mut().on_shell_event = Some(callback);
    }

    /// Registers `callback` as the callable invoked with one pythonized
    /// `BottomPanelEvent` dict whenever the bottom-panel tab strip is
    /// interacted with. Only ever fires when this app's `config` included a
    /// `"bottom_panel"` entry.
    fn set_on_bottom_panel_event(&mut self, callback: Py<PyAny>) {
        self.state.borrow_mut().on_bottom_panel_event = Some(callback);
    }

    /// Decodes `descriptor` into a `UiEvent` and queues it for the next
    /// `step`/`run` call. Raises `InvalidDescriptorError` on a shape
    /// mismatch.
    fn push_event(&mut self, descriptor: &Bound<'_, PyDict>) -> PyResult<()> {
        let event: UiEvent = decode("push_event", descriptor)?;
        self.pending_events.push_back(event);
        Ok(())
    }

    /// Queues a synthetic `KeyPressed` event for the character with
    /// Unicode code point `ch`, no modifiers held, not a repeat. Raises
    /// `InvalidCharError` if `ch` isn't a valid Unicode scalar value.
    fn push_key_event(&mut self, ch: u32) -> PyResult<()> {
        let ch = char::from_u32(ch).ok_or_else(|| {
            InvalidCharError::new_err(format!("invalid Unicode code point: {ch}"))
        })?;
        self.pending_events.push_back(key_pressed_event(ch));
        Ok(())
    }

    /// Queues a synthetic `MouseDown` + `MouseUp` left-click at `(x, y)`,
    /// in the backend's native (cell) units — the same coordinates
    /// `ShellLayout`'s bounds (as pythonized by `set_on_shell_event`'s
    /// payloads and this binding's own `find`) are expressed in. Use this
    /// to drive sidebar-toggle / panel-switch / bottom-panel-tab clicks
    /// from Python without hand-building two raw `push_event` dicts.
    fn push_click(&mut self, x: f32, y: f32) {
        self.pending_events.extend(click_down_up_events(x, y));
    }

    /// Resizes the underlying cell grid to `width`x`height`. Raises
    /// `InvalidDimensionsError` if either is zero.
    fn resize(&mut self, width: u16, height: u16) -> PyResult<()> {
        if width == 0 || height == 0 {
            return Err(InvalidDimensionsError::new_err(
                "width and height must both be non-zero",
            ));
        }
        self.guarded(|app| {
            app.driver.resize(width, height);
            Ok(())
        })
    }

    /// Advances the runner by one step, mirroring [`QuiApp::step`]'s
    /// queued-event / tick order (`run_shell` apps have no waker/`User`
    /// event path, so there is no posted-value step to interleave). With
    /// nothing queued, this also renders once (see [`QuiApp::step`]'s own
    /// doc for why), so it can re-raise whatever a registered `render`
    /// callback itself raises, not only an event/tick handler's own
    /// exception. Returns `True` if still running, `False` once exited.
    /// Re-raises whatever exception a registered callback raised while
    /// handling this step.
    fn step(&mut self) -> PyResult<bool> {
        self.guarded(|app| app.step_once())
    }

    /// Runs up to `max_steps` steps (default 1), releasing the GIL for the
    /// duration of the Rust loop and re-acquiring it only for each
    /// individual callback — mirrors [`QuiApp::run`].
    #[pyo3(signature = (max_steps=1))]
    fn run(&mut self, py: Python<'_>, max_steps: u32) -> PyResult<bool> {
        let steps = max_steps.max(1);
        let wrapped = AssertUngil(self);
        py.detach(move || {
            let app = wrapped;
            let mut running = true;
            for _ in 0..steps {
                running = app.0.guarded(|app| app.step_once())?;
                if !running {
                    break;
                }
            }
            Ok(running)
        })
    }

    /// Returns the currently rendered screen as plain text, one line per
    /// row, mirroring `TuiDriver::screen`.
    fn screen(&self) -> String {
        self.driver.screen()
    }

    /// Whether `needle` appears anywhere in the currently rendered screen.
    fn screen_contains(&self, needle: &str) -> bool {
        self.driver.screen_contains(needle)
    }

    /// The `(x, y)` cell position of the first occurrence of `needle` in
    /// the currently rendered screen, or `None` if it isn't present.
    fn find(&self, needle: &str) -> Option<(f32, f32)> {
        self.driver.find(needle)
    }

    /// The `(x, y)` cell position of the center of bottom-panel tab
    /// `tab_idx` (`0` = first tab, in `config["bottom_panel"]["tabs"]`
    /// order), or `None` if this app's `config` had no `"bottom_panel"`, or
    /// `tab_idx` is out of range or scrolled out of view. A tab's label can
    /// repeat elsewhere on screen (or coincide with another tab's), so this
    /// resolves against the tab bar's own cached layout — the same
    /// disambiguation [`Self::find`]'s doc warns a text needle can't give —
    /// rather than `find(label)`.
    fn bottom_panel_tab_center(&self, tab_idx: usize) -> Option<(f32, f32)> {
        self.driver
            .tab_center(&WidgetId::new(BOTTOM_PANEL_TABS_WIDGET_ID), tab_idx)
    }
}

impl QuiShellApp {
    /// Mirrors [`QuiApp::guarded`]: catches a Rust panic instead of letting
    /// it unwind across the PyO3 boundary, poisoning this app on one. A
    /// thin wrapper over [`core_guarded`]; see that function's own doc for
    /// the shared "catch panic, poison on panic, refuse once poisoned"
    /// shape every binding's `guarded` builds on.
    fn guarded<T>(&mut self, body: impl FnOnce(&mut Self) -> PyResult<T>) -> PyResult<T> {
        core_guarded(
            self,
            |s| s.poisoned,
            |s| s.poisoned = true,
            |_s| {},
            |_s| {},
            |failure| {
                match failure {
                GuardedFailure::Poisoned => PoisonedError::new_err(
                    "this QuiShellApp is poisoned by an earlier caught panic and can no longer be used",
                ),
                GuardedFailure::Panic(msg) => PanicError::new_err(msg),
            }
            },
            body,
        )
    }

    /// Mirrors [`QuiApp::step_once`], minus the `User`/waker path `run_shell`
    /// apps don't have.
    fn step_once(&mut self) -> PyResult<bool> {
        let running = step_driver(&mut *self.driver, &mut self.pending_events);
        take_pending_shell_error(&self.state)?;
        Ok(running)
    }
}

/// The `what` label [`render_output_from_callback`] passes to
/// [`quadraui_binding_core::decode_render_output`], naming the render
/// callback in any `InvalidDescriptorError` it raises.
const RENDER_CALLBACK_WHAT: &str = "render";

/// Invokes a registered render callback with no arguments and decodes its
/// returned `dict` into a [`RenderOutput`] via
/// [`quadraui_binding_core::decode_render_output`] — see that function's
/// doc for the flat-vs-tree sniff this binding's [`RenderOutput`] import
/// shares with every other binding. On any failure — the callback
/// raising, returning something other than a `dict`, or an entry with the
/// wrong shape — records the error in `pending_error` and returns `None`,
/// leaving the caller to skip drawing this frame rather than paint a
/// half-decoded one.
///
/// Every call site that can trigger a render — `step`/`run`, `screen`, and
/// `screen_contains` — drains `pending_error` after rendering and re-raises
/// it, so a render-callback failure surfaces
/// the same way a `handle`/`tick` callback failure does no matter which of
/// those triggered the repaint. `run_tui`/`run_native` additionally break
/// their loop as soon as `pending_error` is set, since nothing else is
/// polling it on the Python side while the GIL is detached.
fn render_output_from_callback(
    callback: &Py<PyAny>,
    pending_error: &Rc<RefCell<Option<PyErr>>>,
    styles: StyleContext<'_>,
    diagnostics: &quadraui_binding_core::DecodeDiagnostics,
) -> Option<RenderOutput> {
    Python::attach(|py| {
        let result = match callback.call0(py) {
            Ok(result) => result,
            Err(err) => {
                record_error(pending_error, err);
                return None;
            }
        };
        let bound = result.bind(py);
        let dict = match bound.cast::<PyDict>() {
            Ok(dict) => dict,
            Err(_) => {
                record_error(
                    pending_error,
                    InvalidDescriptorError::new_err("render callback must return a dict"),
                );
                return None;
            }
        };

        let mut de = pythonize::Depythonizer::from_object(dict.as_any());
        match quadraui_binding_core::decode_render_output_with_styles(
            RENDER_CALLBACK_WHAT,
            &mut de,
            styles,
            diagnostics,
        ) {
            Ok(mut output) => {
                apply_pending_script_widgets(py, &mut output, pending_error);
                Some(output)
            }
            Err(err) => {
                record_error(pending_error, decode_error_to_py(err));
                None
            }
        }
    })
}

// ─────────────────────────────── Script widgets ────────────────────────
//
// `quadraui.app.widget.Widget` (the Python app layer's base class for a
// script-authored node) can't hand this binding a live callback object
// through the generic `decode_render_output_with_styles` call above --
// that decode is a plain data `Deserialize`, and the whole point of a
// `Widget` is that it is NOT plain data (it has `measure`/`paint`/
// `on_event`/`a11y` methods a Python object, not a wire dict, carries).
// `Widget.build()` instead leaves a placeholder (`{"canvas": {"ops": [],
// "regions": []}}`, decoded above as an ordinary, empty
// `"canvas"` widget leaf) at its own wire id, and separately stashes
// itself (plus props/state/focusable) in `quadraui.app.widget._PENDING`,
// a plain Python dict `_take_pending` drains right here -- see that
// module's own doc for why this is a side channel rather than a call
// back into this `QuiApp`.
//
// `apply_pending_script_widgets` walks the just-decoded tree and, at
// every leaf whose id matches a pending registration, replaces that
// placeholder `Canvas` with a live
// `quadraui_binding_core::ScriptedPrimitive<PyScriptWidget>` -- the exact
// seam `quadraui_binding_core::scripted`'s own module doc describes "a
// real binding implements this once per host language" for -- as a
// generic `"scripted_widget"` widget leaf. From here on it lays out,
// paints and receives region clicks and focused keys exactly like any
// other generic widget leaf, through its own `Interactive` impl.

/// One `Widget` registration drained from `quadraui.app.widget._PENDING`
/// for this frame.
struct PendingScriptWidget {
    widget: Py<PyAny>,
    props: ScriptedProps,
    state: ScriptedState,
    focusable: bool,
}

/// Drains `quadraui.app.widget._take_pending()` into a `{id: ...}` map,
/// swallowing any import/call failure into an empty map rather than
/// propagating it -- a raw `QuiApp`/non-app-layer render (no `Widget`
/// ever built, `quadraui.app` possibly never imported at all) must render
/// exactly as it always has, not fail because this binding went looking
/// for a sibling pure-Python module that happens not to be loaded yet.
fn take_pending_script_widgets(py: Python<'_>) -> HashMap<String, PendingScriptWidget> {
    let Ok(module) = py.import("quadraui.app.widget") else {
        return HashMap::new();
    };
    let Ok(take) = module.getattr("_take_pending") else {
        return HashMap::new();
    };
    let Ok(result) = take.call0() else {
        return HashMap::new();
    };
    let Ok(dict) = result.cast::<PyDict>() else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for (key, value) in dict.iter() {
        let (Ok(id), Ok(entry)) = (key.extract::<String>(), value.cast::<PyDict>()) else {
            continue;
        };
        let Some(widget) = entry.get_item("widget").ok().flatten().map(|w| w.unbind()) else {
            continue;
        };
        let props = entry
            .get_item("props")
            .ok()
            .flatten()
            .and_then(|v| pythonize::depythonize(&v).ok())
            .unwrap_or(serde_json::Value::Null);
        let state = entry
            .get_item("state")
            .ok()
            .flatten()
            .and_then(|v| pythonize::depythonize(&v).ok())
            .unwrap_or(serde_json::Value::Null);
        let focusable = entry
            .get_item("focusable")
            .ok()
            .flatten()
            .and_then(|v| v.extract::<bool>().ok())
            .unwrap_or(false);
        out.insert(
            id,
            PendingScriptWidget {
                widget,
                props,
                state,
                focusable,
            },
        );
    }
    out
}

/// Drains the pending `Widget` registrations and splices each one into
/// `output` in place. A no-op (the `Canvas` placeholder is left as-is)
/// for `RenderOutput::Flat` -- the flat shape's `widgets` is keyed by
/// kind name, one per frame (see `RenderFrame::widgets`'s own doc), with
/// no per-id addressing a `Widget` could use, so only
/// `RenderOutput::Tree` (every `App`-layer render, since `Column`/`Row`/
/// any node tree always produces one) is walked.
fn apply_pending_script_widgets(
    py: Python<'_>,
    output: &mut RenderOutput,
    pending_error: &Rc<RefCell<Option<PyErr>>>,
) {
    let mut pending = take_pending_script_widgets(py);
    if pending.is_empty() {
        return;
    }
    if let RenderOutput::Tree(node) = output {
        apply_pending_script_widgets_node(node, &mut pending, pending_error);
    }
}

fn apply_pending_script_widgets_node(
    node: &mut LayoutNode,
    pending: &mut HashMap<String, PendingScriptWidget>,
    pending_error: &Rc<RefCell<Option<PyErr>>>,
) {
    if pending.is_empty() {
        return;
    }
    match node {
        LayoutNode::Row(container) | LayoutNode::Column(container) => {
            for child in &mut container.children {
                apply_pending_script_widgets_node(&mut child.node, pending, pending_error);
            }
        }
        LayoutNode::Grid(grid_node) => {
            for child in &mut grid_node.children {
                apply_pending_script_widgets_node(child, pending, pending_error);
            }
        }
        LayoutNode::Leaf(leaf) => apply_pending_script_widgets_leaf(leaf, pending, pending_error),
        LayoutNode::Split(split_node) => {
            apply_pending_script_widgets_node(&mut split_node.first, pending, pending_error);
            apply_pending_script_widgets_node(&mut split_node.second, pending, pending_error);
        }
        LayoutNode::Tabs(tabs_node) => {
            for entry in &mut tabs_node.entries {
                apply_pending_script_widgets_node(&mut entry.content, pending, pending_error);
            }
        }
        LayoutNode::SidebarPanel(sidebar_node) => {
            apply_pending_script_widgets_node(&mut sidebar_node.content, pending, pending_error);
        }
        LayoutNode::SplitTree(split_tree_node) => {
            for leaf in &mut split_tree_node.leaves {
                apply_pending_script_widgets_node(leaf, pending, pending_error);
            }
        }
        LayoutNode::Scroll(scroll_node) => {
            apply_pending_script_widgets_node(&mut scroll_node.content, pending, pending_error);
        }
        LayoutNode::Styled(styled_node) => {
            apply_pending_script_widgets_node(&mut styled_node.node, pending, pending_error);
        }
        LayoutNode::TitleBarContent(inner) => {
            apply_pending_script_widgets_node(inner, pending, pending_error);
        }
    }
}

fn apply_pending_script_widgets_leaf(
    leaf: &mut LayoutLeaf,
    pending: &mut HashMap<String, PendingScriptWidget>,
    pending_error: &Rc<RefCell<Option<PyErr>>>,
) {
    let Some(entry) = pending.remove(&leaf.id) else {
        return;
    };
    // Only swaps a `Canvas`-shaped placeholder -- a user id collision
    // with an unrelated leaf (same id, wrong kind) leaves that leaf
    // untouched rather than clobbering it.
    if !matches!(
        leaf.descriptor,
        LeafDescriptor::Widget { kind: "canvas", .. }
    ) {
        return;
    }
    let script_widget = PyScriptWidget {
        widget: entry.widget,
        pending_error: pending_error.clone(),
    };
    let primitive = ScriptedPrimitive::new(
        WidgetId::new(leaf.id.as_str()),
        script_widget,
        entry.focusable,
    );
    primitive.set_props(entry.props);
    primitive.set_state(entry.state);
    leaf.descriptor = LeafDescriptor::Widget {
        kind: quadraui_binding_core::SCRIPTED_WIDGET_KIND,
        widget: Rc::new(primitive),
    };
}

/// The `quadraui_binding_core::ScriptWidget` impl this binding wraps
/// around a live Python object exposing `measure`/`paint`/`on_event`/
/// `a11y` methods -- the PyO3 side of the seam
/// `quadraui_binding_core::scripted`'s own module doc describes "a real
/// binding implements this once per host language" for. Every method
/// here re-acquires the GIL itself (`ScriptWidget`'s own methods take no
/// `Python<'_>` -- this trait is shared with a hand-written Rust test
/// impl in `quadraui-binding-core` that has no GIL to thread through) and
/// degrades to an empty/no-op answer on a Python-side failure, recording
/// it into `pending_error` the same way every other Python callback this
/// binding invokes does -- `ScriptWidget`'s own methods return plain
/// values, not `Result`, so there is nowhere else for a script's
/// exception to go.
struct PyScriptWidget {
    widget: Py<PyAny>,
    pending_error: Rc<RefCell<Option<PyErr>>>,
}

/// `measure`'s wire answer, decoded from whatever dict a script's
/// `measure` returns -- `quadraui_binding_core::ScriptedSize` itself has
/// no `Deserialize` (nothing in that crate reads one off a wire; only
/// this binding does, from a live script call rather than a descriptor),
/// so this binding supplies its own mirror and converts.
#[derive(serde::Deserialize, Default)]
struct ScriptedSizeWire {
    #[serde(default)]
    width: f32,
    #[serde(default)]
    height: f32,
}

/// `paint`'s wire answer -- same "no `Deserialize` on the core type"
/// reasoning as `ScriptedSizeWire`. `ops`/`regions` reuse
/// `quadraui::DrawOp`/`quadraui::CanvasRegion`'s own `Deserialize`
/// unchanged -- the same types a plain `Canvas` descriptor's own `ops`/
/// `regions` already decode through.
#[derive(serde::Deserialize, Default)]
struct ScriptedPaintWire {
    #[serde(default)]
    ops: Vec<DrawOp>,
    #[serde(default)]
    regions: Vec<CanvasRegion>,
}

/// `a11y`'s wire answer. `A11yChild` (unlike `A11yInfo`) has no
/// `Deserialize` of its own -- nothing else in the workspace decodes one
/// off a wire, since every other `A11yPrimitive` impl is hand-written
/// Rust, not script-backed -- so this mirrors its four fields and
/// converts recursively via `From` below, rather than adding a
/// `Deserialize` derive to the shared `quadraui` crate for a shape only
/// this binding ever decodes.
#[derive(serde::Deserialize, Default)]
struct ScriptedA11yWire {
    #[serde(default)]
    info: A11yInfo,
    #[serde(default)]
    children: Vec<A11yChildWire>,
}

#[derive(serde::Deserialize)]
struct A11yChildWire {
    key: String,
    #[serde(default)]
    info: A11yInfo,
    #[serde(default)]
    bounds: Option<Rect>,
    #[serde(default)]
    children: Vec<A11yChildWire>,
}

impl From<A11yChildWire> for A11yChild {
    fn from(wire: A11yChildWire) -> Self {
        A11yChild {
            key: wire.key,
            info: wire.info,
            bounds: wire.bounds,
            children: wire.children.into_iter().map(Into::into).collect(),
        }
    }
}

/// `ctx` as the plain dict `line_height`/`char_width`/`nerd_fonts_enabled`
/// fields a script's `measure`/`paint` reads -- built by hand rather than
/// `pythonize::pythonize` since `quadraui::primitive::LayoutCtx` has no
/// `Serialize` (nothing else in the workspace sends one across a wire;
/// every other `Primitive` impl reads it as a plain Rust struct).
fn layout_ctx_to_py<'py>(py: Python<'py>, ctx: &LayoutCtx) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("line_height", ctx.line_height)?;
    dict.set_item("char_width", ctx.char_width)?;
    dict.set_item("nerd_fonts_enabled", ctx.nerd_fonts_enabled)?;
    Ok(dict)
}

fn constraints_to_py<'py>(
    py: Python<'py>,
    constraints: ScriptedConstraints,
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("max_width", constraints.max_width)?;
    dict.set_item("max_height", constraints.max_height)?;
    Ok(dict)
}

impl ScriptWidget for PyScriptWidget {
    fn measure(&self, ctx: &LayoutCtx, constraints: ScriptedConstraints) -> ScriptedSize {
        Python::attach(|py| {
            let outcome: PyResult<ScriptedSize> = (|| {
                let ctx_dict = layout_ctx_to_py(py, ctx)?;
                let constraints_dict = constraints_to_py(py, constraints)?;
                let result =
                    self.widget
                        .call_method1(py, "measure", (ctx_dict, constraints_dict))?;
                let wire: ScriptedSizeWire =
                    pythonize::depythonize(result.bind(py)).map_err(|err| {
                        InvalidDescriptorError::new_err(format!("script widget measure(): {err}"))
                    })?;
                Ok(ScriptedSize {
                    width: wire.width,
                    height: wire.height,
                })
            })();
            match outcome {
                Ok(size) => size,
                Err(err) => {
                    record_error(&self.pending_error, err);
                    ScriptedSize::default()
                }
            }
        })
    }

    fn paint(&self, ctx: &LayoutCtx, props: &ScriptedProps, rect: Rect) -> ScriptedPaint {
        Python::attach(|py| {
            let outcome: PyResult<ScriptedPaint> = (|| {
                let ctx_dict = layout_ctx_to_py(py, ctx)?;
                let props_value = pythonize::pythonize(py, props)
                    .map_err(|err| InternalError::new_err(format!("script widget props: {err}")))?;
                let rect_value = pythonize::pythonize(py, &rect)
                    .map_err(|err| InternalError::new_err(format!("script widget rect: {err}")))?;
                let result =
                    self.widget
                        .call_method1(py, "paint", (ctx_dict, props_value, rect_value))?;
                let wire: ScriptedPaintWire =
                    pythonize::depythonize(result.bind(py)).map_err(|err| {
                        InvalidDescriptorError::new_err(format!("script widget paint(): {err}"))
                    })?;
                Ok(ScriptedPaint {
                    ops: wire.ops,
                    regions: wire.regions,
                })
            })();
            match outcome {
                Ok(paint) => paint,
                Err(err) => {
                    record_error(&self.pending_error, err);
                    ScriptedPaint::default()
                }
            }
        })
    }

    fn on_event(
        &self,
        event: &ScriptedInputEvent,
        props: &ScriptedProps,
        state: &ScriptedState,
    ) -> bool {
        Python::attach(|py| {
            let outcome: PyResult<bool> = (|| {
                let dict = PyDict::new(py);
                match event {
                    ScriptedInputEvent::Canvas(canvas_event) => {
                        let value = pythonize::pythonize(py, canvas_event).map_err(|err| {
                            InternalError::new_err(format!("script widget canvas event: {err}"))
                        })?;
                        dict.set_item("Canvas", value)?;
                    }
                    ScriptedInputEvent::Pointer(pointer) => {
                        let value = pythonize::pythonize(py, pointer).map_err(|err| {
                            InternalError::new_err(format!("script widget pointer event: {err}"))
                        })?;
                        dict.set_item("Pointer", value)?;
                    }
                    ScriptedInputEvent::Wheel(wheel) => {
                        let value = pythonize::pythonize(py, wheel).map_err(|err| {
                            InternalError::new_err(format!("script widget wheel event: {err}"))
                        })?;
                        dict.set_item("Wheel", value)?;
                    }
                    ScriptedInputEvent::Key(key) => {
                        let value = pythonize::pythonize(py, key).map_err(|err| {
                            InternalError::new_err(format!("script widget key event: {err}"))
                        })?;
                        dict.set_item("Key", value)?;
                    }
                    // `ScriptedInputEvent` is `#[non_exhaustive]` -- see
                    // `quadraui_binding_core::scripted::CanvasHit`'s own
                    // doc for the same posture on its sibling enum. A
                    // future variant with no dict shape of its own yet
                    // reports as consumed-nothing rather than failing the
                    // whole dispatch.
                    _ => return Ok(false),
                }
                let props_value = pythonize::pythonize(py, props)
                    .map_err(|err| InternalError::new_err(format!("script widget props: {err}")))?;
                let state_value = pythonize::pythonize(py, state)
                    .map_err(|err| InternalError::new_err(format!("script widget state: {err}")))?;
                let result =
                    self.widget
                        .call_method1(py, "on_event", (dict, props_value, state_value))?;
                Ok(result.extract::<bool>(py).unwrap_or(false))
            })();
            match outcome {
                Ok(consumed) => consumed,
                Err(err) => {
                    record_error(&self.pending_error, err);
                    false
                }
            }
        })
    }

    fn a11y(&self, props: &ScriptedProps) -> Option<ScriptedA11y> {
        Python::attach(|py| {
            let outcome: PyResult<Option<ScriptedA11y>> = (|| {
                let props_value = pythonize::pythonize(py, props)
                    .map_err(|err| InternalError::new_err(format!("script widget props: {err}")))?;
                let result = self.widget.call_method1(py, "a11y", (props_value,))?;
                let bound = result.bind(py);
                if bound.is_none() {
                    return Ok(None);
                }
                let wire: ScriptedA11yWire = pythonize::depythonize(bound).map_err(|err| {
                    InvalidDescriptorError::new_err(format!("script widget a11y(): {err}"))
                })?;
                Ok(Some(ScriptedA11y {
                    info: wire.info,
                    children: wire.children.into_iter().map(Into::into).collect(),
                }))
            })();
            match outcome {
                Ok(value) => value,
                Err(err) => {
                    record_error(&self.pending_error, err);
                    None
                }
            }
        })
    }
}

/// Wraps [`PyAppLogic`] for `run_native`'s native runner loop (`GtkRunner`
/// on the `gtk` feature, `MacRunner` on the `macos` feature, `WinRunner` on
/// the `win` feature) -- [`quadraui_binding_core::NativeExitPolicy`], whose
/// own doc covers the two corrections it makes to generic `Reaction`
/// handling: a handler-less `WindowClose` must actually exit (via
/// [`PyAppLogic`]'s [`WindowCloseHandling`] impl above, which answers
/// `self.handler.is_some()`), and -- on the `macos` feature without `gtk`
/// also enabled -- every *other* `Reaction::Exit` downgrades to `Continue`
/// plus a sticky `exit_requested` flag the `run_native` pump loop below
/// checks after every `pump` call, so `[NSApp terminate:]` never fires out
/// from underneath `run_native` and ends the whole OS process before it
/// could return control (and any caught exception with it) to its caller.
///
/// A registered Python handler's own `WindowClose` opinion (see
/// [`reaction_from_window_close_return`]: an explicit `True` vetoes the
/// close and leaves the window open; `None`/`False`/raising confirms it)
/// reaches the caller untouched either way -- this wrapper only overrides
/// the no-handler-at-all case, which [`PyAppLogic::handle`] alone would
/// otherwise map to `Reaction::Continue`, leaving a bare `run_native()`
/// call with no way to close its own window.
#[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
#[cfg_attr(
    any(
        all(feature = "macos", not(feature = "gtk"), not(target_os = "macos")),
        all(
            feature = "win",
            not(feature = "gtk"),
            not(feature = "macos"),
            not(target_os = "windows")
        )
    ),
    allow(dead_code)
)]
type NativeAppLogic = NativeExitPolicy<AppHost>;

/// A headless quadraui app, driven entirely from Python.
///
/// Construct it with a `width`/`height` cell grid, register a `render`
/// callback to supply descriptors, and inspect the rendered frame with
/// `screen()`/`screen_contains()`.
///
/// `unsendable`: the TUI backend's internal terminal handle uses `Rc`/
/// `RefCell` (shared with its dialog-surface plumbing), so a `QuiApp` is
/// pinned to the Python thread that created it — attempting to hand it to
/// another thread raises at the Python level rather than needing `Send`/
/// `Sync` here. `run` still releases the GIL for the duration of the Rust
/// loop (see [`AssertUngil`]); that pinning is what makes doing so sound.
#[pyclass(module = "quadraui", unsendable)]
struct QuiApp {
    driver: TuiDriver<AppHost>,
    /// Events queued by `push_event`/`push_key_event`, drained one per
    /// `step_once` call (oldest first); `step_once` ticks the app instead
    /// when this is empty.
    pending_events: VecDeque<UiEvent>,
    /// Set once a call into `driver` has panicked and been caught by
    /// [`QuiApp::guarded`]. Every method on a poisoned app raises
    /// `PoisonedError` instead of touching the driver again.
    poisoned: bool,
    /// Lazily constructed on the first `clipboard_read_text`/
    /// `clipboard_write_text` call and then kept alive for this `QuiApp`'s
    /// whole lifetime, independent of whether `run_tui` is (or has ever
    /// been) running. `TuiBackend`'s wrapped `TuiClipboard` holds an
    /// `arboard::Clipboard` handle that must stay alive for its Linux
    /// X11/Wayland clipboard-serving thread to keep running: constructing
    /// and dropping a fresh `TuiBackend` per call would risk the clipboard
    /// being silently cleared again right after a write.
    ///
    /// `Rc<RefCell<..>>`, not a bare field, so [`QuiApp::actions`] can hand
    /// a [`QuiAppActions`] a clone of the same cell: clipboard access never
    /// touches `self.driver` (the live `(Backend, PyAppLogic)` pair a
    /// handler's own dispatch already holds borrowed), so
    /// `QuiAppActions`'s clipboard methods apply straight through this
    /// cell instead of going through the deferred-action queue every
    /// other `QuiAppActions` method uses.
    clipboard: Rc<RefCell<Option<TuiBackend>>>,
    /// Set once `run_native` has moved this app's [`PyAppLogic`] into a
    /// native window. A later `run_native` call on the same `QuiApp` raises
    /// `NativeAlreadyRunError` instead of silently opening a window backed
    /// by the empty `PyAppLogic` the first call left behind.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    native_consumed: bool,
    /// The [`Backend::waker`] closure for whichever backend currently owns
    /// event delivery, cloned out into every [`QuiAppWaker`] handed out by
    /// [`QuiApp::waker`]. Starts out (and, once `run_tui` returns, goes
    /// back to) `self.driver.backend().waker()` — the headless driver's own
    /// `TuiBackend`, drained by [`QuiApp::step_once`]'s `pump_user_events`
    /// call; `run_tui` swaps this to the live `TuiRunner`'s own backend's
    /// waker for the duration of its pump loop, so a `QuiAppWaker` obtained
    /// before that call keeps delivering to the live terminal loop once it
    /// starts, rather than only to the dormant headless driver (`run_tui`
    /// blocks the Python thread that calls it and `QuiApp` is `unsendable`,
    /// so there is no reachable way to call `waker()` *during* the call —
    /// only before or after it). `run_native` swaps this the same way: on
    /// `gtk`, to `GtkRunner::waker()`, read right after construction; on
    /// `macos`/`win`, to the one closure [`PyAppLogic::setup`] captured into
    /// [`PyAppLogic::captured_waker`] while building the real
    /// `MacRunner`/`WinRunner` (neither exposes a post-construction
    /// accessor the way `GtkRunner` does) — and only when `setup` actually
    /// ran and captured one; if `captured_waker.take()` comes back `None`
    /// (e.g. construction failed before `setup` was reached), this field is
    /// left untouched and no restore is scheduled. Either way, a
    /// `QuiAppWaker` obtained before or after `run_native` is called
    /// delivers straight into the live native loop for as long as the
    /// window is open, and is swapped back to the dormant headless driver
    /// once `run_native` returns — see [`RestoreWakerOnDrop`]'s doc for why
    /// that swap-back runs even if the pump loop panics.
    ///
    /// A `Mutex` rather than a bare field: [`QuiAppWaker`] must be
    /// `Send + Sync` so a background thread can hold and call it, which
    /// rules out `Rc<RefCell<_>>`; the lock is only ever held for the
    /// instant of a clone or a swap, never across a call into the wrapped
    /// closure itself.
    current_waker: SharedWaker,
    /// The no-argument Python callable [`QuiApp::arm_wake_notify`]
    /// registers, shared with every [`QuiAppWaker`] handle [`QuiApp::waker`]
    /// has ever returned — [`fire_wake_notify`] calls it every time a
    /// `post`/`wake`/`post_after`/`wake_after` call delivers, from whatever
    /// thread that happened on. `None` until `arm_wake_notify` is called,
    /// and again after `disarm_wake_notify`. The napi-rs analog
    /// (`quadraui-node`'s `WakeNotify`) holds a `ThreadsafeFunction`
    /// instead; this binding has no equivalent construct, so it stores the
    /// plain `Py<PyAny>` callable directly and re-acquires the GIL (via
    /// `Python::attach`) each time it is called instead.
    wake_notify: WakeNotify,
}

/// The handle [`QuiApp::shell_control`] returns. Every method only queues a
/// request on state shared with the shell content, so it is safe from inside
/// any callback.
#[pyclass(module = "quadraui", unsendable)]
struct QuiShellControl(Rc<RefCell<ShellRequests>>);

#[pymethods]
impl QuiShellControl {
    /// Makes the sidebar panel `id` active.
    fn show_panel(&self, id: &str) {
        self.0.borrow_mut().request_panel(id);
    }

    /// Makes the bottom-panel tab `id` active, showing the panel.
    fn show_bottom_tab(&self, id: &str) {
        self.0.borrow_mut().request_tab(id);
    }

    /// Flips the sidebar between shown and hidden.
    fn toggle_sidebar(&self) {
        self.0.borrow_mut().push_op(ShellRequest::ToggleSidebar);
    }

    /// Shows or hides the sidebar.
    fn set_sidebar_visible(&self, visible: bool) {
        self.0
            .borrow_mut()
            .push_op(ShellRequest::SetSidebarVisible(visible));
    }

    /// Flips the bottom panel between shown and hidden.
    fn toggle_bottom_panel(&self) {
        self.0.borrow_mut().push_op(ShellRequest::ToggleBottomPanel);
    }

    /// Shows or hides the bottom panel.
    fn set_bottom_panel_visible(&self, visible: bool) {
        self.0
            .borrow_mut()
            .push_op(ShellRequest::SetBottomPanelVisible(visible));
    }
}

/// A thread-safe handle, returned by [`QuiApp::waker`], that a background
/// thread calls `post`/`wake` on to deliver a value into its `QuiApp`'s
/// event stream as a `{"User": value}` event and wake whichever loop
/// currently owns that app. See [`QuiApp::waker`]'s doc for why this needs
/// to be a separate object rather than a method on `QuiApp` itself.
///
/// Not `unsendable` — ordinary `Send + Sync` Rust state
/// (`Arc<Mutex<Arc<dyn Fn(UserPayload) + Send + Sync>>>`, and `Py<PyAny>`
/// is itself always `Send + Sync`) — so PyO3 lets Python pass it to another
/// thread freely, unlike `QuiApp`.
///
/// The second field mirrors [`QuiApp::wake_notify`] the same way the first
/// mirrors [`QuiApp::current_waker`] — see [`WakeNotify`]'s own doc.
#[pyclass(module = "quadraui")]
struct QuiAppWaker(SharedWaker, WakeNotify);

/// Fires the no-argument callable [`QuiApp::arm_wake_notify`] registered in
/// `wake_notify` (if any) — shared by every [`QuiAppWaker`] delivery path
/// below, including the ones running on a spawned `post_after`/`wake_after`
/// thread with no `Python<'_>` token already in hand. Re-acquires the GIL
/// via `Python::attach` to clone the callable out before calling it, so the
/// lock is never held across the call itself; prints (rather than
/// propagates) an exception the callback raises, since there is no
/// dispatch-in-progress error slot to record it into here, the same as any
/// other fire-and-forget background callback.
fn fire_wake_notify(wake_notify: &WakeNotify) {
    Python::attach(|py| {
        let callback = wake_notify
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|cb| cb.clone_ref(py));
        if let Some(callback) = callback {
            if let Err(err) = callback.call0(py) {
                err.print(py);
            }
        }
    });
}

#[pymethods]
impl QuiAppWaker {
    /// Delivers `value` to the owning `QuiApp` as a `{"User": value}` event
    /// and wakes whichever loop currently owns it — `step`/`run`'s drain of
    /// `pump_user_events` on the next call for the headless path, or
    /// promptly (not waiting for the next native/terminal event) while
    /// `run_tui` is live, or (once `arm_wake_notify` is armed)
    /// `quadraui.aio.run`'s own asyncio loop. Safe to call from any thread,
    /// at any time, including before the owning `QuiApp` has run a single
    /// step or after it has exited (a post after exit is simply never
    /// observed — there is no receiver left to drain it).
    fn post(&self, value: Py<PyAny>) {
        let waker = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        waker(UserPayload::new(value));
        fire_wake_notify(&self.1);
    }

    /// Equivalent to `post(None)`: wakes the owning `QuiApp`'s loop with no
    /// payload of its own, just to make sure a pending tick-driven state
    /// change (e.g. one a background thread just finished mutating through
    /// some other, already-synchronized channel) is noticed promptly
    /// rather than only on the next poll-interval timeout or unrelated
    /// event.
    fn wake(&self, py: Python<'_>) {
        self.post(py.None());
    }

    /// Schedules `post(value)` to run `delay_ms` milliseconds from now, on a
    /// spawned background thread that sleeps for that long and then
    /// delivers — the Python-level equivalent of
    /// [`Backend::request_frame_in`]'s "the app itself knows it
    /// wants to be woken again in `delay`" timer contract. `Backend`'s own
    /// `request_frame_in` isn't reachable from Python at all: it lives on
    /// the live `Backend` passed to [`AppLogic::handle`]/`tick`, and this
    /// binding has no object to hand that reference to Python through (and
    /// no way to reach it from a background thread, since it is `&self`/
    /// `&mut self`-shaped, not `Send`) — see [`QuiApp::waker`]'s doc for the
    /// same "no reachable handle" story for `run_tui`/`run_native`. This
    /// method reuses the already-`Send + Sync` waker machinery instead: it
    /// re-locks the current waker only once `delay_ms` has elapsed, so a
    /// call made before `run_tui` starts still lands in the live terminal
    /// loop if the delay elapses after it starts, exactly like an immediate
    /// `post` would mid-run. Returns immediately; does not block the
    /// calling thread. Equivalent in effect to pairing `threading.Timer` (or
    /// `asyncio`'s `call_later`) with `post` from plain Python — provided
    /// here directly so the common "run_tick again in N ms" case needs no
    /// import beyond `quadraui` itself.
    /// Note on process shutdown: the spawned thread's sleep is not tied to
    /// the interpreter's lifetime at all, so a `post_after(delay_ms, ...)`
    /// call made shortly before the process exits can have its sleep still
    /// pending when `main()` returns and the interpreter finalizes.
    /// `fire_wake_notify`'s `Python::attach` then has no running
    /// interpreter to re-acquire the GIL on — PyO3 aborts the process in
    /// that case rather than returning an error, since there is no
    /// Python-level call frame left to propagate one to. This is the same
    /// hazard any `thread::spawn` that touches the Python C-API after
    /// `main` returns has; callers scheduling a long `post_after`/
    /// `wake_after` and then exiting promptly should await/join first.
    fn post_after(&self, delay_ms: u64, value: Py<PyAny>) {
        let shared = Arc::clone(&self.0);
        let notify = Arc::clone(&self.1);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(delay_ms));
            let waker = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
            waker(UserPayload::new(value));
            fire_wake_notify(&notify);
        });
    }

    /// Equivalent to `post_after(delay_ms, None)` — see [`Self::wake`]'s doc
    /// for why a payload-free wake is useful on its own.
    fn wake_after(&self, py: Python<'_>, delay_ms: u64) {
        self.post_after(delay_ms, py.None());
    }

    /// Deferred counterpart to the module-level [`icon_for_path`]
    /// function: runs the same blocking by-type-icon lookup on a spawned
    /// background thread and delivers the result as a `{"User": value}`
    /// event once it completes, instead of returning it. `value` is the
    /// dict `{"path": path, "bytes": <PNG bytes or None>}` -- `None`
    /// covers both "no icon available" ([`icon_for_path`]'s own
    /// `Option`-shaped result) and a lookup that raised, since there is
    /// no synchronous call site left to propagate an exception to by the
    /// time this fires; the same posture [`fire_wake_notify`]'s own doc
    /// already takes for a background delivery with nowhere to send an
    /// error. Exists because the sync lookup this wraps can still block
    /// its caller for a couple of seconds on some paths (see
    /// `quadraui::platform::file_icons`'s own doc for which, and why that
    /// bound can't be made zero), which a caller on its own UI thread
    /// must never pay even once -- the same "spawn, don't block" shape
    /// [`Self::post_after`] already has for a timer. Returns immediately;
    /// does not block the calling thread. Safe to call before the owning
    /// `QuiApp` has run a single step, same as `post`/`post_after`.
    fn request_icon(&self, path: String, size_px: u32) {
        self.request_image(path, size_px, false);
    }

    /// Deferred counterpart to the module-level [`thumbnail_for_path`]
    /// function -- same shape, same delivery and error posture, as
    /// [`Self::request_icon`].
    fn request_thumbnail(&self, path: String, size_px: u32) {
        self.request_image(path, size_px, true);
    }

    /// Fires whatever callback `QuiApp.arm_wake_notify` has registered (if
    /// any), same as `post`/`wake`/`post_after`/`wake_after` each do as a
    /// side effect — but, unlike every one of those, queues no `{"User":
    /// value}` event of its own into the owning `QuiApp`'s event stream.
    /// `quadraui.aio.async_handler`'s own done-callback calls this (not
    /// `wake()`) once an `async def` handler's task finishes: prompting a
    /// re-step/re-render through the wake-notify hook must not also
    /// replay as a spurious event the handler would otherwise see and
    /// have to filter back out — worse, every such event would itself
    /// dispatch through the same `async_handler`-wrapped handler, whose
    /// own task finishing would call this again, forever. A harmless
    /// no-op if nothing is armed.
    fn notify(&self) {
        fire_wake_notify(&self.1);
    }
}

impl QuiAppWaker {
    /// Shared body of [`Self::request_icon`]/[`Self::request_thumbnail`]:
    /// spawns the thread, runs the blocking lookup with no GIL held (the
    /// lookup itself is a plain Rust/shell-out call, same as the
    /// module-level `icon_for_path`/`thumbnail_for_path` functions it
    /// wraps), then re-acquires the GIL only to build the result payload
    /// and post it.
    fn request_image(&self, path: String, size_px: u32, thumbnail: bool) {
        let shared = Arc::clone(&self.0);
        let notify = Arc::clone(&self.1);
        thread::spawn(move || {
            let result = if thumbnail {
                quadraui_binding_core::thumbnail_for_path(&path, size_px)
            } else {
                quadraui_binding_core::icon_for_path(&path, size_px)
            };
            let bytes = result.unwrap_or(None);
            Python::attach(|py| {
                let payload = PyDict::new(py);
                let set = payload
                    .set_item("path", &path)
                    .and_then(|()| payload.set_item("bytes", bytes));
                if set.is_err() {
                    // No synchronous call site left to raise into -- see
                    // `Self::request_icon`'s own doc for why this
                    // degrades to "nothing available" instead.
                    return;
                }
                let waker = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                waker(UserPayload::new(payload.into_any().unbind()));
            });
            fire_wake_notify(&notify);
        });
    }
}

/// A handle, returned by [`QuiApp::actions`], that queues exactly the
/// overlay/OS-call/window-control methods `QuiApp` itself restricts to
/// top-level script code — `show_overlay`, `dismiss_overlay`,
/// `send_notification`,
/// `open_path`,
/// `reveal_in_file_manager`, `move_to_trash`, `restore_from_trash`,
/// `list_trash`,
/// `set_title`, `set_document_edited`, `set_represented_filename`,
/// `set_tray_icon`, `set_tray_tooltip`, `set_tray_menu`, `set_cursor`,
/// `set_focus`,
/// `set_theme`, `define_style`, `apply_on_quit`, `end_power_save_block`,
/// `set_login_item`, `set_as_default_protocol_client`,
/// `remove_as_default_protocol_client`, `begin_drag_out`,
/// `add_recent_document`, `clear_recent_documents`, `set_dock_menu`,
/// `set_jump_list` — plus [`Self::apply_tab_activated`], a
/// write into the engine's own widget-state store with no restricted
/// `QuiApp` method of its own at all (see its own doc) — so a registered
/// event handler can request one of them without re-entering `QuiApp`'s
/// own PyO3 cell.
///
/// A handler already holds `QuiApp`'s one mutable borrow for the whole
/// dispatch that invoked it (the same wall `show_overlay`'s own doc
/// describes), so calling `app.show_overlay(...)` straight from
/// inside a handler raises [`ReentrantCallError`] — see
/// [`guard_against_reentrant_call`]'s own doc for how each of those
/// restricted `QuiApp` methods raises that instead of PyO3's own raw
/// `RuntimeError: Already borrowed`. Calling the matching method here
/// instead touches none of that: each method
/// below decodes and validates its arguments immediately (so a malformed
/// descriptor still raises synchronously, from the handler's own call) and
/// records the already-decoded action on a queue shared with the owning
/// `QuiApp`, rather than applying it right away. `QuiApp::step`/`run` and
/// the `run_tui` pump loop each drain that queue via
/// [`flush_deferred_actions`] right after the dispatch that queued an
/// action finishes, applying it as a direct Rust call rather than another
/// PyO3 method call — see that function's doc for why that distinction is
/// what makes this sound.
///
/// Call [`QuiApp::actions`] once up front, from top-level script code, and
/// share the result with whatever closure is registered as the event
/// handler — the same "obtain once, use from wherever" shape
/// [`QuiApp::waker`] already has for background-thread delivery.
///
/// Drained by [`flush_deferred_actions`] from inside
/// [`PyAppLogic::handle`]/[`PyAppLogic::tick`] themselves, so this applies
/// equally under `step`/`run`, `run_tui`, and `run_native` (`gtk`/`macos`/
/// `win`): whichever live [`Backend`] that dispatch was given is the one
/// each queued action lands on.
///
/// `clipboard_write_text`/`clipboard_read_text`/
/// `clipboard_read_primary_selection`/`clipboard_read_image`/
/// `clipboard_read_file_list`/`clipboard_write_file_list` are the one
/// exception to "queued, applied after the handler returns": see
/// [`QuiAppActions::clipboard_write_text`]'s own doc for why those apply
/// immediately instead. [`Self::list_trash`] is a second: it is a query
/// with a value to hand back right away, not a command, so it reads off
/// the same backend-neutral [`TuiBackend`] those clipboard methods already
/// share rather than queuing anything.
#[pyclass(module = "quadraui", unsendable)]
struct QuiAppActions {
    queue: Rc<RefCell<VecDeque<DeferredAction>>>,
    /// Shares `QuiApp`'s own lazily constructed clipboard `TuiBackend` —
    /// see that field's doc comment on [`QuiApp`] for why clipboard access
    /// never needs to go through `queue`.
    clipboard: Rc<RefCell<Option<TuiBackend>>>,
    /// Shares [`PyAppLogic::choose_handler_queue`] — see
    /// [`Self::choose_handler`]'s own doc.
    choose_handler_queue: Rc<RefCell<VecDeque<PathBuf>>>,
    /// Shares [`PyAppLogic::dialog_queue`] — see
    /// [`Self::show_folder_dialog`]'s own doc.
    dialog_queue: Rc<RefCell<VecDeque<DialogRequest>>>,
    /// Shares [`PyAppLogic::pending_exit`] — see [`Self::close`]'s own doc.
    pending_exit: Rc<Cell<bool>>,
}

impl QuiAppActions {
    /// Validates `on_result` and queues one picker request for
    /// [`flush_dialog_requests`].
    fn queue_dialog(
        &self,
        py: Python<'_>,
        method: &str,
        kind: DialogKind,
        options: FileDialogOptions,
        on_result: Py<PyAny>,
    ) -> PyResult<()> {
        if !on_result.bind(py).is_callable() {
            return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                "{method}: on_result must be callable"
            )));
        }
        self.dialog_queue.borrow_mut().push_back(DialogRequest {
            kind,
            options,
            on_result,
        });
        Ok(())
    }
}

#[pymethods]
impl QuiAppActions {
    /// Queues one of [`DeferredAction::ContextMenu`]/
    /// [`DeferredAction::MessageDialog`]/[`DeferredAction::Toast`]/
    /// [`DeferredAction::Tooltip`]/[`DeferredAction::Completions`]/
    /// [`DeferredAction::Float`]/[`DeferredAction::RichTextPopup`]/
    /// [`DeferredAction::Popover`]/[`DeferredAction::LayoutDialog`],
    /// depending on `kind` — same `kind` vocabulary, same `descriptor`/
    /// `anchor` shapes, as `QuiApp::show_overlay`; see that method's own
    /// doc for the full per-kind contract.
    ///
    /// Returns the same id `QuiApp::show_overlay` would return. For
    /// `"popover"`/`"layout_dialog"`, that id is read straight off
    /// `descriptor`'s own `"float"`/`"dialog"` chrome key — the rest of
    /// the decode `QuiApp::show_overlay` runs eagerly instead waits for
    /// [`flush_deferred_actions`], the only place a live backend's theme
    /// (needed to resolve the content subtree's own `"class"` keys)
    /// exists — see [`DeferredAction::Popover`]'s own doc.
    #[pyo3(signature = (kind, descriptor, anchor=None))]
    fn show_overlay(
        &self,
        kind: &str,
        descriptor: &Bound<'_, PyDict>,
        anchor: Option<(f32, f32, f32, f32)>,
    ) -> PyResult<String> {
        let (action, id) = decode_show_overlay(kind, descriptor, anchor)?;
        self.queue.borrow_mut().push_back(action);
        Ok(id)
    }

    /// Queues a [`DeferredAction::SetLayoutDialogContent`] — a fresh
    /// content subtree for the `"layout_dialog"` overlay [`Self::show_overlay`]
    /// already opened, the same `"content"`-key shape (not wrapped in a
    /// `"dialog"`/`"content"` descriptor). Unlike every other method here,
    /// a binding's own render pass (not just its event handler) is meant
    /// to call this on every render while the dialog stays open — the
    /// engine applies it immediately, before painting, when drained from
    /// there (via `apply_pending_layout_dialog_content`), rather than
    /// waiting a whole dispatch like every other queued action; see
    /// `App.show_dialog`'s own doc.
    fn set_layout_dialog_content(&self, content: &Bound<'_, PyDict>) -> PyResult<()> {
        let value = pyany_to_json(content.as_any()).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_layout_dialog_content: {err}"))
        })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetLayoutDialogContent(value));
        Ok(())
    }

    /// Queues a [`DeferredAction::DismissOverlay`] — same `id` vocabulary
    /// as `QuiApp::dismiss_overlay`. Unlike that method, there is nothing
    /// open yet to report closing — [`flush_deferred_actions`] applies
    /// this only after the current dispatch returns — so this returns
    /// nothing rather than whether something was open to close.
    fn dismiss_overlay(&self, id: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::DismissOverlay(id.to_string()));
        Ok(())
    }

    /// Queues a [`DeferredAction::Notification`] — same arguments, same
    /// decoding, as `QuiApp::send_notification`.
    #[pyo3(signature = (title, body, urgent=false, silent=false, tag=None))]
    fn send_notification(
        &self,
        title: String,
        body: String,
        urgent: bool,
        silent: bool,
        tag: Option<String>,
    ) -> PyResult<()> {
        let mut n = Notification::new(title, body).with_silent(silent);
        if let Some(tag) = tag {
            n = n.with_tag(tag);
        }
        n.urgent = urgent;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Notification(n));
        Ok(())
    }

    /// Queues a [`DeferredAction::OpenPath`] — same argument as
    /// `QuiApp::open_path`.
    fn open_path(&self, path: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::OpenPath(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::RevealInFileManager`] — same argument as
    /// `QuiApp::reveal_in_file_manager`.
    fn reveal_in_file_manager(&self, path: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RevealInFileManager(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::MoveToTrash`] — same argument as
    /// `QuiApp::move_to_trash`.
    fn move_to_trash(&self, path: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::MoveToTrash(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::RestoreFromTrash`] — same argument as
    /// `QuiApp::restore_from_trash`.
    fn restore_from_trash(&self, path: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RestoreFromTrash(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::OpenWith`] — same arguments as
    /// `QuiApp::open_with`.
    fn open_with(&self, path: &str, handler_id: &str) -> PyResult<()> {
        self.queue.borrow_mut().push_back(DeferredAction::OpenWith(
            PathBuf::from(path),
            handler_id.to_string(),
        ));
        Ok(())
    }

    /// Queues `path` for the platform's "Open With… Other…" picker --
    /// reentrant-safe counterpart to `QuiApp::choose_handler`, usable from
    /// inside a registered handler where that blocking call raises the
    /// "already borrowed" error [`QuiAppActions`]'s own doc describes.
    ///
    /// Returns immediately; unlike every other method here, the queued
    /// path's result cannot be folded into [`flush_deferred_actions`]'s
    /// own fire-and-forget [`DeferredAction`] application, since there is
    /// no caller left by the time it applies to hand the chosen app back
    /// to. Instead [`flush_choose_handler_requests`] resolves it against
    /// the live backend right after this dispatch returns and delivers
    /// the result to the registered handler itself, as a
    /// `{"ChooseHandlerResolved": {"path": str, "handler": {"id": str,
    /// "name": str, "is_default": bool} | None}}` event — `None` for
    /// `handler` on cancel, same as `QuiApp::choose_handler`'s own `None`
    /// return. A failing resolve (same failure modes as
    /// [`Self::list_handlers`]) raises out of the `step`/`run` call that
    /// triggers it instead of delivering an event for that path.
    fn choose_handler(&self, path: &str) -> PyResult<()> {
        self.choose_handler_queue
            .borrow_mut()
            .push_back(PathBuf::from(path));
        Ok(())
    }

    /// Queues a directory picker -- reentrant-safe counterpart to
    /// `QuiApp::show_folder_dialog`, usable from inside a registered
    /// handler (a button's click) where that blocking call raises
    /// [`ReentrantCallError`]. Same `title`/`initial_dir` arguments.
    ///
    /// Returns immediately. Right after the dispatch that queued it
    /// returns, [`flush_dialog_requests`] opens the picker on the live
    /// backend (the native dialog under `run_native`, the
    /// [`quadraui::compose::FolderPicker`] degrade on a terminal) and calls
    /// `on_result(path)` with the chosen directory as a `str`, or
    /// `on_result(None)` on cancel. Actions `on_result` itself queues apply
    /// in the same flush, and the app repaints afterwards. An exception
    /// raised by `on_result` propagates out of the `step`/`run` call that
    /// opened the picker. Raises `TypeError` when `on_result` is not
    /// callable.
    #[pyo3(signature = (on_result, title=None, initial_dir=None))]
    fn show_folder_dialog(
        &self,
        py: Python<'_>,
        on_result: Py<PyAny>,
        title: Option<String>,
        initial_dir: Option<String>,
    ) -> PyResult<()> {
        self.queue_dialog(
            py,
            "show_folder_dialog",
            DialogKind::Folder,
            FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename: None,
                filters: Vec::new(),
            },
            on_result,
        )
    }

    /// Queues a file-open picker -- reentrant-safe counterpart to
    /// `QuiApp::show_file_open_dialog`, same arguments plus `on_result`.
    /// Same queue-then-`on_result(path_or_None)` contract as
    /// [`Self::show_folder_dialog`].
    #[pyo3(signature = (on_result, title=None, initial_dir=None, filters=None))]
    fn show_file_open_dialog(
        &self,
        py: Python<'_>,
        on_result: Py<PyAny>,
        title: Option<String>,
        initial_dir: Option<String>,
        filters: Option<Vec<(String, Vec<String>)>>,
    ) -> PyResult<()> {
        self.queue_dialog(
            py,
            "show_file_open_dialog",
            DialogKind::FileOpen,
            FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename: None,
                filters: filters.unwrap_or_default(),
            },
            on_result,
        )
    }

    /// Queues a file-save picker -- reentrant-safe counterpart to
    /// `QuiApp::show_file_save_dialog`, same arguments plus `on_result`.
    /// Same queue-then-`on_result(path_or_None)` contract as
    /// [`Self::show_folder_dialog`].
    #[pyo3(signature = (on_result, title=None, initial_dir=None, initial_filename=None, filters=None))]
    fn show_file_save_dialog(
        &self,
        py: Python<'_>,
        on_result: Py<PyAny>,
        title: Option<String>,
        initial_dir: Option<String>,
        initial_filename: Option<String>,
        filters: Option<Vec<(String, Vec<String>)>>,
    ) -> PyResult<()> {
        self.queue_dialog(
            py,
            "show_file_save_dialog",
            DialogKind::FileSave,
            FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename,
                filters: filters.unwrap_or_default(),
            },
            on_result,
        )
    }

    /// Lists the OS's registered handler apps for `path`'s file type,
    /// default first — same shape as `QuiApp::list_handlers`. A query
    /// with a value to hand back immediately, not a command to queue —
    /// same exception [`Self::list_trash`]'s own doc already names.
    fn list_handlers(&self, py: Python<'_>, path: &str) -> PyResult<Py<PyAny>> {
        let handlers = with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().list_handlers(Path::new(path))
        })
        .map_err(|err| InternalError::new_err(format!("list_handlers: {err:?}")))?;
        pythonize::pythonize(py, &handlers)
            .map(|v| v.unbind())
            .map_err(|err| InternalError::new_err(format!("list_handlers: {err}")))
    }

    /// Queues a [`DeferredAction::RunInTerminal`] — same argument as
    /// `QuiApp::run_in_terminal`. This is the one most call sites want:
    /// `QuiApp::run_in_terminal` only works outside a running handler
    /// (re-entrant-borrow reason [`QuiAppActions`]'s own doc describes),
    /// so suspending the terminal from inside a handler — the
    /// `$EDITOR`/`$PAGER` keypress case — goes through here.
    #[pyo3(signature = (argv))]
    fn run_in_terminal(&self, argv: Vec<String>) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RunInTerminal(argv));
        Ok(())
    }

    /// Lists every item currently in the platform trash/recycle bin —
    /// same shape as `QuiApp::list_trash`. Unlike every other method on
    /// this page, this is a query with a value to hand back immediately,
    /// not a command to queue — so it is the trash-side exception
    /// [`Self::clipboard_write_text`]'s own doc already names for
    /// `clipboard_read_file_list`/`clipboard_write_file_list`: it reads
    /// off a fresh, backend-neutral [`TuiBackend`] right away via
    /// [`with_clipboard_backend`] (the same `trash`-crate-backed
    /// implementation every real backend shares, so which backend answers
    /// it is immaterial) rather than touching `queue`.
    fn list_trash(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let items =
            with_clipboard_backend(&self.clipboard, |backend| backend.services().list_trash())
                .map_err(|err| InternalError::new_err(format!("list_trash: {err:?}")))?;
        pythonize::pythonize(py, &items)
            .map(|v| v.unbind())
            .map_err(|err| InternalError::new_err(format!("list_trash: {err}")))
    }

    /// Queues a [`DeferredAction::Title`] — same argument as
    /// `QuiApp::set_title`.
    fn set_title(&self, title: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Title(title.to_string()));
        Ok(())
    }

    /// Queues a [`DeferredAction::DocumentEdited`] — same argument as
    /// `QuiApp::set_document_edited`.
    fn set_document_edited(&self, edited: bool) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::DocumentEdited(edited));
        Ok(())
    }

    /// Queues a [`DeferredAction::RepresentedFilename`] — same argument as
    /// `QuiApp::set_represented_filename`.
    #[pyo3(signature = (path=None))]
    fn set_represented_filename(&self, path: Option<&str>) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RepresentedFilename(path.map(PathBuf::from)));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetDecorated`] — same argument as
    /// `QuiApp::set_decorated`.
    fn set_decorated(&self, decorated: bool) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetDecorated(decorated));
        Ok(())
    }

    /// Queues a [`DeferredAction::Minimize`] — same as `QuiApp::minimize`.
    fn minimize(&self) -> PyResult<()> {
        self.queue.borrow_mut().push_back(DeferredAction::Minimize);
        Ok(())
    }

    /// Queues a [`DeferredAction::ToggleMaximize`] — same as
    /// `QuiApp::toggle_maximize`. Unlike `QuiApp::toggle_maximize`, this
    /// has no return value: whether the toggle actually applied is only
    /// observable synchronously.
    fn toggle_maximize(&self) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ToggleMaximize);
        Ok(())
    }

    /// Requests this app's run loop exit, the same way `QuiApp::close`
    /// does — see that method's own doc. Sets
    /// [`PyAppLogic::pending_exit`] directly rather than queuing a
    /// [`DeferredAction`]: there is no backend call to defer, only a flag
    /// [`AppLogic::handle`]/[`AppLogic::tick`] reads once the dispatch
    /// that called this returns.
    fn close(&self) -> PyResult<()> {
        self.pending_exit.set(true);
        Ok(())
    }

    /// Queues a [`DeferredAction::BeginWindowDrag`] — same as
    /// `QuiApp::begin_window_drag`. Unlike the direct method, this has no
    /// return value: whether the drag was actually armed is only
    /// observable synchronously.
    fn begin_window_drag(&self) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::BeginWindowDrag);
        Ok(())
    }

    /// Queues a [`DeferredAction::BeginWindowResize`] — same argument,
    /// same decoding, as `QuiApp::begin_window_resize`. Unlike the direct
    /// method, this has no return value.
    fn begin_window_resize(&self, edge: &str) -> PyResult<()> {
        let edge = quadraui_binding_core::resize_edge(edge).map_err(|err| {
            InvalidDescriptorError::new_err(format!("begin_window_resize: {err}"))
        })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::BeginWindowResize(edge));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayIcon`] — same argument, same
    /// decoding, as `QuiApp::set_tray_icon`.
    fn set_tray_icon(&self, icon: &Bound<'_, PyAny>) -> PyResult<()> {
        let icon: ImageSource = pythonize::depythonize(icon).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_tray_icon: invalid icon: {err}"))
        })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayIcon(icon));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayTooltip`] — same argument as
    /// `QuiApp::set_tray_tooltip`.
    fn set_tray_tooltip(&self, tooltip: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayTooltip(tooltip.to_string()));
        Ok(())
    }

    /// Queues a [`DeferredAction::TrayMenu`] — same argument, same
    /// decoding, as `QuiApp::set_tray_menu`.
    fn set_tray_menu(&self, items: &Bound<'_, PyList>) -> PyResult<()> {
        let items: Vec<ContextMenuItem> =
            pythonize::depythonize(items.as_any()).map_err(|err| {
                InvalidDescriptorError::new_err(format!("set_tray_menu: invalid items: {err}"))
            })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::TrayMenu(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::Cursor`] — same arguments, same
    /// decoding, as `QuiApp::set_cursor`. Unlike `QuiApp::set_cursor`,
    /// this has no return value: whether the glyph was actually applied
    /// is only observable synchronously, and a deferred action by
    /// definition isn't applied until after this call returns.
    #[pyo3(signature = (shape, edge=None))]
    fn set_cursor(&self, shape: &str, edge: Option<&str>) -> PyResult<()> {
        let shape = parse_pointer_shape("set_cursor", shape, edge)?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Cursor(shape));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetFocus`] — moves keyboard focus to the
    /// widget `id` names, same as the direct `QuiApp.set_focus`
    /// ([`Backend::set_focus`]). The sanctioned way for application code to
    /// move focus (e.g. a sidebar filter's `Down` sending it into a tree)
    /// during a live `run_tui`/`run_native` session: the direct
    /// `QuiApp.set_focus` can't be called from inside a handler at all
    /// (dispatch already holds this `QuiApp`'s one mutable borrow), but
    /// this queues the move the same way every other `QuiAppActions` method
    /// does, applied once the current dispatch returns. Unlike the direct
    /// method, this has no return value: whether it actually changed
    /// anything is only observable synchronously. An `id` this frame has no
    /// tab stop for still takes effect immediately, but is corrected back
    /// to "nothing focused" by the next render's own resync — the same
    /// outcome a click on a since-removed widget has.
    fn set_focus(&self, id: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetFocus(WidgetId::new(id)));
        Ok(())
    }

    /// Queues a [`DeferredAction::Theme`] — same `overrides` argument, same
    /// per-field decoding (hex string/list/dict colours via
    /// [`theme_color_value`]), as `QuiApp::set_theme`. Unlike
    /// `QuiApp::set_theme`, there is no live backend here to merge each
    /// override onto, so this validates `overrides`' keys/values against
    /// [`Theme::default`]'s own field set instead (an `UnknownField`/
    /// `Invalid` [`OverrideError`] still raises synchronously from this
    /// call) and stores the decoded `(field, value)` pairs for
    /// [`flush_deferred_actions`] to merge onto the real current theme and
    /// apply via [`Backend::set_theme`] right after this dispatch finishes.
    fn set_theme(&self, overrides: &Bound<'_, PyDict>) -> PyResult<()> {
        let keys = dict_keys(overrides)?;
        let mut decoded = Vec::with_capacity(keys.len());
        merge_overrides(Theme::default(), keys, |key| {
            let val = overrides
                .get_item(key)
                .map_err(|err| err.to_string())?
                .expect("key was read from overrides.keys() above");
            let json = theme_color_value(key, pyany_to_json(&val)?)?;
            decoded.push((key.to_string(), json.clone()));
            Ok(json)
        })
        .map_err(|err| override_error_to_py("set_theme", err))?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::Theme(decoded));
        Ok(())
    }

    /// Queues a [`DeferredAction::ApplyUpdateOnQuit`] — same argument as
    /// `QuiApp::apply_on_quit`.
    fn apply_on_quit(&self, handle: u64) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ApplyUpdateOnQuit(handle));
        Ok(())
    }

    /// Queues a [`DeferredAction::EndPowerSaveBlock`] — same argument as
    /// `QuiApp::end_power_save_block`.
    fn end_power_save_block(&self, handle: u64) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::EndPowerSaveBlock(handle));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetLoginItem`] — same arguments as
    /// `QuiApp::set_login_item`.
    #[pyo3(signature = (enabled, open_hidden=false, args=Vec::new()))]
    fn set_login_item(&self, enabled: bool, open_hidden: bool, args: Vec<String>) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetLoginItem {
                enabled,
                open_hidden,
                args,
            });
        Ok(())
    }

    /// Queues a [`DeferredAction::SetAsDefaultProtocolClient`] — same
    /// argument as `QuiApp::set_as_default_protocol_client`.
    fn set_as_default_protocol_client(&self, scheme: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetAsDefaultProtocolClient(
                scheme.to_string(),
            ));
        Ok(())
    }

    /// Queues a [`DeferredAction::RemoveAsDefaultProtocolClient`] — same
    /// argument as `QuiApp::remove_as_default_protocol_client`.
    fn remove_as_default_protocol_client(&self, scheme: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::RemoveAsDefaultProtocolClient(
                scheme.to_string(),
            ));
        Ok(())
    }

    /// Queues a [`DeferredAction::BeginDragOut`] — same arguments as
    /// `QuiApp::begin_drag_out`.
    #[pyo3(signature = (files=Vec::new(), text=None))]
    fn begin_drag_out(&self, files: Vec<String>, text: Option<String>) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::BeginDragOut { files, text });
        Ok(())
    }

    /// Queues a [`DeferredAction::AddRecentDocument`] — same argument as
    /// `QuiApp::add_recent_document`.
    fn add_recent_document(&self, path: &str) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::AddRecentDocument(PathBuf::from(path)));
        Ok(())
    }

    /// Queues a [`DeferredAction::ClearRecentDocuments`] — no arguments,
    /// same as `QuiApp::clear_recent_documents`.
    fn clear_recent_documents(&self) -> PyResult<()> {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ClearRecentDocuments);
        Ok(())
    }

    /// Queues a [`DeferredAction::SetDockMenu`] — same argument as
    /// `QuiApp::set_dock_menu`, converted to JSON here (the only work this
    /// method does before queueing); the item list itself is decoded by
    /// [`quadraui_binding_core::set_dock_menu`] when
    /// [`flush_deferred_actions`] applies it, same as `QuiApp::set_dock_menu`.
    fn set_dock_menu(&self, items: &Bound<'_, PyAny>) -> PyResult<()> {
        let items = pyany_to_json(items).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_dock_menu: invalid items: {err}"))
        })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetDockMenu(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::SetJumpList`] — same argument as
    /// `QuiApp::set_jump_list`, the same JSON-conversion-only shape as
    /// [`Self::set_dock_menu`].
    fn set_jump_list(&self, items: &Bound<'_, PyAny>) -> PyResult<()> {
        let items = pyany_to_json(items).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_jump_list: invalid items: {err}"))
        })?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::SetJumpList(items));
        Ok(())
    }

    /// Queues a [`DeferredAction::ActivateTab`]: makes tab `index` of the
    /// `TabBar`/`LayoutTabs` widget `id` the active one in the engine's own
    /// widget-state store, the same persisted change a real click on that
    /// tab makes via `InteractionEngine::handle`. For a `render` callback
    /// that leaves its tabs widget uncontrolled (never pins `"selected"`/
    /// marks a tab `is_active` from frame to frame — see
    /// [`quadraui::TabBar::resolved_active`] for why that matters), this is how an app drives which tab is active from
    /// its own business logic (e.g. "open this folder as a new tab and
    /// focus it") without resorting to pinning the active index in the
    /// descriptor itself, which would make every later render controlled
    /// and defeat click-driven switching.
    fn apply_tab_activated(&self, id: &str, index: usize) {
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::ActivateTab(WidgetId::new(id), index));
    }

    /// Queues a [`DeferredAction::DefineStyle`] — same arguments and the
    /// same per-key decoding/validation (via [`decode_style_overrides`]) as
    /// `QuiApp::define_style`. `overrides` needs no live backend to decode
    /// against (unlike [`Self::set_theme`]'s theme-field merge), so this
    /// raises the same `InvalidDescriptorError` synchronously on an empty
    /// `name` or an unknown/mistyped key, and only the registration itself
    /// — `StyleSets::define` plus the `Backend::request_frame_in` nudge —
    /// waits for [`flush_deferred_actions`], which runs against whichever
    /// live backend `run_tui`/`run_native` is actually driving (the
    /// `backend` argument `PyAppLogic::handle`/`tick` is given), so this is
    /// the path that makes a redefinition from inside a handler repaint
    /// that running loop immediately rather than waiting for the next
    /// unrelated event.
    fn define_style(&self, name: &str, overrides: &Bound<'_, PyDict>) -> PyResult<()> {
        validate_style_set_name("define_style", name).map_err(decode_error_to_py)?;
        let json = pyany_to_json(overrides.as_any())
            .map_err(|err| InvalidDescriptorError::new_err(format!("define_style: {err}")))?;
        let parsed = decode_style_overrides("define_style", &json).map_err(decode_error_to_py)?;
        self.queue
            .borrow_mut()
            .push_back(DeferredAction::DefineStyle(
                name.to_string(),
                Box::new(parsed),
            ));
        Ok(())
    }

    /// Writes `text` to the system clipboard — same effect as
    /// [`QuiApp::clipboard_write_text`], usable from inside a registered
    /// event/tick handler where calling that method directly on `QuiApp`
    /// raises PyO3's raw `RuntimeError: Already borrowed`.
    ///
    /// Unlike every other method on this type, this does not queue a
    /// [`DeferredAction`] for [`flush_deferred_actions`] to apply once the
    /// handler returns: clipboard access only ever touches this app's own
    /// standalone clipboard `TuiBackend` (see [`QuiApp`]'s `clipboard`
    /// field doc), never the live `(Backend, PyAppLogic)` pair a handler's
    /// dispatch already holds borrowed, so there is nothing that needs
    /// deferring — this calls straight through the `Rc<RefCell<..>>` cell
    /// shared with `QuiApp`, which is exactly how `QuiApp`'s own
    /// `clipboard_write_text` reaches it.
    fn clipboard_write_text(&self, text: &str) -> PyResult<()> {
        with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().write_text(text)
        });
        Ok(())
    }

    /// Reads the system clipboard's current plain-text contents, or `None`
    /// on an empty / non-text clipboard, or a platform error reading it —
    /// same effect as [`QuiApp::clipboard_read_text`], usable from inside a
    /// registered event/tick handler where calling that method directly on
    /// `QuiApp` raises PyO3's raw `RuntimeError: Already borrowed`. See
    /// [`Self::clipboard_write_text`]'s doc for why this applies
    /// immediately rather than through [`flush_deferred_actions`].
    fn clipboard_read_text(&self) -> PyResult<Option<String>> {
        Ok(with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().read_text()
        }))
    }

    /// Reads the X11/Wayland PRIMARY selection — same effect as
    /// [`QuiApp::clipboard_read_primary_selection`]. See
    /// [`Self::clipboard_write_text`]'s doc for why this applies
    /// immediately rather than through [`flush_deferred_actions`].
    fn clipboard_read_primary_selection(&self) -> PyResult<Option<String>> {
        Ok(with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().read_primary_selection()
        }))
    }

    /// Reads the current clipboard contents as `(width, height, pixels)` —
    /// same effect, same `None` collapsing of "empty" and "unsupported", as
    /// [`QuiApp::clipboard_read_image`]. See
    /// [`Self::clipboard_write_text`]'s doc for why this applies
    /// immediately rather than through [`flush_deferred_actions`].
    fn clipboard_read_image(&self) -> PyResult<Option<(u32, u32, Vec<u8>)>> {
        Ok(with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().read_image()
        })
        .ok()
        .map(|img| (img.width, img.height, img.pixels)))
    }

    /// Reads the list of file paths currently on the clipboard (a
    /// Finder/Explorer copy), as a list of their string representations —
    /// same effect, same `None` collapsing of "empty" and "unsupported",
    /// as [`QuiApp::clipboard_read_file_list`]. See
    /// [`Self::clipboard_write_text`]'s doc for why this applies
    /// immediately rather than through [`flush_deferred_actions`].
    fn clipboard_read_file_list(&self) -> PyResult<Option<Vec<String>>> {
        Ok(with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().read_file_list()
        })
        .ok()
        .map(|paths| {
            paths
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        }))
    }

    /// Writes `paths` to the clipboard as a file-path list — same effect
    /// as [`QuiApp::clipboard_write_file_list`]. See
    /// [`Self::clipboard_write_text`]'s doc for why this applies
    /// immediately rather than through [`flush_deferred_actions`].
    fn clipboard_write_file_list(&self, paths: Vec<String>) -> PyResult<()> {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        with_clipboard_backend(&self.clipboard, |backend| {
            backend.services().clipboard().write_file_list(&paths)
        })
        .map_err(|err| InternalError::new_err(format!("clipboard_write_file_list: {err:?}")))
    }
}

/// Applies every action queued on `app_logic.deferred_actions` directly
/// against `backend`/`app_logic`, then drops them — called from
/// [`PyAppLogic::handle`]/[`PyAppLogic::tick`] themselves, right after each
/// dispatch, while the caller already holds a plain Rust `&mut` to both
/// (never through another PyO3 method call on `QuiApp` itself, which is
/// exactly the re-entrant call a [`QuiAppActions`] method queued this
/// action to avoid). `backend` is `&mut dyn Backend` rather than the
/// concrete `TuiBackend` precisely so this one function applies equally
/// whether `handle`/`tick` was called by the headless driver, `run_tui`'s
/// live terminal, or `run_native`'s live `GtkBackend`/`MacBackend`/
/// `WinBackend` window — every action this applies
/// (`InteractionEngine::open_message_dialog`/`open_context_menu`,
/// `Backend::services()`) is already defined generically over `&mut dyn
/// Backend`. A failing `open_path`/`reveal_in_file_manager`/
/// `move_to_trash`/`restore_from_trash` records its error on
/// `app_logic.pending_error`, the same cell `handle`/`tick`/a render
/// callback already use to report a failure back out of
/// `step`/`run`/`run_tui`/`run_native`, rather than being dropped silently
/// or panicking a loop with no caller around to catch it.
///
/// Returns whether anything was applied, so the caller can fold that into
/// the [`Reaction`] it returns and only pay for an extra repaint when a
/// queued action actually changed something visible.
fn flush_deferred_actions(backend: &mut dyn Backend, app_logic: &mut PyAppLogic) -> bool {
    let mut applied = false;
    loop {
        let action = app_logic.deferred_actions.borrow_mut().pop_front();
        let Some(action) = action else { break };
        applied = true;
        if let Err(err) = apply_deferred_action(
            action,
            backend,
            &mut app_logic.engine,
            &mut app_logic.host,
            "show_overlay",
        ) {
            record_error(&app_logic.pending_error, deferred_error_to_py(err));
        }
    }
    applied
}

/// Applies every path [`QuiAppActions::choose_handler`] queued: calls the
/// blocking [`quadraui::PlatformServices::choose_handler`] against
/// `backend` and delivers the result to `app_logic.handler`, if one is
/// registered, as a `{"ChooseHandlerResolved": {"path": str, "handler":
/// dict | None}}` event — the "next `step()`" that method's own doc
/// promises, since this runs right after [`flush_deferred_actions`] in
/// [`PyAppLogic::handle`]/[`PyAppLogic::tick`], themselves called from
/// `step`/`run`/the `run_tui`/`run_native` pump loop.
///
/// Kept separate from [`flush_deferred_actions`]/[`DeferredAction`]
/// because resolving a path needs `app_logic.handler` to deliver the
/// result to, and `apply_deferred_action` is backend-generic with no
/// binding-specific callback to reach — see
/// [`PyAppLogic::choose_handler_queue`]'s own doc.
///
/// A failing [`quadraui::PlatformServices::choose_handler`] call, or a
/// failure pythonizing/delivering its result, records an `InternalError`
/// on `app_logic.pending_error` instead of delivering anything for that
/// path, the same way [`flush_deferred_actions`] reports a failing
/// backend/service call.
///
/// Returns whether anything was applied, so the caller can fold that into
/// the [`Reaction`] it returns, the same way [`flush_deferred_actions`]'s
/// return is.
fn flush_choose_handler_requests(backend: &mut dyn Backend, app_logic: &mut PyAppLogic) -> bool {
    let mut applied = false;
    loop {
        let path = app_logic.choose_handler_queue.borrow_mut().pop_front();
        let Some(path) = path else { break };
        applied = true;
        let chosen = backend.services().choose_handler(&path);
        Python::attach(|py| {
            let chosen = match chosen {
                Ok(chosen) => chosen,
                Err(err) => {
                    return record_error(
                        &app_logic.pending_error,
                        InternalError::new_err(format!("choose_handler: {err:?}")),
                    );
                }
            };
            let handler_value = match pythonize::pythonize(py, &chosen) {
                Ok(value) => value,
                Err(err) => {
                    return record_error(
                        &app_logic.pending_error,
                        InternalError::new_err(format!("choose_handler: {err}")),
                    );
                }
            };
            let payload = PyDict::new(py);
            let set = payload
                .set_item("path", path.display().to_string())
                .and_then(|()| payload.set_item("handler", handler_value));
            if let Err(err) = set {
                return record_error(&app_logic.pending_error, err);
            }
            let dict = PyDict::new(py);
            if let Err(err) = dict.set_item("ChooseHandlerResolved", payload) {
                return record_error(&app_logic.pending_error, err);
            }
            let Some(handler) = app_logic.handler.as_ref() else {
                return;
            };
            if let Err(err) = handler.call1(py, (dict,)) {
                record_error(&app_logic.pending_error, err);
            }
        });
    }
    applied
}

/// Which [`quadraui::PlatformServices`] picker a [`DialogRequest`] opens.
enum DialogKind {
    FileOpen,
    FileSave,
    Folder,
}

/// One picker queued by a [`QuiAppActions`] dialog method: the options to
/// open it with and the Python callable that receives the result.
struct DialogRequest {
    kind: DialogKind,
    options: FileDialogOptions,
    on_result: Py<PyAny>,
}

/// Opens every picker [`QuiAppActions::show_folder_dialog`]/
/// [`QuiAppActions::show_file_open_dialog`]/
/// [`QuiAppActions::show_file_save_dialog`] queued, through `backend`'s own
/// [`quadraui::PlatformServices`], and calls each request's `on_result`
/// with the chosen path as a `str`, or `None` on cancel. An exception
/// `on_result` raises is recorded on `app_logic.pending_error`, the same
/// way [`flush_choose_handler_requests`] reports a failing delivery.
///
/// Returns whether any picker was opened.
fn flush_dialog_requests(backend: &mut dyn Backend, app_logic: &mut PyAppLogic) -> bool {
    let mut applied = false;
    loop {
        let request = app_logic.dialog_queue.borrow_mut().pop_front();
        let Some(request) = request else { break };
        applied = true;
        let services = backend.services();
        let chosen = match request.kind {
            DialogKind::FileOpen => services.show_file_open_dialog(request.options),
            DialogKind::FileSave => services.show_file_save_dialog(request.options),
            DialogKind::Folder => services.show_folder_open_dialog(request.options),
        };
        let chosen = chosen.map(|path| path.display().to_string());
        Python::attach(|py| {
            if let Err(err) = request.on_result.call1(py, (chosen,)) {
                record_error(&app_logic.pending_error, err);
            }
        });
    }
    applied
}

/// Upper bound on [`flush_queued_requests`]'s rounds, so a result callback
/// that keeps queuing another request cannot spin one dispatch forever;
/// whatever is still queued past it applies after the next dispatch.
const MAX_FLUSH_ROUNDS: usize = 32;

/// Drains [`flush_deferred_actions`], [`flush_choose_handler_requests`] and
/// [`flush_dialog_requests`] until none of them has anything left, so an
/// action queued by a callback one of them runs (a toast from a picker's
/// `on_result`, say) applies in the same dispatch instead of waiting for
/// the next event. Stops early once an error is pending, so it surfaces
/// from the current `step`/`run` call. Returns whether anything applied.
fn flush_queued_requests(backend: &mut dyn Backend, app_logic: &mut PyAppLogic) -> bool {
    let mut applied = false;
    for _ in 0..MAX_FLUSH_ROUNDS {
        let deferred = flush_deferred_actions(backend, app_logic);
        let handler_choice = flush_choose_handler_requests(backend, app_logic);
        let dialogs = flush_dialog_requests(backend, app_logic);
        if !(deferred || handler_choice || dialogs) {
            break;
        }
        applied = true;
        if app_logic.pending_error.borrow().is_some() {
            break;
        }
    }
    applied
}

/// Maps a queued action's [`DeferredError`] onto this binding's exception
/// taxonomy: a descriptor decode error as its `InvalidDescriptorError`
/// subclass, a backend call as `InternalError`, a service helper through
/// [`service_error_to_py`].
fn deferred_error_to_py(err: DeferredError) -> PyErr {
    match err {
        DeferredError::Decode(err) => decode_error_to_py(err),
        DeferredError::Backend { op, error } => InternalError::new_err(format!("{op}: {error:?}")),
        DeferredError::Service { op, error } => service_error_to_py(op, error),
    }
}

/// Wraps a value that is provably safe to move across [`Python::detach`]'s
/// closure boundary even though it isn't [`Send`].
///
/// `detach` only suspends *this* thread's GIL attachment so other Python
/// threads can run concurrently; it never migrates `T` onto a different OS
/// thread, and the closure given to it runs to completion before `detach`
/// returns — so nothing outside the closure can observe or race the
/// wrapped value while it runs. `run` wraps `&mut QuiApp` (itself
/// `#[pyclass(unsendable)]`, pinned to one Python thread, so no other
/// thread could reach the same instance even if it tried); when built
/// with the `gtk`, `macos`, or `win` feature, `run_native` wraps an owned
/// `(PyAppLogic, RunConfig, ...)` that it has already moved out of its
/// `QuiApp` — in both cases the value lives only on this one thread for
/// the closure's duration.
struct AssertUngil<T>(T);

// SAFETY: see the type's doc comment — `detach` keeps execution on the
// calling OS thread for the closure's whole lifetime, so no concurrent
// access to the wrapped `!Send` value can occur.
unsafe impl<T> Send for AssertUngil<T> {}

/// Decodes a Python `dict` into `T` via `pythonize`, raising
/// `InvalidDescriptorError` on a shape mismatch rather than panicking
/// across the PyO3 boundary.
fn decode<T: serde::de::DeserializeOwned>(what: &str, dict: &Bound<'_, PyDict>) -> PyResult<T> {
    pythonize::depythonize(dict.as_any()).map_err(|err| {
        InvalidDescriptorError::new_err(format!("{what}: invalid descriptor: {err}"))
    })
}

/// The pixel `(width, height)` of one terminal cell this binding reports
/// for a `QUADRAUI_TUI_GRAPHICS=kitty`-forced headless session — there is
/// no real terminal to measure one from, so this is a plausible stand-in
/// (an 8x16 cell, the same value `quadraui`'s own TUI test suite pins),
/// just enough for [`TuiBackend::kitty_graphics`] to resolve `Some` and a
/// test to assert on the resulting placeholder cells.
const FORCED_KITTY_GRAPHICS_CELL_PX: (u16, u16) = (8, 16);

/// Applies the `QUADRAUI_TUI_GRAPHICS` override to `driver`'s headless
/// backend at construction time, mirroring
/// `quadraui::tui::run::run`'s own handling of the same variable for a
/// live terminal (`off` forces [`TuiBackend::kitty_graphics`] to `None`,
/// `kitty` forces it `Some`; any other value, or the variable being
/// unset, leaves [`TuiDriver::new`]'s default — unsupported — alone).
/// This is the hook `quadraui.testing.Harness`-based Python tests use to
/// force the headless backend to report Kitty support without a real
/// terminal: set the environment variable before constructing `QuiApp`,
/// then read it back from [`QuiApp::backend_caps`]'s `"kitty_graphics"`
/// key.
fn apply_kitty_graphics_env_override(driver: &mut TuiDriver<AppHost>) {
    let forced = match std::env::var("QUADRAUI_TUI_GRAPHICS").as_deref() {
        Ok("off") => Some(false),
        Ok("kitty") => Some(true),
        _ => None,
    };
    let Some(forced) = forced else {
        return;
    };
    let backend = driver.parts_mut().0;
    backend.set_kitty_graphics_supported(forced);
    backend.set_kitty_graphics_cell_px(forced.then_some(FORCED_KITTY_GRAPHICS_CELL_PX));
}

#[pymethods]
impl QuiApp {
    /// Creates a new headless app on a `width`x`height` cell grid.
    /// `on_event`, if given, is registered as the event handler — equivalent
    /// to calling `set_handler` right after construction. `render`, if
    /// given, is registered as the render callback — equivalent to calling
    /// `set_render` right after construction.
    ///
    /// `strict`, when true, turns an unrecognised *optional* key on a
    /// render callback's returned descriptor (a misspelt `"cursr"`,
    /// `"focussed"`, ...) into an `InvalidDescriptorError` raised out of
    /// the render that found it, the same way a missing required field
    /// already does. The default (`False`) instead reports it through
    /// `on_unknown_key`, if given — called as `on_unknown_key(key, path)`
    /// at most once per distinct `key` for this app's whole lifetime — and
    /// otherwise decodes unaffected, matching the pre-existing "an unknown
    /// key is silently ignored" behaviour everywhere `on_unknown_key` is
    /// left unset.
    #[new]
    #[pyo3(signature = (width, height, on_event=None, render=None, strict=false, on_unknown_key=None, shell=None))]
    fn new(
        width: u16,
        height: u16,
        on_event: Option<Py<PyAny>>,
        render: Option<Py<PyAny>>,
        strict: bool,
        on_unknown_key: Option<Py<PyAny>>,
        shell: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        if width == 0 || height == 0 {
            return Err(InvalidDimensionsError::new_err(
                "width and height must both be non-zero",
            ));
        }
        let app_logic = PyAppLogic {
            handler: on_event,
            render_callback: render,
            ..PyAppLogic::default()
        };
        app_logic.host.wire_diagnostics.set_strict(strict);
        if let Some(callback) = on_unknown_key {
            let pending_error = app_logic.pending_error.clone();
            app_logic
                .host
                .wire_diagnostics
                .set_hook(move |path: &str, key: &str| {
                    let (key, path) = (key.to_string(), path.to_string());
                    Python::attach(|py| {
                        if let Err(err) = callback.call1(py, (key, path)) {
                            record_error(&pending_error, err);
                        }
                    });
                });
        }
        let host = match shell {
            None => AppHost::Plain(Box::new(app_logic)),
            Some(dict) => {
                let diagnostics = quadraui_binding_core::DecodeDiagnostics::warn();
                diagnostics.set_strict(strict);
                let config = shell_config_from_dict(dict, &diagnostics)?;
                AppHost::Shell(shell_app_logic(ShellContent(app_logic), config))
            }
        };
        let mut driver = TuiDriver::new(host, width, height);
        apply_kitty_graphics_env_override(&mut driver);
        let current_waker = Arc::new(Mutex::new(driver.backend().waker()));
        Ok(QuiApp {
            driver,
            pending_events: VecDeque::new(),
            poisoned: false,
            clipboard: Rc::new(RefCell::new(None)),
            #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
            native_consumed: false,
            current_waker,
            wake_notify: Arc::new(Mutex::new(None)),
        })
    }

    /// Builds a [`QuiShellApp`]: a headless VS Code-style app frame
    /// (activity bar + sidebar + optional bottom-panel tab strip) around
    /// Python-registered content and event handlers, on a `width`x`height`
    /// cell grid.
    ///
    /// `config` is a `dict` decoded into a `quadraui::ShellConfig` by
    /// [`shell_config_from_dict`] — see that function's doc for the
    /// recognized keys. `on_event`, `render_content`, `on_shell_event`,
    /// `on_bottom_panel_event`, and `on_tick`, if given, are registered
    /// exactly as the matching `QuiShellApp.set_*` method would right
    /// after construction.
    ///
    /// `strict`/`on_unknown_key` apply to that one `config` decode, the
    /// same policy [`Self::new`]'s own `strict`/`on_unknown_key` apply to a
    /// render callback's returned descriptor — see that constructor's doc
    /// for the full contract. Unlike `QuiApp::new`, `run_shell` decodes
    /// `config` exactly once, synchronously, during this call, so a hook
    /// raising is surfaced as this call's own `PyResult::Err` rather than
    /// deferred to a later `step`/`run`.
    ///
    /// This is a separate class ([`QuiShellApp`], not a mode switch on this
    /// `QuiApp`) rather than an instance method: a plain `QuiApp` wraps a
    /// fixed `TuiDriver<PyAppLogic>`, and `run_shell` drives a different
    /// `AppLogic` (`quadraui::shell_adapter::ShellAdapter<PyShellApp>`,
    /// erased behind `Box<dyn ErasedShellDriver>` since
    /// `driver_with_shell` returns an unnameable `TuiDriver<impl AppLogic>`)
    /// — there is no shared driver field a mode switch could flip between
    /// the two without turning every existing `QuiApp` method into a
    /// mode-dispatching wrapper.
    ///
    /// Raises `InvalidDimensionsError` if `width`/`height` is zero, or
    /// `InvalidDescriptorError` if `config` doesn't decode (including a
    /// `strict=True` unknown-key rejection).
    #[staticmethod]
    #[pyo3(signature = (
        width,
        height,
        config,
        on_event=None,
        render_content=None,
        on_shell_event=None,
        on_bottom_panel_event=None,
        on_tick=None,
        strict=false,
        on_unknown_key=None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn run_shell(
        width: u16,
        height: u16,
        config: &Bound<'_, PyDict>,
        on_event: Option<Py<PyAny>>,
        render_content: Option<Py<PyAny>>,
        on_shell_event: Option<Py<PyAny>>,
        on_bottom_panel_event: Option<Py<PyAny>>,
        on_tick: Option<Py<PyAny>>,
        strict: bool,
        on_unknown_key: Option<Py<PyAny>>,
    ) -> PyResult<QuiShellApp> {
        if width == 0 || height == 0 {
            return Err(InvalidDimensionsError::new_err(
                "width and height must both be non-zero",
            ));
        }
        let diagnostics = quadraui_binding_core::DecodeDiagnostics::warn();
        diagnostics.set_strict(strict);
        // `config` decodes exactly once, synchronously, right here -- so a
        // hook error is captured into this plain cell and raised directly
        // below, rather than queued in a `ShellState::pending_error` no
        // `QuiShellApp` exists yet to hold.
        let hook_error: Rc<RefCell<Option<PyErr>>> = Rc::new(RefCell::new(None));
        if let Some(callback) = on_unknown_key {
            let hook_error = hook_error.clone();
            diagnostics.set_hook(move |path: &str, key: &str| {
                let (key, path) = (key.to_string(), path.to_string());
                Python::attach(|py| {
                    if let Err(err) = callback.call1(py, (key, path)) {
                        record_error(&hook_error, err);
                    }
                });
            });
        }
        let shell_config = shell_config_from_dict(config, &diagnostics)?;
        if let Some(err) = hook_error.borrow_mut().take() {
            return Err(err);
        }
        let state = Rc::new(RefCell::new(ShellState {
            handler: on_event,
            on_tick,
            render_content,
            on_shell_event,
            on_bottom_panel_event,
            pending_error: None,
        }));
        let app = PyShellApp {
            state: state.clone(),
        };
        let driver = driver_with_shell(app, shell_config, width, height);
        Ok(QuiShellApp {
            driver: Box::new(driver),
            state,
            pending_events: VecDeque::new(),
            poisoned: false,
        })
    }

    /// Registers `handler` as the callable invoked (with the pythonized
    /// event payload) for every event drained by `step`/`run`. Replaces any
    /// previously registered handler.
    fn set_handler(&mut self, handler: Py<PyAny>) {
        self.driver.app_mut().logic_mut().handler = Some(handler);
    }

    /// Registers `handler` as the no-argument callable invoked by
    /// `step`/`run` whenever it advances with no event queued. Replaces any
    /// previously registered tick handler.
    fn set_tick_handler(&mut self, handler: Py<PyAny>) {
        self.driver.app_mut().logic_mut().on_tick = Some(handler);
    }

    /// Registers `callback` as the no-argument render callback invoked once
    /// per frame. It must return a `dict` mapping slot names ("button",
    /// "text_display", "list", "tree", "data_table", "tab_bar") to a
    /// descriptor `dict` (or `None`/omitted to draw nothing in that slot),
    /// and must not call back into this `QuiApp` — it only returns data.
    /// Replaces any previously registered render callback.
    fn set_render(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().render_callback = Some(callback);
    }

    /// Registers `callback` as the render callback of the shell's title bar:
    /// a layout tree painted into the title-bar bounds. Needs
    /// `has_title_bar` in the shell config.
    fn set_title_bar_render(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().title_bar_callback = Some(callback);
    }

    /// Registers `callback` as the render callback of the shell's status
    /// bar: a layout tree painted into the status-bar bounds. Needs
    /// `has_status_bar` in the shell config.
    fn set_status_bar_render(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().status_bar_callback = Some(callback);
    }

    /// A handle for changing the shell from app code: show or hide the
    /// sidebar and bottom panel, switch the sidebar panel or bottom-panel
    /// tab. Safe to call from any callback (like `actions()` it only
    /// queues); the shell applies the changes at its next event or tick.
    fn shell_control(&self) -> QuiShellControl {
        QuiShellControl(self.driver.app().logic().shell_requests.clone())
    }

    /// Registers `callback` as the render callback of the shell sidebar's
    /// panel content: it returns a layout tree painted into the sidebar
    /// body. Only painted on an app built with `shell=`.
    fn set_sidebar_render(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().sidebar_callback = Some(callback);
    }

    /// Registers `callback` as the render callback of the shell bottom
    /// panel's active tab: a layout tree painted under the tab strip.
    fn set_bottom_panel_render(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().bottom_panel_callback = Some(callback);
    }

    /// Registers `callback` for the shell's `ShellEvent`s (the pythonized
    /// event is its one argument). Only fires on an app built with `shell=`.
    fn set_on_shell_event(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().on_shell_event = Some(callback);
    }

    /// Registers `callback` for the shell bottom panel's
    /// `BottomPanelEvent`s.
    fn set_on_bottom_panel_event(&mut self, callback: Py<PyAny>) {
        self.driver.app_mut().logic_mut().on_bottom_panel_event = Some(callback);
    }

    /// Sets this app's unknown-optional-wire-key policy for every
    /// subsequent render: `True` turns an unrecognised *optional* key on a
    /// render callback's returned descriptor (a misspelt `"cursr"`,
    /// `"focussed"`, ...) into an `InvalidDescriptorError` raised out of
    /// the render that found it, the same way a missing required field
    /// already does. `False` (the default set by `__init__`'s own
    /// `strict` argument unless overridden) instead reports it through
    /// `set_on_unknown_key`'s registered callback, if any, and otherwise
    /// decodes unaffected. Takes effect immediately, including for a
    /// `QuiApp` already mid-`run`/`step`.
    fn set_strict(&mut self, strict: bool) {
        self.driver
            .app_mut()
            .logic_mut()
            .host
            .wire_diagnostics
            .set_strict(strict);
    }

    /// Registers `callback` as this app's unknown-optional-wire-key
    /// reporting hook: called as `callback(key, path)` at most once per
    /// distinct `key` for this app's whole lifetime, whenever a render
    /// callback's returned descriptor carries one and `set_strict` hasn't
    /// turned that into a raised error instead. Replaces any previously
    /// registered hook, including the one `__init__`'s `on_unknown_key`
    /// argument may have registered.
    fn set_on_unknown_key(&mut self, callback: Py<PyAny>) {
        let pending_error = self.driver.app().logic().pending_error.clone();
        self.driver
            .app_mut()
            .logic_mut()
            .host
            .wire_diagnostics
            .set_hook(move |path: &str, key: &str| {
                let (key, path) = (key.to_string(), path.to_string());
                Python::attach(|py| {
                    if let Err(err) = callback.call1(py, (key, path)) {
                        record_error(&pending_error, err);
                    }
                });
            });
    }

    /// Decodes `descriptor` into a `UiEvent` and queues it for the next
    /// `step`/`run` call. Raises `ValueError` on a shape mismatch.
    fn push_event(&mut self, descriptor: &Bound<'_, PyDict>) -> PyResult<()> {
        let event: UiEvent = decode("push_event", descriptor)?;
        self.pending_events.push_back(event);
        Ok(())
    }

    /// Queues a synthetic `KeyPressed` event for the character with Unicode
    /// code point `ch`, no modifiers held, not a repeat. Raises
    /// `InvalidCharError` if `ch` isn't a valid Unicode scalar value.
    fn push_key_event(&mut self, ch: u32) -> PyResult<()> {
        let ch = char::from_u32(ch).ok_or_else(|| {
            InvalidCharError::new_err(format!("invalid Unicode code point: {ch}"))
        })?;
        self.pending_events.push_back(key_pressed_event(ch));
        Ok(())
    }

    /// Returns a [`QuiAppWaker`] handle: a thread-safe, `Send + Sync`
    /// object a **background thread** (a worker thread, an asyncio event
    /// loop running elsewhere, a subprocess-watcher thread, a timer) can
    /// call `post`/`wake` on to deliver a value back into this app's event
    /// stream, waking whichever loop currently owns it so the value is
    /// observed promptly rather than only on the next unrelated event or
    /// tick.
    ///
    /// Unlike `QuiApp` itself (`#[pyclass(unsendable)]`, pinned to the
    /// thread that created it), the returned handle is safe to hand to
    /// another Python thread — that is the entire point of this method:
    /// `QuiApp`'s own methods can't be called cross-thread at all, so
    /// event injection from off-thread has to go through a separate,
    /// `Send`-safe object instead. Call this once up front and share the
    /// result with the background thread (e.g. pass it as a `threading.Thread`
    /// constructor argument) rather than trying to call it from that
    /// thread, which would hit the same cross-thread restriction `QuiApp`
    /// itself has.
    ///
    /// Raises `PoisonedError` on a poisoned app (an earlier caught panic —
    /// see [`QuiApp::guarded`]) rather than handing out a handle anyway:
    /// every other `QuiApp` method routes through `guarded`, which already
    /// refuses a poisoned app, and this is the one direct `&self` read of
    /// `current_waker` that would otherwise skip that check — a handle
    /// obtained from it would silently post into whatever queue
    /// `current_waker` last pointed at, with nothing left running to drain
    /// it.
    fn waker(&self) -> PyResult<QuiAppWaker> {
        if self.poisoned {
            return Err(PoisonedError::new_err(
                "this QuiApp is poisoned by an earlier caught panic and can no longer be used",
            ));
        }
        Ok(QuiAppWaker(
            self.current_waker.clone(),
            self.wake_notify.clone(),
        ))
    }

    /// Registers `callback` (a plain, no-argument callable) as the notifier
    /// [`fire_wake_notify`] fires every time a handle this app's
    /// [`Self::waker`] has ever returned delivers a `post`/`wake`/
    /// `post_after`/`wake_after`, from whatever thread that happened on.
    /// `quadraui.aio.run` arms this once per run with a callback that wakes
    /// its own asyncio loop (via `loop.call_soon_threadsafe`), so a
    /// background thread's delivery is observed promptly instead of only
    /// on that run's own fallback poll interval — see `quadraui/aio.py`'s
    /// module doc for the full story, including why real OS/terminal input
    /// still needs that fallback poll.
    ///
    /// Replaces any callback a previous call armed; there is only ever one
    /// slot. Does not raise `PoisonedError` on a poisoned app — unlike
    /// [`Self::waker`], there is no live state here to read, just a cell to
    /// overwrite.
    fn arm_wake_notify(&self, callback: Py<PyAny>) {
        *self.wake_notify.lock().unwrap_or_else(|e| e.into_inner()) = Some(callback);
    }

    /// Clears whatever callback [`Self::arm_wake_notify`] last registered,
    /// if any — a harmless no-op if none is armed.
    fn disarm_wake_notify(&self) {
        *self.wake_notify.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Returns a [`QuiAppActions`] handle: an object a registered event
    /// handler can call `show_overlay`/`dismiss_overlay`/`send_notification`/
    /// `open_path`/
    /// `reveal_in_file_manager`/`move_to_trash`/`restore_from_trash`/
    /// `clipboard_write_text`/`clipboard_read_file_list`/
    /// `clipboard_write_file_list` on instead of this `QuiApp` itself,
    /// since the handler already holds this app's one mutable borrow for
    /// the whole dispatch that invoked it and a direct call on `self` from
    /// there raises "already borrowed" — see [`QuiAppActions`]'s own doc
    /// for the full story and [`flush_deferred_actions`] for when and how
    /// a queued action is actually applied. The clipboard methods are the
    /// one exception: they apply immediately rather than through that
    /// queue — see [`QuiAppActions::clipboard_write_text`]'s own doc for
    /// why that is still sound.
    ///
    /// Call this once up front, same restriction [`Self::waker`]'s own doc
    /// gives for the same reason: `QuiApp` is `unsendable` and blocks the
    /// calling thread for the whole of `run_tui`/`run_native`, so there is
    /// no reachable way to call this *during* either — only before.
    ///
    /// Raises `PoisonedError` on a poisoned app, mirroring [`Self::waker`].
    fn actions(&self) -> PyResult<QuiAppActions> {
        if self.poisoned {
            return Err(PoisonedError::new_err(
                "this QuiApp is poisoned by an earlier caught panic and can no longer be used",
            ));
        }
        Ok(QuiAppActions {
            queue: self.driver.app().logic().deferred_actions.clone(),
            clipboard: self.clipboard.clone(),
            choose_handler_queue: self.driver.app().logic().choose_handler_queue.clone(),
            dialog_queue: self.driver.app().logic().dialog_queue.clone(),
            pending_exit: self.driver.app().logic().pending_exit.clone(),
        })
    }

    /// Resizes the underlying cell grid to `width`x`height`.
    fn resize(&mut self, width: u16, height: u16) -> PyResult<()> {
        if width == 0 || height == 0 {
            return Err(InvalidDimensionsError::new_err(
                "width and height must both be non-zero",
            ));
        }
        self.guarded(|app| {
            app.driver.resize(width, height);
            Ok(())
        })
    }

    /// Advances the runner by one step: dispatches the oldest event queued
    /// by `push_event`/`push_key_event`, or — if none is queued — drains and
    /// dispatches every value a [`QuiAppWaker::post`]/`::wake` call delivered
    /// since the last step as a `{"User": value}` event, then ticks if
    /// still nothing was dispatched. A `push_event`/`push_key_event` call
    /// always takes priority over a pending `post`/`wake`, so a steady
    /// stream of pushed events can delay (but never drop) a posted value.
    /// With nothing queued and nothing posted, this also renders once
    /// after the tick — [`quadraui_binding_core::step_driver`]'s own doc
    /// has the full rationale and cost tradeoff — so a `render` callback
    /// that raises (e.g. on a malformed descriptor) can surface that error
    /// from this call too, not only from an explicit `screen`/
    /// `screen_contains` or a redraw-requesting event/tick. Returns `True`
    /// if the app is still running afterwards, `False` once it has
    /// exited. Re-raises whatever exception a registered handler/tick/
    /// render callback raised while handling this step.
    fn step(&mut self) -> PyResult<bool> {
        self.guarded(|app| app.step_once())
    }

    /// Runs up to `max_steps` steps (default 1), releasing the GIL for the
    /// duration of the Rust loop and re-acquiring it only for each
    /// individual handler/tick callback. Each step follows the same
    /// queued-event / posted-`User`-event / tick order as [`QuiApp::step`].
    /// Stops early once the app exits. Returns `True` if still running
    /// afterwards, `False` once exited. Re-raises whatever exception a
    /// registered handler/tick callback raised during any step.
    #[pyo3(signature = (max_steps=1))]
    fn run(&mut self, py: Python<'_>, max_steps: u32) -> PyResult<bool> {
        let steps = max_steps.max(1);
        let wrapped = AssertUngil(self);
        py.detach(move || {
            let app = wrapped;
            let mut running = true;
            for _ in 0..steps {
                running = app.0.guarded(|app| app.step_once())?;
                if !running {
                    break;
                }
            }
            Ok(running)
        })
    }

    /// Opens a real OS window (via `quadraui::gtk::GtkRunner` on the `gtk`
    /// feature, `quadraui::macos::MacRunner` on the `macos` feature,
    /// `quadraui::win::WinRunner` on the `win` feature) showing this app's
    /// current descriptors, and blocks the calling thread until that window
    /// closes. `title`, if given, overrides the generic default window title
    /// on all three backends. `app_id` and `icon_name` set the window's
    /// `gio::Application` id and icon on GTK, falling back to `RunConfig`'s
    /// own defaults when omitted; `single_instance` defaults to `False` on
    /// GTK, which sets `ApplicationFlags::NON_UNIQUE` so a concurrent second
    /// `run_native()` call — or any other quadraui `gtk_*` process sharing
    /// this `app_id` — always gets its own window. Passing `True` only drops
    /// that flag; unlike `quadraui::gtk::run`/`run_with`, `GtkRunner` (what
    /// `run_native` is built on) never wires `Application::connect_open` and
    /// never calls `Application::run()`, so there is no argv/open forwarding
    /// here for GLib's own D-Bus dedup to deliver to — a second launch
    /// sharing this `app_id` with `single_instance=True` is absorbed by the
    /// first instance with no window and no event, not GTK's usual "bring
    /// the existing window forward" behaviour. `MacRunner` has no
    /// `gio::Application`-style id or single-instance concept, and no
    /// equivalent of GTK's `icon_name` — its icon comes from `icon` (see
    /// below) — so on the `macos` feature (with `gtk` not also
    /// enabled) `app_id`, `icon_name` and `single_instance` are accepted but
    /// silently ignored. `WinRunner` is in the same position as
    /// `MacRunner` here, for a different reason: `RunConfig::single_instance`
    /// is only ever read by the blocking, process-owning `win::run::run`
    /// (which creates a `CreateMutexW` guard and forwards a second launch's
    /// `argv` to the first instance's window via `WM_COPYDATA`), not by
    /// `WinRunner::new_with`, the runner `run_native` is built on — so on
    /// the `win` feature (with neither `gtk` nor `macos` also enabled)
    /// `app_id`, `icon_name` and `single_instance` are all accepted but
    /// silently ignored, same as on `macos`. Only present when
    /// this extension is built with the `gtk`, `macos`, or `win` feature; if
    /// more than one is enabled in the same build, `gtk` wins over `macos`,
    /// and both win over `win` — the branches below never run for whichever
    /// features lose that precedence.
    ///
    /// `client_side_titlebar` (default `False`) opts into
    /// `quadraui::macos::RunConfig::client_side_titlebar` on the `macos`
    /// feature: the window's content extends under a transparent title
    /// bar, with AppKit's native traffic lights still floating over its
    /// leading edge — query [`Self::titlebar_control_inset`] for the
    /// region they occupy. On the `win` feature it opts into
    /// `quadraui::win::RunConfig::custom_caption` instead: `WM_NCCALCSIZE`
    /// stops reserving the native caption band, so a leaf wrapped in a
    /// render callback's `"title_bar"` key paints all the way to the
    /// window's top edge, and empty space in that leaf drags/maximizes
    /// the window the same way a real titlebar does (via `WinBackend`'s
    /// `WM_NCHITTEST` reclassification). With it left `False` (the
    /// default), Windows keeps its native caption exactly as before, the
    /// same as never having set it at all. GTK's runner has no
    /// client-side-titlebar mode at all, so on the `gtk` feature the flag
    /// is accepted and silently ignored, the same way `app_id`,
    /// `icon_name` and `single_instance` are on `macos`.
    ///
    /// Raises `NativeAlreadyRunError` if this `QuiApp` already ran
    /// `run_native` once before — see that exception's doc for why a
    /// second call can't just open another window. Raises `NoDisplayError`
    /// on the `gtk` feature if no display is reachable (no
    /// `DISPLAY`/`WAYLAND_DISPLAY`) instead of letting GTK's own init path
    /// fail in a way this binding can't catch. Raises `NotOnMainThreadError`
    /// on the `macos` feature if there is no main thread available to open a
    /// window on (AppKit only runs on the thread the interpreter started
    /// on, which this binding can't know in advance until it checks)
    /// instead of letting `MacRunner::new_with`'s own `expect()` panic.
    /// Raises `InvalidAppIdError` on the `gtk` feature if `app_id` is given
    /// but is not a syntactically valid `GApplication` id, instead of
    /// letting GLib's own assertion trip an uncatchable `GLib-GIO-CRITICAL`
    /// once it reaches `Application::builder()`. Raises `InternalError` if
    /// this extension was built with the `macos` feature for a non-Apple
    /// `target_os`, or with the `win` feature for a non-Windows `target_os`
    /// — a build/platform mismatch no thread or argument the caller picks
    /// can satisfy, since there is no `quadraui::macos`/`quadraui::win`
    /// runner compiled into such a build at all. Also raises `InternalError`
    /// on the `win` feature if `WinRunner::new_with`/`pump` itself reports a
    /// Win32 failure (e.g. window-class registration) — wrapping whatever
    /// `windows::core::Error` message it carries, since there is no more
    /// specific exception this binding can distinguish it into up front the
    /// way the `gtk`/`macos` preflight checks above can.
    ///
    /// `icon` is the app's own icon as an [`ImageSource`] dict — the same
    /// shape `set_tray_icon` takes: `{"Bytes": png_bytes}` or
    /// `{"Path": "/path/to/icon.png"}` (PNG, JPEG or SVG). On `macos` it
    /// becomes the application icon (`macos::RunConfig::with_app_icon`:
    /// Dock, Cmd-Tab); on `win` the window icon
    /// (`win::RunConfig::with_app_icon`: taskbar, Alt-Tab, title bar); on
    /// `gtk` the window icon (`gtk::RunConfig::with_window_icon`), taking
    /// precedence over `icon_name`. Without it a pip-installed app shows
    /// the Python interpreter's icon on macOS and Windows. A dict that is
    /// not an `ImageSource` raises `InvalidDescriptorError` before any
    /// window opens; an image the backend can't decode leaves the default
    /// icon in place.
    ///
    /// On GTK the window icon is not what a GNOME Shell or KDE dock and
    /// taskbar show. They match the window's `app_id` (the Wayland app id,
    /// X11 `WM_CLASS`) to an installed desktop entry named
    /// `<app_id>.desktop` — e.g. `~/.local/share/applications/
    /// org.example.MyApp.desktop` for `app_id="org.example.MyApp"` — and
    /// show its `Icon=` key, which names an icon installed in a theme
    /// (`~/.local/share/icons/hicolor/256x256/apps/org.example.MyApp.png`
    /// for `Icon=org.example.MyApp`). That entry needs at least `[Desktop
    /// Entry]`, `Type=Application`, `Name=`, `Exec=` and `Icon=`; adding
    /// `StartupWMClass=<app_id>` helps X11 docks that match on
    /// `WM_CLASS`. With no matching entry the dock shows a generic icon,
    /// whatever `icon`/`icon_name` say. `icon_name` names such a themed
    /// icon directly for the window.
    ///
    /// `width` and `height` set the window's starting size in DIPs on GTK
    /// (`gtk::RunConfig::with_initial_size`) and on Windows
    /// (`win::RunConfig::with_initial_size`); both must be given, a zero
    /// in either is ignored, and leaving them out keeps the default size.
    /// The `macos` build accepts and ignores them.
    ///
    /// On GTK this routes through `GtkRunner` rather than
    /// `quadraui::gtk::run`/`run_with`, which own the whole process and
    /// parse the real `argv` — wrong for an embedded interpreter, since
    /// that argv is whatever Python itself was launched with (`python
    /// demo.py`, `python -m demo`, `pytest ...`, ...), not a
    /// `gio::Application`-shaped argument list, and the first positional
    /// argument isn't a file to `open`. `GtkRunner` calls `activate`
    /// directly with no argv parsing and deliberately doesn't wire
    /// `connect_open`.
    ///
    /// `WinRunner` has no equivalent of that GTK argv-avoidance: its
    /// `create_window` (which `WinRunner::new_with` calls) unconditionally
    /// reads the real process `argv` (skipping `argv[0]`) and, if
    /// non-empty, dispatches it as `UiEvent::OpenRequested` into the
    /// handler the moment the window is created — independent of
    /// `single_instance`. Under `run_native`, that argv belongs to the
    /// host Python interpreter, not this app, so `python demo.py` (or
    /// `python -m demo`, `pytest ...`, ...) delivers `OpenRequested {
    /// files: ["demo.py"] }` (or similar) to the registered handler on
    /// the `win` feature as soon as the window opens, with no way for a
    /// caller to suppress it. A handler that tolerates an unrecognised
    /// event (returning `None`/`False` without raising) is unaffected;
    /// one that raises on it will see the window open and immediately
    /// close, with `run_native()` re-raising that exception once the
    /// pump loop below notices — on Windows only.
    ///
    /// Moves this app's whole [`PyAppLogic`] — every inserted descriptor
    /// plus both registered handlers — out of the headless driver this
    /// `QuiApp` wraps, wraps it in [`NativeAppLogic`] (so closing the
    /// window from the OS always works, even with no handler registered —
    /// see that type's doc), and hands it to the native runner by value.
    /// The GIL is released for the duration of each bounded wait inside
    /// the pump loop (mirroring [`Self::run`]'s `py.detach`), with a
    /// `py.check_signals()` call between waits so a Ctrl-C at the
    /// controlling terminal still raises `KeyboardInterrupt` promptly
    /// instead of only being noticed once the window closes on its own.
    /// Window construction itself — `GtkRunner::new_with`'s GTK/GApplication
    /// registration and display round trips, `WinRunner::new_with`'s
    /// `create_window` — runs with the GIL still held, before that release:
    /// a deliberate trade for being able to read the live backend's waker
    /// (`GtkRunner::waker()`, or the one `setup` stashes into
    /// `PyAppLogic::captured_waker` on `macos`/`win`) back out and swap it
    /// onto this `QuiApp`'s shared waker before the pump loop starts, at
    /// the cost of blocking every other Python thread for the window's
    /// open latency.
    /// On GTK, when that happens, `GtkRunner::request_exit()` tears the
    /// window down before the loop returns, so a Ctrl-C closes the window
    /// rather than leaving it open with a dead event loop behind it;
    /// `MacRunner` has no equivalent teardown call, so on macOS a Ctrl-C
    /// simply stops the pump loop and lets `runner` drop, leaving the
    /// window itself open until the process exits. `WinRunner` falls
    /// between the two: it has no `request_exit()` either, so a Ctrl-C on
    /// Windows also just stops the pump loop and lets `runner` drop — but
    /// its `Drop` impl calls `DestroyWindow` for a window that's still
    /// open, so the window still closes, just as a side effect of the drop
    /// rather than an explicit teardown call before it. `handle`/`tick`
    /// re-acquire the GIL per callback via `Python::attach`, exactly as
    /// they do for the headless path.
    ///
    /// A `Reaction::Exit` returned for any event other than `WindowClose`
    /// (e.g. a handler raising, or explicitly asking to exit, in response
    /// to a key press) returns control to this call on every backend.
    /// `GtkRunner::request_exit()` closes the window and returns control
    /// directly. On macOS, [`NativeAppLogic`] intercepts that `Reaction::Exit`
    /// before it would otherwise reach `apply_reaction`'s own `Exit` branch
    /// (which calls `[NSApp terminate:]` and would end the whole OS process),
    /// swaps it for `Reaction::Continue`, and flags the pump loop below to
    /// break on its next iteration — so the window is left open (same as a
    /// Ctrl-C, above) rather than torn down, but `run_native` still returns
    /// and any pending exception is still re-raised. On the `win` feature no
    /// such interception is needed: `win::run::dispatch_with`/`tick` already
    /// call `DestroyWindow` directly for *any* `Reaction::Exit`, the same way
    /// GTK's own `apply_reaction` does, so the window closes and
    /// `WinRunner::pump` reports `StepOutcome::Exited` on the very next call,
    /// breaking the loop below with no extra flag required. `WindowClose`
    /// closes the window on every backend by default — with no handler
    /// registered at all, or with one registered that returns `None`
    /// (no explicit `return`, the common case for a handler with no
    /// opinion about closing) or `False`. Only an explicit `return True`
    /// vetoes the close and leaves the window open, e.g. to show an
    /// "unsaved changes?" prompt and let the user decide — see
    /// [`NativeAppLogic`]'s own doc and
    /// [`reaction_from_window_close_return`].
    ///
    /// That `WindowClose` case returning control to Python (rather than
    /// AppKit terminating the interpreter) is a *timing* property worth
    /// stating outright: `MacRunner::run_one` reads the latch
    /// `windowWillClose:` sets and reports `StepOutcome::Exited`
    /// synchronously, within the same pump call, so the loop below breaks
    /// before AppKit's deferred
    /// `applicationShouldTerminateAfterLastWindowClosed:` →
    /// `applicationShouldTerminate:` → `NSApplicationTerminateReply`
    /// sequence gets a chance to run. Closing the window from the
    /// titlebar on macOS is therefore the load-bearing manual check for
    /// this binding: if that ordering ever changed, `run_native` would
    /// take the interpreter down with the window instead of returning.
    ///
    /// After the window closes, the headless driver is left holding an
    /// empty `PyAppLogic` (nothing to hand back — the native runner owned
    /// the one this call moved out for as long as the window was open):
    /// `step`/`run`/`screen` still work, they just have nothing left to
    /// paint or dispatch to until the caller inserts descriptors/handlers
    /// again, and a further `run_native` call raises `NativeAlreadyRunError`.
    /// Re-raises whatever exception a registered handler/tick callback
    /// raised while the window was open, or a `KeyboardInterrupt` from a
    /// Ctrl-C the pump loop observed.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    #[pyo3(signature = (
        title=None,
        app_id=None,
        icon_name=None,
        single_instance=false,
        client_side_titlebar=false,
        width=None,
        height=None,
        icon=None
    ))]
    #[allow(clippy::too_many_arguments)]
    fn run_native(
        &mut self,
        py: Python<'_>,
        title: Option<String>,
        app_id: Option<String>,
        icon_name: Option<String>,
        single_instance: bool,
        client_side_titlebar: bool,
        width: Option<u32>,
        height: Option<u32>,
        icon: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        // Decoded before anything else so a malformed `icon` raises the
        // same way on every backend, display or not.
        let icon: Option<ImageSource> = icon
            .filter(|icon| !icon.is_none())
            .map(|icon| {
                pythonize::depythonize(icon).map_err(|err| {
                    InvalidDescriptorError::new_err(format!("run_native: invalid icon: {err}"))
                })
            })
            .transpose()?;
        // Only the macOS runner has an initial-size option so far.
        #[cfg(not(feature = "macos"))]
        let _ = (width, height);
        self.guarded(|app| {
            if app.native_consumed {
                return Err(NativeAlreadyRunError::new_err(
                    "run_native already ran once on this QuiApp; its handlers and \
                    descriptors were moved into the window that call opened, so \
                    there is nothing left for a second call to show",
                ));
            }

            #[cfg(feature = "gtk")]
            {
                // `GtkRunner` has no client-side-titlebar mode; accepted
                // for signature parity with the `macos` build and
                // silently ignored here.
                let _ = client_side_titlebar;
                if !quadraui::gtk::display_available() {
                    return Err(NoDisplayError::new_err(
                        "run_native found no display to open a window on (no \
                        DISPLAY/WAYLAND_DISPLAY)",
                    ));
                }
                if let Some(app_id) = &app_id {
                    if !quadraui::gtk::app_id_is_valid(app_id) {
                        return Err(InvalidAppIdError::new_err(format!(
                            "run_native's app_id {app_id:?} is not a valid GApplication id \
                            (see https://developer.gnome.org/documentation/tutorials/application-id.html)"
                        )));
                    }
                }
                app.native_consumed = true;

                let app_logic = std::mem::take(app.driver.app_mut());
                // Cloned twice: `native_error` stays outside the `detach`
                // closure for the caller to read back once the window closes;
                // `loop_error` is the clone the loop itself writes a
                // `check_signals()` failure into — both are the same
                // `Rc<RefCell<_>>` cell underneath, so either write is visible
                // through either handle.
                let native_error = app_logic.logic().pending_error.clone();
                let loop_error = app_logic.logic().pending_error.clone();
                // `RunConfig::new` for the fields with a documented default
                // (`app_id`/`title`), builder calls for the rest, rather than
                // mixing direct field writes on a `default()` value with
                // builder calls on the same `config`.
                let defaults = quadraui::gtk::RunConfig::default();
                let mut config = quadraui::gtk::RunConfig::new(
                    app_id.unwrap_or(defaults.app_id),
                    title.unwrap_or(defaults.title),
                );
                if let Some(icon_name) = icon_name {
                    config = config.with_icon_name(icon_name);
                }
                if let Some(icon) = icon {
                    config = config.with_window_icon(icon);
                }
                config = config.with_single_instance(single_instance);
                // Both dimensions or neither: a lone `width`/`height` has
                // no size to pair with, so the window keeps its default.
                // A zero dimension is ignored by `with_initial_size` itself.
                if let (Some(width), Some(height)) = (width, height) {
                    config = config.with_initial_size(width, height);
                }
                // Built before `py.detach` below (not inside its closure)
                // specifically so this call can read `runner.waker()` and
                // swap it onto `app.current_waker` for the pump loop's
                // whole duration — a `QuiAppWaker` obtained before, during,
                // or after this call then wakes the real GTK loop promptly
                // instead of queuing into the dormant headless driver's
                // backend. Mirrors `run_tui`'s own swap; see
                // `RestoreWakerOnDrop`'s doc for why it, not a bare
                // post-loop write-back, restores the previous waker.
                let runner =
                    quadraui::gtk::GtkRunner::new_with(NativeAppLogic { inner: app_logic }, config);
                let previous_waker = std::mem::replace(
                    &mut *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()),
                    runner.waker(),
                );
                let _restore_waker = RestoreWakerOnDrop {
                    current_waker: &app.current_waker,
                    previous: Some(previous_waker),
                };
                let wrapped = AssertUngil((runner, loop_error));
                py.detach(move || {
                    // Bind the whole `wrapped` first so the closure captures the
                    // `AssertUngil`-wrapped value itself rather than `wrapped.0`
                    // directly — 2021-edition disjoint capture would otherwise
                    // capture just the field, which isn't `Send` on its own and
                    // defeats the point of the wrapper.
                    let wrapped = wrapped;
                    let (mut runner, loop_error) = wrapped.0;
                    let poll_interval = std::time::Duration::from_millis(50);
                    loop {
                        if runner.pump(poll_interval) == quadraui::gtk::StepOutcome::Exited {
                            break;
                        }
                        // A render callback invoked by this `pump` may have
                        // recorded an unrecoverable error; nothing else is
                        // polling `loop_error` while the GIL is detached, so
                        // stop driving the window now instead of looping on
                        // a broken app until some other exit condition fires.
                        if loop_error.borrow().is_some() {
                            runner.request_exit();
                            runner.step();
                            break;
                        }
                        // Re-acquiring the GIL here, even briefly, is what lets
                        // CPython's pending-signal check run — with no
                        // handler/tick ever called (e.g. a window just sitting
                        // open with no events), control otherwise never
                        // returns to Python at all for the whole native loop,
                        // and a Ctrl-C would go unnoticed until the window
                        // closes some other way.
                        if let Err(err) = Python::attach(|py| py.check_signals()) {
                            record_error(&loop_error, err);
                            runner.request_exit();
                            // `request_exit` only calls `window.destroy()`; one
                            // more non-blocking pass lets the main context
                            // actually process that destroy (and whatever
                            // `destroy`-signal/idle follow-up it queues) before
                            // this loop exits and `runner` drops, rather than
                            // leaving it to whatever GLib does on an
                            // already-abandoned `MainContext`.
                            runner.step();
                            break;
                        }
                    }
                });
                drop(_restore_waker);
                if let Some(err) = native_error.borrow_mut().take() {
                    return Err(err);
                }
                Ok(())
            }

            #[cfg(all(feature = "macos", target_os = "macos", not(feature = "gtk")))]
            {
                // `app_id`/`icon_name`/`single_instance` have no macOS
                // analog; accepted for signature parity with the `gtk`
                // build and silently ignored here. `icon` is the
                // application icon (Dock, Cmd-Tab) instead.
                let _ = (&app_id, &icon_name, single_instance);

                // `MacBootstrap`/`MacRunner::new_with` call
                // `MainThreadMarker::new().expect(...)`, which panics off
                // the main thread instead of degrading gracefully — check
                // first so a wrong-thread call raises `NotOnMainThreadError`
                // instead of aborting the whole process.
                if objc2::MainThreadMarker::new().is_none() {
                    return Err(NotOnMainThreadError::new_err(
                        "run_native must be called from the main thread to open a \
                        window on macOS",
                    ));
                }

                app.native_consumed = true;

                let app_logic = std::mem::take(app.driver.app_mut());
                let native_error = app_logic.logic().pending_error.clone();
                let loop_error = app_logic.logic().pending_error.clone();
                // Cloned before `MacRunner::new_with` moves `app_logic`
                // itself — the same `Rc` `app_logic.setup()` writes into,
                // synchronously, inside that call (see
                // `PyAppLogic::captured_waker`'s own doc). `take()` right
                // after reads back the one `Backend::waker` this live
                // session's `MacBackend` will ever hand out, since nothing
                // outside `MacRunner` can reach it again once this call
                // returns.
                let captured_waker = app_logic.logic().captured_waker.clone();
                let mut config = quadraui::macos::RunConfig::new(
                    title.unwrap_or(quadraui::macos::RunConfig::default().title),
                )
                .with_client_side_titlebar(client_side_titlebar)
                .with_initial_size(width.unwrap_or(0), height.unwrap_or(0));
                if let Some(icon) = icon {
                    config = config.with_app_icon(icon);
                }
                // Built before `py.detach` below (not inside its closure)
                // specifically so this call can read `captured_waker` back
                // and swap it onto `app.current_waker` for the pump loop's
                // whole duration — mirrors the `gtk` arm's own
                // `runner.waker()` swap above; see `RestoreWakerOnDrop`'s
                // doc for why it, not a bare post-loop write-back, restores
                // the previous waker.
                let exit_requested = Rc::new(Cell::new(false));
                let runner = quadraui::macos::MacRunner::new_with(
                    NativeAppLogic {
                        inner: app_logic,
                        exit_requested: exit_requested.clone(),
                    },
                    config,
                );
                let previous_waker = captured_waker.take().map(|waker| {
                    std::mem::replace(
                        &mut *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()),
                        waker,
                    )
                });
                let _restore_waker = previous_waker.map(|previous| RestoreWakerOnDrop {
                    current_waker: &app.current_waker,
                    previous: Some(previous),
                });
                // `exit_requested` is bundled into the same `AssertUngil`
                // tuple as `runner`/`loop_error` rather than captured
                // directly: it is an `Rc<Cell<bool>>`, which is neither
                // `Send` nor `Sync`, so a bare capture would make this
                // closure not `Send` and therefore not `Ungil` (the trait
                // `Python::detach` requires with the `nightly` feature off,
                // which is this crate's only configuration) — an `E0277` on
                // every build of this arm. `loop_error`'s own doc on this
                // wrapper, two arms up, is the precedent.
                let wrapped = AssertUngil((runner, loop_error, exit_requested));
                py.detach(move || {
                    let wrapped = wrapped;
                    let (mut runner, loop_error, exit_requested) = wrapped.0;
                    let poll_interval = std::time::Duration::from_millis(50);
                    loop {
                        if runner.pump(poll_interval) == quadraui::macos::StepOutcome::Exited {
                            break;
                        }
                        if exit_requested.get() {
                            break;
                        }
                        // A render callback invoked by this `pump` may have
                        // recorded an unrecoverable error; stop pumping now
                        // rather than looping on a broken app.
                        if loop_error.borrow().is_some() {
                            break;
                        }
                        // Same signal-check discipline as the `gtk` loop
                        // above. `MacRunner` has no `request_exit()`
                        // equivalent to tear the window down on a Ctrl-C
                        // (see this method's doc for the known asymmetry),
                        // so this just stops pumping and lets `runner`
                        // drop, mirroring `run_tui`'s simpler
                        // record-and-break pattern below rather than the
                        // `gtk` branch's teardown-then-step pattern.
                        if let Err(err) = Python::attach(|py| py.check_signals()) {
                            record_error(&loop_error, err);
                            break;
                        }
                    }
                });
                drop(_restore_waker);
                if let Some(err) = native_error.borrow_mut().take() {
                    return Err(err);
                }
                Ok(())
            }

            // Reachable only when the `macos` feature is enabled on a
            // non-Apple `target_os` — e.g. a `cargo check -p quadraui-py
            // --features macos` typecheck run on Linux or Windows, mirroring
            // the `target_os = "macos"` gate on the `objc2` dependency this
            // build arm needs. `quadraui::macos` is itself gated on
            // `target_os = "macos"`, so there is no runner to hand off to
            // here; this arm exists only to keep `run_native` buildable on
            // other hosts, never to run for real. It raises `InternalError`
            // rather than `NotOnMainThreadError` because the condition is a
            // build/platform mismatch — no thread the caller could have
            // picked would make it work.
            #[cfg(all(feature = "macos", not(feature = "gtk"), not(target_os = "macos")))]
            {
                // Every argument the two real arms consume, discarded in one
                // place: this arm opens no window, so each would otherwise
                // be an unused-variable warning under `-D warnings`.
                let _ = (
                    py,
                    &app_id,
                    &icon_name,
                    single_instance,
                    client_side_titlebar,
                    &title,
                    width,
                    height,
                    &icon,
                );
                Err(InternalError::new_err(
                    "run_native with the `macos` feature requires building for a \
                    macOS target_os; this binary was built for a different platform",
                ))
            }

            #[cfg(all(
                feature = "win",
                target_os = "windows",
                not(feature = "gtk"),
                not(feature = "macos")
            ))]
            {
                // `app_id`/`icon_name` have no Windows analog (Windows has
                // no GTK-style application id or icon theme); accepted for
                // signature parity with the `gtk` build and silently
                // ignored here. `icon` is the window icon (taskbar,
                // Alt-Tab, title bar) instead.
                // `single_instance` is accepted and ignored too:
                // `RunConfig::single_instance` is only ever consumed by
                // `win::run::run` (the mutex guard and `WM_COPYDATA`
                // forwarding live there), not by `WinRunner::new_with`,
                // which this binding uses instead.
                let _ = (&app_id, &icon_name, single_instance);

                app.native_consumed = true;

                let app_logic = std::mem::take(app.driver.app_mut());
                let native_error = app_logic.logic().pending_error.clone();
                let loop_error = app_logic.logic().pending_error.clone();
                // Cloned before `WinRunner::new_with` moves `app_logic`
                // itself — the same `Rc` `app_logic.setup()` writes into,
                // synchronously, inside that call (see
                // `PyAppLogic::captured_waker`'s own doc). `take()` right
                // after reads back the one `Backend::waker` this live
                // session's `WinBackend` will ever hand out, since nothing
                // outside `WinRunner` can reach it again once this call
                // returns.
                let captured_waker = app_logic.logic().captured_waker.clone();
                let defaults = quadraui::win::RunConfig::default();
                let mut config = quadraui::win::RunConfig::new(title.unwrap_or(defaults.title))
                    .with_custom_caption(client_side_titlebar);
                // Both dimensions or neither: a lone `width`/`height` has
                // no size to pair with, so the window keeps its default.
                // A zero dimension is ignored by `with_initial_size` itself
                // — mirrors the `gtk` arm's identical pairing above.
                if let (Some(width), Some(height)) = (width, height) {
                    config = config.with_initial_size(width, height);
                }
                if let Some(icon) = icon {
                    config = config.with_app_icon(icon);
                }
                // SAFETY: `new_with`/`pump` require constructing and
                // stepping the runner on the same OS thread for its whole
                // lifetime, with no other window on that thread — building
                // this here (before `py.detach` below) rather than inside
                // its closure keeps execution on the exact same calling
                // thread either way, and nothing else on it touches a
                // `WinRunner` until that closure returns.
                let runner = match unsafe {
                    quadraui::win::WinRunner::new_with(NativeAppLogic { inner: app_logic }, &config)
                } {
                    Ok(runner) => runner,
                    Err(err) => {
                        // `new_with` calls `create_window`, which calls
                        // `app.setup()` synchronously before it can ever
                        // produce this `Err` — a real Python exception
                        // raised from `setup` may already be sitting in
                        // `native_error` by the time construction fails.
                        // Prefer surfacing that over the generic
                        // construction-failure message, same as the
                        // post-`py.detach` check below.
                        if let Some(err) = native_error.borrow_mut().take() {
                            return Err(err);
                        }
                        return Err(InternalError::new_err(format!("run_native: {err}")));
                    }
                };
                // Built before `py.detach` below (not inside its closure)
                // specifically so this call can read `captured_waker` back
                // and swap it onto `app.current_waker` for the pump loop's
                // whole duration — mirrors the `gtk`/`macos` arms' own
                // swap above; see `RestoreWakerOnDrop`'s doc for why it,
                // not a bare post-loop write-back, restores the previous
                // waker.
                let previous_waker = captured_waker.take().map(|waker| {
                    std::mem::replace(
                        &mut *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()),
                        waker,
                    )
                });
                let _restore_waker = previous_waker.map(|previous| RestoreWakerOnDrop {
                    current_waker: &app.current_waker,
                    previous: Some(previous),
                });
                let wrapped = AssertUngil((runner, loop_error));
                let pump_result: Result<(), String> = py.detach(move || {
                    let wrapped = wrapped;
                    let (mut runner, loop_error) = wrapped.0;
                    let poll_interval = std::time::Duration::from_millis(50);
                    loop {
                        let outcome = runner.pump(poll_interval).map_err(|err| err.to_string())?;
                        if outcome == quadraui::win::StepOutcome::Exited {
                            break;
                        }
                        // A render callback invoked by this `pump` may have
                        // recorded an unrecoverable error; stop pumping now
                        // rather than looping on a broken app.
                        if loop_error.borrow().is_some() {
                            break;
                        }
                        // Same signal-check discipline as the `gtk`/`macos`
                        // loops above. `WinRunner` has no `request_exit()`
                        // equivalent, but its `Drop` calls `DestroyWindow`
                        // if the window is still open, so a Ctrl-C here
                        // just stops pumping and lets `runner` drop, same
                        // as the `macos` branch.
                        if let Err(err) = Python::attach(|py| py.check_signals()) {
                            record_error(&loop_error, err);
                            break;
                        }
                    }
                    Ok(())
                });
                drop(_restore_waker);
                if let Some(err) = native_error.borrow_mut().take() {
                    return Err(err);
                }
                pump_result.map_err(|err| InternalError::new_err(format!("run_native: {err}")))
            }

            // Reachable only when the `win` feature is enabled on a
            // non-Windows `target_os` — e.g. a `cargo check -p quadraui-py
            // --features win` typecheck run on Linux or macOS.
            // `quadraui::win::WinRunner` is itself gated on
            // `target_os = "windows"`, so there is no runner to hand off to
            // here. Raises `InternalError` rather than anything more
            // specific since this is a build/platform mismatch no argument
            // the caller picks could satisfy.
            #[cfg(all(
                feature = "win",
                not(feature = "gtk"),
                not(feature = "macos"),
                not(target_os = "windows")
            ))]
            {
                let _ = (
                    py,
                    &app_id,
                    &icon_name,
                    single_instance,
                    client_side_titlebar,
                    &title,
                    width,
                    height,
                    &icon,
                );
                Err(InternalError::new_err(
                    "run_native with the `win` feature requires building for a \
                    Windows target_os; this binary was built for a different platform",
                ))
            }
        })
    }

    /// Takes over the controlling terminal (raw mode, alternate screen,
    /// real crossterm keyboard/resize events) via a real
    /// `quadraui::tui::TuiRunner` showing this app's current descriptors,
    /// and blocks the calling thread until the app exits — restoring the
    /// terminal on the way out even if a handler raises or the process
    /// panics.
    ///
    /// A terminal has no close button or window manager to force an exit
    /// the way `run_native`'s `NativeAppLogic` does for `WindowClose`: this
    /// only returns once the moved app's `handle`/`tick` itself returns
    /// `Reaction::Exit`, which — same as the headless path — only happens
    /// when a registered handler or tick callback raises. Register one
    /// that raises on whichever keystroke(s) should quit before calling
    /// this; with no handler registered at all, `run_tui()` blocks
    /// forever (bar a signal).
    ///
    /// Moves this app's whole `PyAppLogic` — every inserted descriptor
    /// plus both registered handlers — out of the headless driver this
    /// `QuiApp` wraps and hands it to `TuiRunner` by value; no
    /// `NativeAppLogic`-style wrapper is needed here, since there's no
    /// runner-forced exit event to intercept. The GIL is released for the
    /// duration of each bounded `pump` wait (mirroring `run_native`), with
    /// the same per-iteration `py.check_signals()` call `run_native` uses —
    /// but note raw mode (`cfmakeraw`) disables `ISIG`, so a Ctrl-C *at the
    /// terminal* no longer raises `SIGINT` at all; it instead arrives as an
    /// ordinary key event through `handle`, same as any other keystroke, and
    /// it's that handler's job to turn it into an exit if desired.
    /// `check_signals()` here only catches a signal delivered some other
    /// way (e.g. `kill -INT` from another process) promptly instead of only
    /// being noticed once the app exits on its own; `handle`/`tick`
    /// re-acquire the GIL per callback via `Python::attach`, exactly as
    /// they do for the headless path.
    ///
    /// After the terminal is released, the headless driver is left holding
    /// an empty `PyAppLogic`, same as after `run_native` returns. Raises
    /// `InternalError` if the terminal couldn't be taken over at all (most
    /// commonly: no controlling terminal is reachable, e.g. a subprocess
    /// detached from its session with `setsid`), or re-raises whatever
    /// exception a registered handler/tick callback raised, or a
    /// `KeyboardInterrupt` from an externally delivered signal the pump loop
    /// observed.
    ///
    /// `mouse=False` skips negotiating `EnableMouseCapture` with the
    /// terminal (`quadraui::tui::RunConfig::no_mouse`), the same opt-out
    /// `examples/tui_no_mouse.rs` demonstrates at the Rust level. With the
    /// default `mouse=True`, mouse reporting is enabled as before and the
    /// terminal's native click-drag text selection stays suppressed for the
    /// app's whole run; an app that never reads mouse events itself should
    /// pass `mouse=False` so a user can select and copy text with the
    /// terminal's own mouse handling instead.
    ///
    /// Constructs the real `TuiRunner` (and its `TuiBackend`) before
    /// releasing the GIL, rather than inside the detached pump loop below,
    /// specifically so this call can swap [`QuiApp::waker`]'s shared cell
    /// to that backend's own `Backend::waker` for the loop's whole
    /// duration — a `QuiAppWaker` obtained before or during this call then
    /// wakes the real terminal loop promptly instead of queuing into the
    /// dormant headless driver's backend. Swapped back once the loop
    /// returns control here, whether it exited cleanly, failed to set up,
    /// or a callback raised.
    #[pyo3(signature = (mouse=true))]
    fn run_tui(&mut self, py: Python<'_>, mouse: bool) -> PyResult<()> {
        self.guarded(|app| {
            let app_logic = std::mem::take(app.driver.app_mut());
            // Same double-clone rationale as `run_native`: `tui_error` stays
            // outside the `detach` closure for the caller to read back,
            // `loop_error` is the clone the loop writes a
            // `check_signals()` failure into.
            let tui_error = app_logic.logic().pending_error.clone();
            let loop_error = app_logic.logic().pending_error.clone();
            let config = if mouse {
                RunConfig::default()
            } else {
                RunConfig::no_mouse()
            };
            let runner = TuiRunner::new_with(app_logic, config)
                .map_err(|err| InternalError::new_err(format!("run_tui: {err}")))?;
            let previous_waker = std::mem::replace(
                &mut *app.current_waker.lock().unwrap_or_else(|e| e.into_inner()),
                runner.backend().waker(),
            );
            let _restore_waker = RestoreWakerOnDrop {
                current_waker: &app.current_waker,
                previous: Some(previous_waker),
            };
            let wrapped = AssertUngil((runner, loop_error));
            let setup_result: io::Result<()> = py.detach(move || {
                let wrapped = wrapped;
                let (mut runner, loop_error) = wrapped.0;
                let poll_interval = Duration::from_millis(50);
                loop {
                    if runner.pump(poll_interval)? == StepOutcome::Exited {
                        break;
                    }
                    // `PyAppLogic::handle`/`tick` already drained whatever
                    // a `QuiAppActions` method queued during this `pump`
                    // (against this same live terminal backend) and folded
                    // the result into the `Reaction` it returned, so
                    // `pump` above already repainted it if needed — no
                    // separate flush call is needed here.
                    //
                    // A render callback invoked by this `pump` may have
                    // recorded an unrecoverable error; stop pumping now
                    // rather than looping on a broken app.
                    if loop_error.borrow().is_some() {
                        break;
                    }
                    // Re-acquiring the GIL here, even briefly, is what lets
                    // CPython's pending-signal check run: with no
                    // handler/tick ever called, control otherwise never
                    // returns to Python for the whole terminal loop, and a
                    // Ctrl-C would go unnoticed until the app exits some
                    // other way.
                    if let Err(err) = Python::attach(|py| py.check_signals()) {
                        record_error(&loop_error, err);
                        break;
                    }
                }
                Ok(())
            });
            drop(_restore_waker);
            if let Some(err) = tui_error.borrow_mut().take() {
                return Err(err);
            }
            setup_result.map_err(|err| InternalError::new_err(format!("run_tui: {err}")))
        })
    }

    /// Writes `text` to the system clipboard, via the same
    /// `quadraui::tui::services::TuiClipboard` fallback chain (arboard, then
    /// OSC 52 sent to stdout and `/dev/tty`, then a native CLI tool such as
    /// `wl-copy`/`xclip`/`xsel`) a real terminal backend uses internally —
    /// usable whether or not `run_tui` is (or has ever been) running on
    /// this `QuiApp`, e.g. from a tick/event handler while headlessly
    /// stepping, so a Python app can copy text programmatically instead of
    /// relying on the terminal's own mouse-drag selection. Pair with
    /// `run_tui(mouse=False)` to leave that native selection usable too.
    fn clipboard_write_text(&mut self, text: &str) -> PyResult<()> {
        self.guarded(|app| {
            app.clipboard_backend(|backend| backend.services().clipboard().write_text(text));
            Ok(())
        })
    }

    /// Reads the system clipboard's current plain-text contents, or `None`
    /// on an empty / non-text clipboard, or a platform error reading it.
    fn clipboard_read_text(&mut self) -> PyResult<Option<String>> {
        self.guarded(|app| {
            Ok(app.clipboard_backend(|backend| backend.services().clipboard().read_text()))
        })
    }

    /// Reads the X11/Wayland PRIMARY selection — the platform convention
    /// behind middle-click paste, distinct from `clipboard_read_text`'s
    /// CLIPBOARD selection (populated by an explicit copy). `None` on
    /// every backend but GTK on Linux/BSD, the only one with a PRIMARY
    /// selection concept — including here, since `clipboard_backend`
    /// always wraps the headless `TuiBackend` regardless of which
    /// `run_native` backend (if any) is active.
    fn clipboard_read_primary_selection(&mut self) -> PyResult<Option<String>> {
        self.guarded(|app| {
            Ok(app.clipboard_backend(|backend| {
                backend.services().clipboard().read_primary_selection()
            }))
        })
    }

    /// Reads the current clipboard contents as `(width, height, pixels)`,
    /// where `pixels` is a straight (non-premultiplied) RGBA8 buffer,
    /// row-major top-to-bottom left-to-right, exactly `width * height * 4`
    /// bytes.
    ///
    /// `None` collapses three different [`quadraui::BackendError`]s this binding
    /// cannot tell apart from here: an empty / non-image clipboard
    /// (`PlatformFailure`, since `arboard` reports "nothing to read" the
    /// same way it reports a real platform error), and a backend with no
    /// image clipboard channel at all (`Unsupported` — always true on
    /// TUI, whose only remote-reachable channel, OSC 52, has no image
    /// form). Unlike [`QuiApp::clipboard_write_image`], this is a plain
    /// probe ("is there an image to read") rather than a demand ("put
    /// this image there"), so a caller checking before falling back to
    /// `clipboard_read_text` sees one uniform "nothing" result instead of
    /// having to catch an exception just to tell `Unsupported` apart from
    /// "clipboard happens to be empty".
    fn clipboard_read_image(&mut self) -> PyResult<Option<(u32, u32, Vec<u8>)>> {
        self.guarded(|app| {
            Ok(app
                .clipboard_backend(|backend| backend.services().clipboard().read_image())
                .ok()
                .map(|img| (img.width, img.height, img.pixels)))
        })
    }

    /// Writes `pixels` (straight RGBA8, row-major top-to-bottom
    /// left-to-right) to the system clipboard as an image. Raises
    /// `InvalidDimensionsError` if `pixels` isn't exactly
    /// `width * height * 4` bytes long, and `InternalError` if the backend
    /// itself rejects the write — including `Unsupported` on TUI, which
    /// has no image clipboard channel.
    fn clipboard_write_image(&mut self, width: u32, height: u32, pixels: Vec<u8>) -> PyResult<()> {
        self.guarded(|app| {
            // `checked_mul` rather than a plain `*`: an adversarial
            // `width`/`height` (e.g. `2**31`) overflows `usize` on a 32-bit
            // target and wraps silently in a release build, which would let
            // a zero-length `pixels` buffer slip past the length check
            // below instead of being rejected here.
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or_else(|| {
                    InvalidDimensionsError::new_err(format!(
                        "width * height * 4 overflows (width={width}, height={height})"
                    ))
                })?;
            if pixels.len() != expected {
                return Err(InvalidDimensionsError::new_err(format!(
                    "pixels must be exactly width * height * 4 bytes ({expected}), got {}",
                    pixels.len()
                )));
            }
            app.clipboard_backend(|backend| {
                backend.services().clipboard().write_image(&RgbaImage {
                    width,
                    height,
                    pixels,
                })
            })
            .map_err(|err| InternalError::new_err(format!("clipboard_write_image: {err:?}")))
        })
    }

    /// Writes `html` to the system clipboard, with `alt_text` as the
    /// plain-text fallback a paste target that only understands text falls
    /// back to. Raises `InternalError` on failure, including
    /// `Unsupported` on TUI, which has no HTML clipboard channel.
    fn clipboard_write_html(&mut self, html: &str, alt_text: &str) -> PyResult<()> {
        self.guarded(|app| {
            app.clipboard_backend(|backend| {
                backend.services().clipboard().write_html(html, alt_text)
            })
            .map_err(|err| InternalError::new_err(format!("clipboard_write_html: {err:?}")))
        })
    }

    /// Reads the list of file paths currently on the clipboard (a
    /// Finder/Explorer copy), as a list of their string representations.
    ///
    /// `None` collapses an empty list and a backend with no file-list
    /// clipboard channel at all (TUI) into one result, for the same
    /// reason [`QuiApp::clipboard_read_image`] does — see its doc.
    fn clipboard_read_file_list(&mut self) -> PyResult<Option<Vec<String>>> {
        self.guarded(|app| {
            Ok(app
                .clipboard_backend(|backend| backend.services().clipboard().read_file_list())
                .ok()
                .map(|paths| {
                    paths
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect()
                }))
        })
    }

    /// Writes `paths` to the clipboard as a file-path list (the write
    /// twin of [`Self::clipboard_read_file_list`]), for a Python app that
    /// wants to hand another app (a Finder/Explorer window, a terminal
    /// drop target) a multi-file copy rather than plain text. Raises
    /// `InternalError` on failure, including `Unsupported` on every
    /// backend today — see [`quadraui::Clipboard::write_file_list`]'s own
    /// doc: it is a backend-neutral seam only, with no native
    /// implementation (TUI, GTK, macOS, Win) wired up yet.
    fn clipboard_write_file_list(&mut self, paths: Vec<String>) -> PyResult<()> {
        self.guarded(|app| {
            let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
            app.clipboard_backend(|backend| backend.services().clipboard().write_file_list(&paths))
                .map_err(|err| {
                    InternalError::new_err(format!("clipboard_write_file_list: {err:?}"))
                })
        })
    }

    /// Opens one of this app's nine in-canvas overlay kinds by name.
    ///
    /// `kind` is one of `"context_menu"`, `"message_dialog"`, `"toast"`,
    /// `"tooltip"`, `"completions"`, `"float"`, `"rich_text_popup"`,
    /// `"popover"`, `"layout_dialog"` —
    /// `InvalidDescriptorError` names the full list for anything else.
    ///
    /// `"popover"` and `"layout_dialog"` are the content-bearing kinds:
    /// each takes a `{"float"|"dialog": {...}, "content": <layout node>}`
    /// descriptor (`PopoverDescriptor`/`LayoutDialogDescriptor` in
    /// `wire.pyi`) whose `"content"` subtree is laid out inside the
    /// overlay and whose leaves take focus and emit the same semantic
    /// events they would in the main tree. `anchor`'s first two
    /// components are the popover's own `width`/`height`, like
    /// `"float"`; for `"layout_dialog"` they size the content slot and
    /// may be omitted entirely for a viewport-relative default.
    /// `descriptor` holds that kind's own fields: for `"toast"`,
    /// `"tooltip"`, `"completions"`, `"float"`, `"rich_text_popup"`, the
    /// matching `quadraui` primitive's own `Deserialize` shape (plus an
    /// extra `"corner"` key for `"toast"`, the stacking corner); for
    /// `"context_menu"`, an `"items"` key wrapping a list of
    /// `ContextMenuItem` dicts; for `"message_dialog"`,
    /// `"title"`/`"body"`/`"buttons"`/`"severity"` keys.
    ///
    /// `anchor` reshapes each kind's own position/size into one
    /// `(f32, f32, f32, f32)` tuple: the first two components are the
    /// `(x, y)` pair `"completions"`/`"rich_text_popup"` take, all four
    /// are `"tooltip"`'s own `(x, y, width, height)` anchor rect, the
    /// first two double as `"float"`'s own `width`/`height`, and
    /// `"message_dialog"`/`"toast"` ignore it entirely (`None` is fine
    /// for both; every other kind raises `InvalidDescriptorError` if
    /// `anchor` is `None`). `"context_menu"` takes either shape: `(x, y,
    /// 0.0, 0.0)` (or any anchor with `width`/`height` both `0.0`) opens
    /// at that point, anchor-style (right-click conventions, no
    /// flipping); `(x, y, width, height)` with a positive `width` and
    /// `height` is the trigger element's own rect, and the menu opens
    /// flush against its bottom edge, auto-flipping above when there's
    /// no room -- see `quadraui::ContextMenu::layout_at`.
    ///
    /// Each kind's own event-routing contract: `"context_menu"` is routed
    /// through the same `compose::ContextMenuController` every in-window
    /// backend shares (`TuiBackend::effective_menu_style` always resolves
    /// `Custom`, so this never opens a native popup under `QuiApp`) —
    /// selecting an item dispatches `UiEvent::ContextMenuItemActivated` to
    /// the registered handler, Escape or a click outside dispatches
    /// `UiEvent::ContextMenuDismissed`. `"message_dialog"` cycles
    /// keyboard focus among its buttons with Left/Right (seeded on the
    /// first `is_default` button, or the first button); Enter activates
    /// the focused one; Escape resolves to the first `is_cancel` button,
    /// falling back to the first `is_default` one; either way, and a
    /// click on any button, dispatches `UiEvent::MessageDialogResolved(id)`
    /// and closes the dialog; a click anywhere else on or outside it is
    /// swallowed rather than falling through to what's behind it; Tab/
    /// Shift+Tab don't reach its own focus cycling — both are claimed
    /// upstream by the generic tab-stop intercept whenever a focusable
    /// widget sits behind the dialog. `"toast"` is non-modal: a click on
    /// an action button dispatches `UiEvent::ToastActionClicked(id)` (that
    /// action's own id), a click on the dismiss `×` closes it directly
    /// with no event. `"tooltip"` is non-interactive — the next
    /// `MouseDown`/`KeyPressed` this app handles auto-dismisses it; call
    /// `dismiss_overlay("tooltip")` to dismiss it sooner. `"completions"`
    /// dispatches `UiEvent::CompletionItemActivated(id, index)` on an item
    /// click and closes; Escape or a click outside closes with no event.
    /// `"float"` is chrome only — this paints its background/border, with
    /// no content surface to paint into the resolved `content_bounds`;
    /// Escape closes a focusable float (`focusable`, `true` by default)
    /// with no event, a non-focusable one never claims Escape.
    /// `"rich_text_popup"` dispatches `UiEvent::RichTextLinkClicked(id,
    /// url)` on a link click; Escape or a click outside closes with no
    /// event. Calling this again for a kind with one already open
    /// replaces it with the new one silently — no dismissal event fires
    /// for the one it replaced.
    ///
    /// Returns an id this overlay can later be named by in
    /// [`Self::dismiss_overlay`]: the descriptor's own `"id"` field for
    /// every kind that has one (`"toast"`, `"tooltip"`, `"completions"`,
    /// `"float"`, `"rich_text_popup"`), or a fixed sentinel —
    /// `kind` itself — for the two that don't (`"context_menu"`,
    /// `"message_dialog"`).
    ///
    /// Call from top-level script code only — every kind routes through
    /// this app's one `(Backend, PyAppLogic)` pair, so a reentrant call
    /// from inside the registered event handler or render callback raises
    /// [`ReentrantCallError`] the same PyO3 runtime-borrow wall every
    /// other restricted `QuiApp` method hits; from inside a handler, call
    /// [`QuiAppActions::show_overlay`] (via [`Self::actions`]) instead.
    #[pyo3(signature = (kind, descriptor, anchor=None))]
    fn show_overlay(
        slf: Py<Self>,
        py: Python<'_>,
        kind: &str,
        descriptor: &Bound<'_, PyDict>,
        anchor: Option<(f32, f32, f32, f32)>,
    ) -> PyResult<String> {
        guard_against_reentrant_call(&slf, py, "show_overlay")?
            .show_overlay_impl(kind, descriptor, anchor)
    }

    /// Closes the overlay named by `id`. Returns whether an overlay was
    /// actually open to close; no event is dispatched either way — a
    /// "close without resolving" shape for every kind, including
    /// `"context_menu"`.
    ///
    /// `id` is either one of `show_overlay`'s own six singleton
    /// sentinels (`"context_menu"`, `"message_dialog"`, `"tooltip"`,
    /// `"completions"`, `"float"`, `"rich_text_popup"` — closing the
    /// matching kind's open overlay regardless of whether it's the one
    /// that returned this exact id) or any other string, read as a toast
    /// id (closing the toast with that id, if one is showing). A toast
    /// whose own id happens to collide with one of those six sentinels is
    /// the one case this can't address by id; name toasts something else.
    ///
    /// Call from top-level script code only — a reentrant call from inside
    /// the registered event handler or render callback raises
    /// [`ReentrantCallError`], the same wall [`Self::show_overlay`]'s own
    /// doc describes; from inside a handler, call
    /// [`QuiAppActions::dismiss_overlay`] (via [`Self::actions`]) instead.
    fn dismiss_overlay(slf: Py<Self>, py: Python<'_>, id: &str) -> PyResult<bool> {
        guard_against_reentrant_call(&slf, py, "dismiss_overlay")?.dismiss_overlay_impl(id)
    }

    /// Renders the current frame and returns it as a plain-text screen
    /// dump, one row per line.
    fn screen(&mut self) -> PyResult<String> {
        self.guarded(|app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            Ok(app.driver.screen())
        })
    }

    /// Whether `needle` appears anywhere in the current rendered frame.
    fn screen_contains(&mut self, needle: &str) -> PyResult<bool> {
        self.guarded(|app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            Ok(app.driver.screen_contains(needle))
        })
    }

    /// The engine's own stored state for widget `id` -- a `Tree`/`List`/
    /// `DataTable`'s cursor + scroll, a `Split`'s dragged ratio, a
    /// `TabBar`/tab group's active tab, and/or a `Tree`'s expanded row
    /// set, whichever apply -- as a `dict` holding only the keys that do
    /// (`selected_path`, `selected_idx`, `scroll_offset`, `ratio`,
    /// `active_tab`, `expanded`), or `None` if `id` isn't being tracked
    /// under any of those shapes at all.
    ///
    /// Reads back the state each widget keeps for itself (see
    /// `widget_state_snapshot`) -- what a key press or click already
    /// applied via `InteractionEngine::handle` -- so an app that leaves a tree's
    /// `selected_path`/`scroll_offset` uncontrolled calls this after an
    /// event to read back where the cursor landed, instead of tracking it
    /// by hand. Renders first (like `screen`/`screen_contains`), so this
    /// reflects a just-applied move even before the next `step`/`run`
    /// call would otherwise repaint.
    fn widget_state(&mut self, py: Python<'_>, id: &str) -> PyResult<Option<Py<PyAny>>> {
        self.guarded(|app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            let snapshot =
                widget_state_snapshot(&app.driver.app().logic().engine, WidgetId::new(id));
            snapshot
                .map(|snapshot| {
                    pythonize::pythonize(py, &snapshot)
                        .map(|value| value.unbind())
                        .map_err(|err| InternalError::new_err(format!("widget_state: {err}")))
                })
                .transpose()
        })
    }

    // ─── Metrics & capabilities ─────────────────────────────────────────
    //
    // Every method below reads this `QuiApp`'s own headless `TuiBackend` --
    // the same one `step`/`run`/`screen` always render against, regardless
    // of whether `run_native` currently has a native window open (see the
    // `driver` field's doc on `run_tui`/`run_native` not sharing a driver).
    // A layout computation that calls these alongside the render callback
    // -- which only ever runs against this same headless backend too --
    // gets numbers that agree with what `screen`/`screen_contains` actually
    // show, on every platform this binding builds for.

    /// This app's current viewport as `(width, height, scale)`, in cells
    /// -- [`Backend::viewport`]. `scale` is always `1.0` on the headless
    /// `TuiBackend`. Matches the `width`/`height` this app was constructed
    /// (or last `resize`d) with.
    fn viewport(&mut self) -> PyResult<(f32, f32, f32)> {
        self.guarded(|app| {
            let vp = app.driver.backend().viewport();
            Ok((vp.width, vp.height, vp.scale))
        })
    }

    /// Height of one standard text row, in the headless backend's native
    /// units -- [`Backend::line_height`]. Always `1.0` (one terminal
    /// cell); a layout computation multiplies this instead of hardcoding
    /// a row height, so the same arithmetic reads correctly against any
    /// backend's real metrics.
    fn line_height(&mut self) -> PyResult<f32> {
        self.guarded(|app| Ok(app.driver.backend().line_height()))
    }

    /// Approximate monospace character width, in the headless backend's
    /// native units -- [`Backend::char_width`]. Always `1.0` (one
    /// terminal cell).
    fn char_width(&mut self) -> PyResult<f32> {
        self.guarded(|app| Ok(app.driver.backend().char_width()))
    }

    /// Line height of the chrome / UI font -- [`Backend::chrome_line_height`].
    /// Equal to `line_height` on the headless backend (one font for the
    /// whole cell grid); use this instead of `line_height` when sizing
    /// chrome rows (toolbars, status bars, tab strips) on a backend with
    /// a separate chrome font.
    fn chrome_line_height(&mut self) -> PyResult<f32> {
        self.guarded(|app| Ok(app.driver.backend().chrome_line_height()))
    }

    /// Whether this backend can render individual text rows at a larger
    /// font size -- [`Backend::scales_text_rows`]. Always `False` on the
    /// headless backend, a fixed-cell grid where a terminal cell can't
    /// grow.
    fn scales_text_rows(&mut self) -> PyResult<bool> {
        self.guarded(|app| Ok(app.driver.backend().scales_text_rows()))
    }

    /// Snaps a proposed height, in the same units as `line_height`, to
    /// what this backend will actually paint -- [`Backend::snap_height`].
    /// Identity on the headless backend, whose cell grid has no sub-row
    /// resolution to snap away.
    fn snap_height(&mut self, h: f32) -> PyResult<f32> {
        self.guarded(|app| Ok(app.driver.backend().snap_height(h)))
    }

    /// Real `(width, height)`, in the headless backend's native units, of
    /// `text` rendered in `role`'s font -- [`Backend::measure_text`].
    /// `role` is `"chrome"` (the default) or `"editor"`; the headless
    /// backend returns the same cell-count width (height always `1.0`)
    /// for either, since a terminal has one font by definition -- see
    /// [`FontRole`]'s doc. Raises `InvalidFontRoleError` for any other
    /// `role` value.
    #[pyo3(signature = (text, role="chrome"))]
    fn measure_text(&mut self, text: &str, role: &str) -> PyResult<(f32, f32)> {
        let role = font_role(role)
            .map_err(|err| InvalidFontRoleError::new_err(format!("measure_text: {err}")))?;
        self.guarded(|app| Ok(app.driver.backend().measure_text(text, role)))
    }

    /// This backend's declared capabilities -- [`Backend::backend_caps`]
    /// -- as a `dict` of capability name to whether it's declared. Covers
    /// every name in [`BackendCaps::vocabulary`] (`"mouse"`, `"scroll"`,
    /// `"drag"`, `"text_selection"`, `"native_menu"`, `"window_chrome"`,
    /// `"pointer_cursor"`, `"ime"`, `"file_dialogs"`, `"folder_dialogs"`,
    /// `"native_dialogs"`, `"notifications"`, `"app_font_registration"`,
    /// `"window_control"`, `"tray"`, `"generic_font_families"`) plus four
    /// fields that vocabulary excludes because they aren't plain
    /// capability-presence booleans: `"kitty_keyboard"` and
    /// `"sgr_pixel_mouse"` (bools, terminal input-protocol support),
    /// `"color_depth"` (one of `"ansi16"`, `"indexed256"`, `"true_color"`),
    /// and `"kitty_graphics"` -- whether
    /// [`quadraui::tui::backend::TuiBackend::kitty_graphics`] currently
    /// resolves `Some` on this app's own headless backend. `False` by
    /// default on the headless backend (there is no real terminal to
    /// probe); set the `QUADRAUI_TUI_GRAPHICS` environment variable to
    /// `"kitty"` (or `"off"`) before constructing [`QuiApp`] to force it
    /// either way -- see [`apply_kitty_graphics_env_override`].
    fn backend_caps(&mut self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        self.guarded(|app| {
            let caps = app.driver.backend().backend_caps();
            let dict = PyDict::new(py);
            for name in BackendCaps::vocabulary() {
                dict.set_item(name, caps.has(name))?;
            }
            dict.set_item("kitty_keyboard", caps.kitty_keyboard)?;
            dict.set_item("sgr_pixel_mouse", caps.sgr_pixel_mouse)?;
            dict.set_item("color_depth", color_depth_name(caps.color_depth))?;
            dict.set_item(
                "kitty_graphics",
                app.driver.backend().kitty_graphics().is_some(),
            )?;
            Ok(dict.unbind())
        })
    }

    /// The leading-edge region of the title-bar band occupied by
    /// backend-drawn window controls -- [`Backend::titlebar_control_inset`]
    /// -- as an `(x, y, width, height)` tuple in the backend's native
    /// units. `(0.0, 0.0, 0.0, 0.0)` means the backend puts nothing of its
    /// own into that band, so the app may paint its whole width. That is
    /// always the answer on the headless backend this `QuiApp` wraps
    /// (a terminal has no window controls), and on GTK/Win-GUI. On macOS
    /// with `run_native(client_side_titlebar=True)` a non-empty rect marks
    /// where AppKit's native traffic lights float, which the app must
    /// leave unpainted.
    fn titlebar_control_inset(&mut self) -> PyResult<(f32, f32, f32, f32)> {
        self.guarded(|app| {
            let r = app.driver.backend().titlebar_control_inset();
            Ok((r.x, r.y, r.width, r.height))
        })
    }

    // ─── Accelerators & global shortcuts ─────────────────────────────────

    /// Registers `descriptor` (decoded as an [`Accelerator`]) so a
    /// matching native key event fires `UiEvent::Accelerator(id,
    /// modifiers)` (see `push_event`'s `{"Accelerator": [id, modifiers]}`
    /// shape) instead of a plain `KeyPressed`. Re-registering the same
    /// `descriptor["id"]` replaces its previous binding/scope/label
    /// wholesale.
    ///
    /// `descriptor` requires all four keys -- `"id"`, `"binding"`,
    /// `"scope"`, and `"label"` (pass `None` for no display label; it is
    /// not defaulted, so omitting the key raises `InvalidDescriptorError`
    /// rather than falling back to `None`).
    ///
    /// Only `{"scope": "Global"}` actually fires today --
    /// [`Backend::register_accelerator`]'s matcher
    /// (`BackendCore::match_keypress`) skips any accelerator whose scope
    /// is `Widget`/`Mode`, since the backend has no focus/mode context of
    /// its own to resolve those against. A descriptor with a non-`Global`
    /// scope is accepted without error and then silently never fires.
    ///
    /// Takes effect immediately on this app's own live backend -- a
    /// chord pushed via `push_event` right after this call (not
    /// `push_key_event`, which hardcodes no modifiers and so can only
    /// ever match an unmodified binding) fires on the very next
    /// `step`/`run` -- and is also replayed onto whichever real backend
    /// `run_tui`/`run_native` goes on to construct, via this app's
    /// [`AppLogic::setup`] impl, so a chord registered before either
    /// call still fires once the terminal/window is live.
    fn register_accelerator(&mut self, descriptor: &Bound<'_, PyDict>) -> PyResult<()> {
        self.guarded(|app| {
            let acc: Accelerator = decode("register_accelerator", descriptor)?;
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.register_accelerator(&acc);
            app_logic.host.accelerators.insert(acc.id.clone(), acc);
            Ok(())
        })
    }

    /// Removes a previously registered accelerator --
    /// [`Backend::unregister_accelerator`]. A no-op if `id` was never
    /// registered, or was already unregistered.
    fn unregister_accelerator(&mut self, id: &str) -> PyResult<()> {
        self.guarded(|app| {
            let id = AcceleratorId::new(id);
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.unregister_accelerator(&id);
            app_logic.host.accelerators.remove(&id);
            Ok(())
        })
    }

    /// Registers `descriptor` (decoded as an [`Accelerator`]) as an
    /// OS-wide global shortcut --
    /// [`quadraui::PlatformServices::register_global_shortcut`] -- fired
    /// as `UiEvent::GlobalShortcut(id)` even while this app isn't
    /// focused. `descriptor["scope"]` is ignored: a global shortcut is
    /// OS-wide by construction, see
    /// `quadraui::accelerator::GlobalShortcutRegistry::register`'s doc.
    /// Returns an opaque handle (a plain Python `int`) to pass back to
    /// [`Self::unregister_global_shortcut`].
    ///
    /// Resolves [`quadraui::PlatformServices`] off this `QuiApp`'s own
    /// headless `TuiBackend` -- the one `step`/`run` drive directly --
    /// never off whatever backend a `run_native` call opened; `run_native`
    /// moves this app's `PyAppLogic` into a brand-new GTK/macOS/Win
    /// backend by value and has no handle back to it for this method to
    /// resolve services against. This is headless-only, independent of
    /// whether `run_native`'s window is currently open. It makes no
    /// practical difference today, since every in-tree
    /// `PlatformServices` override inherits
    /// [`quadraui::PlatformServices::register_global_shortcut`]'s
    /// `Unsupported` default regardless of which backend resolves it --
    /// but the day a backend (GTK's `org.freedesktop.portal.
    /// GlobalShortcuts`, Win32 `RegisterHotKey`, Cocoa
    /// `RegisterEventHotKey`) implements a real OS hotkey call, this
    /// method still won't reach it while a native window is open. This is
    /// a seam a Python app can already call against; the success path has
    /// no automated coverage here and needs manual verification once a
    /// backend implements one for real.
    fn register_global_shortcut(
        &mut self,
        py: Python<'_>,
        descriptor: &Bound<'_, PyDict>,
    ) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let acc: Accelerator = decode("register_global_shortcut", descriptor)?;
            let id = app
                .driver
                .backend()
                .services()
                .register_global_shortcut(acc)
                .map_err(|err| {
                    InternalError::new_err(format!("register_global_shortcut: {err:?}"))
                })?;
            pythonize::pythonize(py, &id)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("register_global_shortcut: {err}")))
        })
    }

    /// Releases a shortcut returned by [`Self::register_global_shortcut`]
    /// -- [`quadraui::PlatformServices::unregister_global_shortcut`]. See
    /// that method's doc for why this is headless-only and raises
    /// `InternalError` on every in-tree backend.
    fn unregister_global_shortcut(&mut self, py: Python<'_>, id: Py<PyAny>) -> PyResult<()> {
        self.guarded(|app| {
            let id: GlobalShortcutId = pythonize::depythonize(id.bind(py)).map_err(|err| {
                InvalidDescriptorError::new_err(format!("unregister_global_shortcut: {err}"))
            })?;
            app.driver
                .backend()
                .services()
                .unregister_global_shortcut(id)
                .map_err(|err| {
                    InternalError::new_err(format!("unregister_global_shortcut: {err:?}"))
                })
        })
    }

    /// Releases every currently registered global shortcut --
    /// [`quadraui::PlatformServices::unregister_all_global_shortcuts`].
    /// See [`Self::register_global_shortcut`]'s doc for why this is
    /// headless-only and raises `InternalError` on every in-tree backend.
    fn unregister_all_global_shortcuts(&mut self) -> PyResult<()> {
        self.guarded(|app| {
            app.driver
                .backend()
                .services()
                .unregister_all_global_shortcuts()
                .map_err(|err| {
                    InternalError::new_err(format!("unregister_all_global_shortcuts: {err:?}"))
                })
        })
    }

    // ─── Window control, tray & pointer cursor ───────────────────────────
    //
    // Every method below resolves `WindowControl`/`TrayService` off this
    // `QuiApp`'s own headless `TuiBackend` -- never a `run_native` window --
    // via `with_window`/`with_tray`'s `Backend::window`/`Backend::tray`
    // fold. `TuiBackend` genuinely implements `set_title` (OSC 0/2) and
    // reports `Err(BackendError::Unsupported)` -- surfaced here as
    // `InternalError` -- for every other `WindowControl` method, for
    // `tray()` itself (always `None` on a terminal), and `set_cursor`
    // (always returns `False`, no native pointer concept) -- see
    // `quadraui::backend`'s `WindowControl`/`TrayService`/
    // `Backend::set_cursor` docs for why those specific gaps are
    // structural, not "not implemented yet". A `run_native` window built
    // with the `gtk`/`macos`/`win` feature backs every one of these for
    // real; call the matching method on [`QuiAppActions`] (via
    // [`Self::actions`]) from inside a registered handler/tick/render
    // callback instead of these, for the same re-entrant-borrow reason
    // `show_overlay`'s own doc describes.

    /// Sets the window title -- [`quadraui::WindowControl::set_title`]. On the
    /// headless `TuiBackend` this emits the OSC 0/2 terminal escape
    /// sequence (crossterm's `SetTitle`) to retitle the terminal
    /// emulator's tab/window -- genuinely applied, not a no-op.
    fn set_title(slf: Py<Self>, py: Python<'_>, title: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_title")?;
        this.guarded(|app| {
            service_result(
                "set_title",
                with_window(app.driver.parts_mut().0, |w| w.set_title(title)),
            )
        })
    }

    /// Marks the window's document as having unsaved changes (`True`) or
    /// clean (`False`) -- [`quadraui::WindowControl::set_document_edited`]. Raises
    /// `InternalError` on every in-tree backend except a macOS
    /// `run_native` window, which has no reachable equivalent from this
    /// headless app.
    fn set_document_edited(slf: Py<Self>, py: Python<'_>, edited: bool) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_document_edited")?;
        this.guarded(|app| {
            service_result(
                "set_document_edited",
                with_window(app.driver.parts_mut().0, |w| w.set_document_edited(edited)),
            )
        })
    }

    /// Associates the window with the file at `path` (or clears the
    /// association when `None`) -- [`quadraui::WindowControl::set_represented_filename`].
    /// Same macOS-only story as [`Self::set_document_edited`].
    #[pyo3(signature = (path=None))]
    fn set_represented_filename(slf: Py<Self>, py: Python<'_>, path: Option<&str>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_represented_filename")?;
        this.guarded(|app| {
            service_result(
                "set_represented_filename",
                with_window(app.driver.parts_mut().0, |w| {
                    w.set_represented_filename(path.map(Path::new))
                }),
            )
        })
    }

    /// Shows (`True`) or hides (`False`) the window's native chrome
    /// (titlebar + border) without changing its content area --
    /// [`quadraui::WindowControl::set_decorated`]. For an app that paints
    /// its own title bar: hide the native one first, so the two don't
    /// stack. Raises `InternalError` on the headless `TuiBackend` this
    /// `QuiApp` wraps -- same "real window needed" story
    /// [`Self::set_document_edited`]'s own doc gives; a `gtk`/`macos`/
    /// `win` `run_native` window backs this for real (`gtk4::Window::
    /// set_decorated` / toggling Win32's `WS_CAPTION` style bit / AppKit's
    /// `NSWindow.styleMask`).
    fn set_decorated(slf: Py<Self>, py: Python<'_>, decorated: bool) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_decorated")?;
        this.guarded(|app| {
            service_result(
                "set_decorated",
                with_window(app.driver.parts_mut().0, |w| w.set_decorated(decorated)),
            )
        })
    }

    /// Minimizes (iconifies) the window -- [`quadraui::WindowControl::minimize`].
    /// Raises `InternalError` on the headless `TuiBackend` this `QuiApp`
    /// wraps -- a terminal has no window to iconify -- the same "real
    /// window needed" story [`Self::set_document_edited`]'s own doc gives;
    /// a `gtk`/`macos`/`win` `run_native` window backs this for real.
    fn minimize(slf: Py<Self>, py: Python<'_>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "minimize")?;
        this.guarded(|app| {
            service_result(
                "minimize",
                with_window(app.driver.parts_mut().0, |w| w.minimize()),
            )
        })
    }

    /// Toggles the window between maximized and restored --
    /// [`Backend::toggle_window_maximize`]. Not a `WindowControl` method --
    /// it lives on `Backend` directly, so unlike every other method on
    /// this page there is no `with_window`/`Unsupported` fold: a backend
    /// with no window (the headless `TuiBackend` this `QuiApp` wraps,
    /// always) just answers `False`, the same no-op-not-error contract
    /// [`Backend::toggle_window_maximize`]'s own doc promises; `True`
    /// once the toggle actually applied on a real window.
    fn toggle_maximize(slf: Py<Self>, py: Python<'_>) -> PyResult<bool> {
        let mut this = guard_against_reentrant_call(&slf, py, "toggle_maximize")?;
        this.guarded(|app| Ok(app.driver.parts_mut().0.toggle_window_maximize()))
    }

    /// Requests this app's own run loop exit -- the generic "please
    /// close" signal behind an inline window-control close button,
    /// matching Electron's `window.close()`. Sets a flag
    /// [`AppLogic::handle`]/[`AppLogic::tick`] merge into a
    /// [`Reaction::Exit`] once the dispatch that called this returns --
    /// the same path an explicit top-level handler/tick return value
    /// already drives (see `run_native`'s own "a `Reaction::Exit`
    /// returned for any event other than `WindowClose`" doc), so this
    /// behaves identically whether the running app is this `QuiApp`'s own
    /// `step`/`run` loop or a real `run_tui`/`run_native` window.
    ///
    /// Unlike [`Self::minimize`]/[`Self::toggle_maximize`], there is no
    /// live backend call behind this: [`quadraui::WindowControl`] has no
    /// `close` method at all -- driving a GTK window's `close()` directly
    /// from inside dispatch re-enters the backend's own `close-request`
    /// handler on the same call stack and panics (see
    /// `vimcode::app::dialogs::window_close`'s doc for the exact trap),
    /// so quadraui's own apps close by asking the run loop to exit
    /// instead, and this does the same: a real window closes because the
    /// runner tears it down once its loop exits, not because something
    /// told the OS window to close directly.
    ///
    /// Calling this from inside the registered event handler raises
    /// [`ReentrantCallError`] -- call [`QuiAppActions::close`] (via
    /// [`QuiApp::actions`]) from a handler instead.
    fn close(slf: Py<Self>, py: Python<'_>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "close")?;
        this.guarded(|app| {
            app.driver.app().logic().pending_exit.set(true);
            Ok(())
        })
    }

    /// Begins an OS-native window drag-to-move gesture --
    /// [`Backend::begin_window_drag`] -- using the raw device/button/
    /// timestamp captured from the most recent primary-button press. For
    /// an app drawing its own client-side title bar: call from the
    /// registered handler (via [`QuiAppActions::begin_window_drag`]) when
    /// a `MouseDown` lands in the empty part of that band, outside any
    /// interactive segment (menu item, inline minimize/maximize/close
    /// button) -- same pattern `Backend::begin_window_drag`'s own doc
    /// describes. Returns `False` on a backend with no window (the
    /// headless `TuiBackend` this `QuiApp` wraps, always) or no primed
    /// press context; `True` once the drag request is armed.
    fn begin_window_drag(slf: Py<Self>, py: Python<'_>) -> PyResult<bool> {
        let mut this = guard_against_reentrant_call(&slf, py, "begin_window_drag")?;
        this.guarded(|app| Ok(app.driver.parts_mut().0.begin_window_drag()))
    }

    /// Begins an OS-native window resize gesture from `edge` --
    /// [`Backend::begin_window_resize`] -- same raw-press mechanism as
    /// [`Self::begin_window_drag`]. `edge` is one of `"north"`,
    /// `"south"`, `"east"`, `"west"`, `"north_east"`, `"north_west"`,
    /// `"south_east"`, `"south_west"` -- the same vocabulary
    /// [`Self::set_cursor`]'s own `edge` argument accepts. For an app
    /// drawing its own border: call when a `MouseDown` lands within
    /// resize-margin distance of an edge the app hit-tests itself.
    /// Returns `False` on a backend with no window or no primed press
    /// context; `True` once the resize request is armed.
    fn begin_window_resize(slf: Py<Self>, py: Python<'_>, edge: &str) -> PyResult<bool> {
        let mut this = guard_against_reentrant_call(&slf, py, "begin_window_resize")?;
        let edge = quadraui_binding_core::resize_edge(edge).map_err(|err| {
            InvalidDescriptorError::new_err(format!("begin_window_resize: {err}"))
        })?;
        this.guarded(|app| Ok(app.driver.parts_mut().0.begin_window_resize(edge)))
    }

    /// Sets (or replaces) the tray icon's image -- [`quadraui::backend::TrayService::set_icon`].
    /// `icon` is an [`ImageSource`] dict, e.g. `{"Path": "/path/to.png"}` or
    /// `{"Bytes": b"..."}` -- the same externally-tagged shape
    /// `quadraui::ImageSource`'s derived `Deserialize` accepts. Raises
    /// `InternalError` on every in-tree backend except a `gtk`/`macos`/
    /// `win` `run_native` window: TUI has no tray/status-bar concept at all
    /// ([`Backend::tray`] stays `None` there permanently).
    fn set_tray_icon(slf: Py<Self>, py: Python<'_>, icon: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_tray_icon")?;
        let icon: ImageSource = pythonize::depythonize(icon).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_tray_icon: invalid icon: {err}"))
        })?;
        this.guarded(|app| {
            service_result(
                "set_tray_icon",
                with_tray(app.driver.parts_mut().0, |t| t.set_icon(icon)),
            )
        })
    }

    /// Sets the tray icon's hover tooltip text -- [`quadraui::backend::TrayService::set_tooltip`].
    /// Same tray-less-on-TUI story as [`Self::set_tray_icon`].
    fn set_tray_tooltip(slf: Py<Self>, py: Python<'_>, tooltip: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_tray_tooltip")?;
        this.guarded(|app| {
            service_result(
                "set_tray_tooltip",
                with_tray(app.driver.parts_mut().0, |t| t.set_tooltip(tooltip)),
            )
        })
    }

    /// Attaches (or replaces) the tray icon's right-click/click menu --
    /// [`quadraui::backend::TrayService::set_menu`]. `items` decodes the same way
    /// `show_overlay`'s own `"context_menu"` `items` field does -- a list of
    /// [`ContextMenuItem`] dicts; an activated entry fires
    /// `UiEvent::ContextMenuItemActivated` the same way a right-click
    /// context menu's does. Same tray-less-on-TUI story as
    /// [`Self::set_tray_icon`].
    fn set_tray_menu(slf: Py<Self>, py: Python<'_>, items: &Bound<'_, PyList>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_tray_menu")?;
        let items: Vec<ContextMenuItem> =
            pythonize::depythonize(items.as_any()).map_err(|err| {
                InvalidDescriptorError::new_err(format!("set_tray_menu: invalid items: {err}"))
            })?;
        this.guarded(|app| {
            service_result(
                "set_tray_menu",
                with_tray(app.driver.parts_mut().0, |t| t.set_menu(&tray_menu(items))),
            )
        })
    }

    /// Hints the OS mouse-pointer glyph -- [`Backend::set_cursor`]. `shape`
    /// is one of `"default"`, `"resize"` (requires `edge`), `"text"`,
    /// `"pointer"`, `"grab"`, `"grabbing"`, `"crosshair"`, `"wait"`,
    /// `"not_allowed"`, `"col_resize"`, `"row_resize"`; `edge` (only
    /// meaningful for `"resize"`) is one of `"north"`, `"south"`,
    /// `"east"`, `"west"`, `"north_east"`, `"north_west"`, `"south_east"`,
    /// `"south_west"`. Returns whether the pointer glyph was actually
    /// applied -- `False` on the headless `TuiBackend`, which has no
    /// native pointer concept at all, same as [`Backend::set_cursor`]'s
    /// own "no window yet" case on a windowed backend.
    #[pyo3(signature = (shape, edge=None))]
    fn set_cursor(
        slf: Py<Self>,
        py: Python<'_>,
        shape: &str,
        edge: Option<&str>,
    ) -> PyResult<bool> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_cursor")?;
        let shape = parse_pointer_shape("set_cursor", shape, edge)?;
        this.guarded(|app| Ok(app.driver.parts_mut().0.set_cursor(shape)))
    }

    /// Moves keyboard focus to the widget `id` names -- [`Backend::set_focus`].
    /// Returns whether this actually changed anything, same shape as
    /// [`Self::set_cursor`]. An `id` that isn't a tab stop this frame still
    /// takes effect immediately, but is corrected back to "nothing focused"
    /// by the next render's own resync.
    ///
    /// Calling this from inside the registered event handler raises
    /// [`ReentrantCallError`] -- call [`QuiAppActions::set_focus`] (via
    /// [`QuiApp::actions`]) from a handler instead; that one has no return
    /// value for the same reason [`Self::set_cursor`]'s own doc gives for
    /// [`QuiAppActions::set_cursor`].
    fn set_focus(slf: Py<Self>, py: Python<'_>, id: &str) -> PyResult<bool> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_focus")?;
        this.guarded(|app| Ok(app.driver.parts_mut().0.set_focus(Some(WidgetId::new(id)))))
    }

    // ─── Theme, style & fonts ────────────────────────────────────────────

    /// This app's active [`quadraui::Theme`] -- [`Backend::theme`] -- as a
    /// `dict` with one entry per `Theme` field, each colour itself a
    /// `{"r":.., "g":.., "b":.., "a":..}` dict. Pair with [`Self::set_theme`]
    /// to read a field back after overriding only some of its neighbours.
    fn theme(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let theme = app.driver.backend().theme();
            pythonize::pythonize(py, &theme)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("theme: {err}")))
        })
    }

    /// Overrides one or more [`quadraui::Theme`] fields on this app's
    /// backend -- [`Backend::set_theme`] -- merged onto whatever the
    /// backend's current theme already has, so a caller only needs to name
    /// the fields it actually wants to change rather than restating all
    /// ~70. `overrides` keys must be real `Theme` field names (raises
    /// `InvalidDescriptorError` otherwise); each value is a
    /// `"#rrggbb"`/`"#rrggbbaa"` hex string, an `[r, g, b[, a]]` list/tuple,
    /// or a `{"r":.., "g":.., "b":.. [, "a":..]}` dict.
    ///
    /// Takes effect immediately on this app's own live backend, and is
    /// also replayed onto whichever real backend `run_tui`/`run_native`
    /// goes on to construct, via [`AppLogic::setup`] -- mirrors
    /// [`Self::register_accelerator`]'s replay contract.
    fn set_theme(slf: Py<Self>, py: Python<'_>, overrides: &Bound<'_, PyDict>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_theme")?;
        let keys = dict_keys(overrides)?;
        this.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            let theme = merge_overrides(backend.theme(), keys, |key| {
                let val = overrides
                    .get_item(key)
                    .map_err(|err| err.to_string())?
                    .expect("key was read from overrides.keys() above");
                theme_color_value(key, pyany_to_json(&val)?)
            })
            .map_err(|err| override_error_to_py("set_theme", err))?;
            backend.set_theme(theme);
            app_logic.host.theme = Some(theme);
            Ok(())
        })
    }

    /// This app's active [`quadraui::Style`] -- [`Backend::style`] -- as a
    /// `dict` with one entry per token (`focus_ring_width`, `padding`,
    /// `corner_radius`, `border_width`, `shadow_elevation`,
    /// `control_height`, `backdrop_opacity`).
    fn style(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let style = app.driver.backend().style();
            pythonize::pythonize(py, &style)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("style: {err}")))
        })
    }

    /// Overrides one or more [`quadraui::Style`] tokens --
    /// [`Backend::set_style`] -- merged onto the backend's current style
    /// the same way [`Self::set_theme`] merges `Theme` fields. `overrides`
    /// keys must be real `Style` field names. Replayed onto a later
    /// `run_tui`/`run_native` backend the same way `set_theme` is.
    fn set_style(&mut self, overrides: &Bound<'_, PyDict>) -> PyResult<()> {
        let keys = dict_keys(overrides)?;
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            let style = merge_overrides(backend.style(), keys, |key| {
                let val = overrides
                    .get_item(key)
                    .map_err(|err| err.to_string())?
                    .expect("key was read from overrides.keys() above");
                pyany_to_json(&val)
            })
            .map_err(|err| override_error_to_py("set_style", err))?;
            backend.set_style(style);
            app_logic.host.style = Some(style);
            Ok(())
        })
    }

    /// Registers a named style set under `name` -- the CSS-class analogue
    /// of [`Self::set_theme`]'s whole-app override. `overrides` takes the
    /// same keys a layout node's own `"style"` dict does -- every
    /// `quadraui::Theme` colour field and every `quadraui::Style` metric
    /// field, under that field's own name, plus `"bg"`/`"fg"`/`"border"`/
    /// `"accent"` as the semantic aliases for `Theme::background`/
    /// `foreground`/`border_fg`/`accent_fg` (an unknown key raises
    /// `InvalidDescriptorError`; see `quadraui_binding_core::layout::
    /// StyleOverride`'s own doc for the full token list). Any node in any
    /// later frame's tree then
    /// names the set through its own `"class"` key -- a single name, a
    /// whitespace-separated string of them, or a list -- instead of
    /// restating the same tokens inline on every node that wants them.
    ///
    /// Several classes merge left to right (a later name wins a token an
    /// earlier one also named), and the node's own inline `"style"` dict
    /// beats all of them. A class name no set was ever defined under is
    /// ignored rather than raising, the same unknown-key policy an
    /// unrecognised sibling key on a node dict gets.
    ///
    /// Four sets exist before any call here -- `"primary"`, `"secondary"`,
    /// `"danger"`, `"subtle"` -- each derived from the app's live `Theme`
    /// (so they follow a [`Self::set_theme`] call) rather than from fixed
    /// colours. Defining one of those names replaces it.
    ///
    /// Redefining a set applies from the next frame on: nothing caches a
    /// resolved override. This requests a repaint immediately
    /// ([`Backend::request_frame_in`]) on whichever backend this app is
    /// driving at the call site -- for a call from top-level script code
    /// before `run_tui`/`run_native` starts (or from `step`/`run`), that is
    /// the only backend this app has, so there is no other loop around to
    /// nudge.
    ///
    /// Call from top-level script code only, never from inside the
    /// registered event handler or render callback -- see
    /// `show_overlay`'s own doc for why (the same `ReentrantCallError`
    /// applies here). From inside a handler, call
    /// [`QuiAppActions::define_style`] (via [`Self::actions`]) instead --
    /// that path flushes against the real backend a running `run_tui`/
    /// `run_native` loop is driving, so its `request_frame_in` call
    /// repaints that loop rather than a backend nothing is reading from.
    fn define_style(
        slf: Py<Self>,
        py: Python<'_>,
        name: &str,
        overrides: &Bound<'_, PyDict>,
    ) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "define_style")?;
        validate_style_set_name("define_style", name).map_err(decode_error_to_py)?;
        let json = pyany_to_json(overrides.as_any())
            .map_err(|err| InvalidDescriptorError::new_err(format!("define_style: {err}")))?;
        let parsed = decode_style_overrides("define_style", &json).map_err(decode_error_to_py)?;
        this.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            app_logic.host.style_sets.define(name, parsed);
            backend.request_frame_in(Duration::ZERO);
            Ok(())
        })
    }

    /// Every style-set name currently registered, sorted -- the four
    /// built-ins plus whatever [`Self::define_style`] has added.
    fn style_set_names(&mut self) -> PyResult<Vec<String>> {
        self.guarded(|app| {
            Ok(app
                .driver
                .app()
                .logic()
                .host
                .style_sets
                .names()
                .into_iter()
                .map(str::to_owned)
                .collect())
        })
    }

    /// Syncs the nerd-fonts flag -- [`Backend::set_nerd_fonts`] -- so
    /// icon-bearing surfaces render `Icon::glyph` when `enabled` rather
    /// than `Icon::fallback`. Replayed onto a later `run_tui`/`run_native`
    /// backend the same way `set_theme` is.
    fn set_nerd_fonts(&mut self, enabled: bool) -> PyResult<()> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.set_nerd_fonts(enabled);
            app_logic.host.nerd_fonts = Some(enabled);
            Ok(())
        })
    }

    /// Whatever was last handed to [`Self::set_nerd_fonts`] --
    /// [`Backend::nerd_fonts_enabled`].
    fn nerd_fonts_enabled(&mut self) -> PyResult<bool> {
        self.guarded(|app| Ok(app.driver.backend().nerd_fonts_enabled()))
    }

    /// Overrides the font that paints editor content --
    /// [`Backend::set_editor_font`]. No-op on the headless `TuiBackend`
    /// (a fixed-cell backend has no font concept), but still recorded and
    /// replayed onto a later `run_tui`/`run_native` backend the same way
    /// `set_theme` is -- so a GTK/macOS/Win-GUI window opened afterwards
    /// picks it up.
    fn set_editor_font(&mut self, family: &str, size_pt: f32) -> PyResult<()> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.set_editor_font(family, size_pt);
            app_logic.host.editor_font = Some((family.to_string(), size_pt));
            Ok(())
        })
    }

    /// Overrides the font that paints chrome -- [`Backend::set_ui_font`].
    /// Same no-op-on-TUI-but-still-replayed contract as
    /// [`Self::set_editor_font`].
    fn set_ui_font(&mut self, font_desc: &str) -> PyResult<()> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.set_ui_font(font_desc);
            app_logic.host.ui_font = Some(font_desc.to_string());
            Ok(())
        })
    }

    /// Registers `bytes` (raw TTF/OTF data) with the platform font manager
    /// -- [`Backend::register_font_from_memory`]. Returns the family
    /// name(s) it registered under, or `None` on the headless `TuiBackend`
    /// (a fixed-cell backend has no font concept) or if `bytes` isn't a
    /// font this backend's platform font manager can parse. Recorded and
    /// re-registered onto a later `run_tui`/`run_native` backend the same
    /// way `set_theme` is.
    fn register_font_from_memory(&mut self, bytes: Vec<u8>) -> PyResult<Option<Vec<String>>> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            let families = backend.register_font_from_memory(&bytes);
            app_logic.host.registered_fonts.push(bytes);
            Ok(families)
        })
    }

    /// Sets the fallback font family consulted when the primary font can't
    /// cover a character -- [`Backend::set_nerd_font_fallback`]. Same
    /// no-op-on-TUI-but-still-replayed contract as
    /// [`Self::set_editor_font`].
    fn set_nerd_font_fallback(&mut self, family: &str) -> PyResult<()> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            backend.set_nerd_font_fallback(family);
            app_logic.host.nerd_font_fallback = Some(family.to_string());
            Ok(())
        })
    }

    /// Test-oriented override for [`BindingHost::now_ms`] -- the headless
    /// clock [`PyAppLogic::drive_hover_tooltip`] feeds
    /// [`BindingHost::drive_hover_tooltip`]'s own `now_ms` parameter.
    /// `ms=<int>` pins it to that absolute millisecond value until the next
    /// call to this method; `ms=None` (the default) reverts to the real
    /// wall clock. Lets a test drive the hover-tooltip delay and
    /// auto-dismiss deadlines deterministically -- advancing past
    /// `tooltip_delay_ms`/`tooltip_auto_dismiss_ms` by raising `ms` --
    /// instead of a real `time.sleep`.
    #[pyo3(signature = (ms=None))]
    fn set_test_clock_ms(&mut self, ms: Option<u64>) -> PyResult<()> {
        self.guarded(|app| {
            let (_backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            app_logic.host.set_test_clock_ms(ms);
            Ok(())
        })
    }

    /// Whether `family` is already installed on this platform as a system
    /// font -- [`Backend::has_font_family`]. Always `None` on the headless
    /// `TuiBackend` -- see that method's own doc for why `None` means
    /// "don't know", never "false".
    fn has_font_family(&mut self, family: &str) -> PyResult<Option<bool>> {
        self.guarded(|app| Ok(app.driver.backend().has_font_family(family)))
    }

    /// Steers the hardware caret to `shape` (`"block"`, `"bar"`, or
    /// `"underline"`) -- [`Backend::set_caret_shape`]. On the headless
    /// `TuiBackend` this always writes a DECSCUSR escape sequence to real
    /// stdout regardless of whether a real terminal is attached (see that
    /// method's own doc) -- harmless under `pytest`'s captured stdout, but
    /// not something a driver test can observe landing anywhere.
    fn set_caret_shape(&mut self, shape: &str) -> PyResult<()> {
        let shape = caret_shape(shape)
            .map_err(|err| InvalidDescriptorError::new_err(format!("set_caret_shape: {err}")))?;
        self.guarded(|app| {
            app.driver.parts_mut().0.set_caret_shape(shape);
            Ok(())
        })
    }

    /// RGB colour painted at one headless-backend cell, read back as
    /// `((fg_r, fg_g, fg_b), (bg_r, bg_g, bg_b))` --
    /// [`quadraui::tui::testing::TuiDriver::style_at`]. `None` if `(x, y)`
    /// is outside the current viewport. Exists so a test can prove
    /// `set_theme`/`set_style` actually changed what gets painted, not
    /// just what `theme()`/`style()` read back -- every in-tree rasteriser
    /// paints an RGB colour via `quadraui::tui::ratatui_color`, so the
    /// `(0, 0, 0)` fallback below is purely defensive.
    fn cell_colors(&mut self, x: u16, y: u16) -> PyResult<Option<CellColors>> {
        self.guarded(|app| {
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            let Some(style) = app.driver.style_at(x, y) else {
                return Ok(None);
            };
            Ok(Some((ratatui_rgb(style.fg), ratatui_rgb(style.bg))))
        })
    }

    // ─── Platform services ───────────────────────────────────────────────
    //
    // Every method below resolves `quadraui::PlatformServices` off this
    // `QuiApp`'s own headless `TuiBackend` -- the same "never off whatever
    // backend a `run_native` call opened" restriction
    // `register_global_shortcut`'s doc above explains, for the same reason:
    // `run_native` moves this app's `PyAppLogic` into a brand-new GTK/macOS/
    // Win backend by value and leaves this `QuiApp` no handle back to it.
    // `TuiPlatformServices` (`quadraui::tui::services`) is a genuine,
    // non-stub implementation for every method here -- see that module's
    // doc for exactly what each one does on a terminal (a real opener
    // shell-out, a real BEL, a nested draw-and-read loop over a `compose`
    // controller for the three dialogs/picker).

    /// Queues scripted input for the next nested dialog/picker loop a
    /// `show_file_open_dialog`/`show_file_save_dialog`/`show_folder_dialog`
    /// call drives -- [`quadraui::tui::testing::TuiDriver::queue_dialog_events`].
    /// `events` decodes the same way `push_event`'s single dict does, one
    /// [`UiEvent`] per list entry. With nothing queued, the very first
    /// event the nested loop synthesizes is Escape, so an un-driven dialog
    /// call resolves to `None` (cancelled) rather than hanging -- queue a
    /// script here first when a test wants a real confirmed path/choice
    /// instead.
    fn queue_dialog_events(&mut self, events: &Bound<'_, PyList>) -> PyResult<()> {
        let events: Vec<UiEvent> = pythonize::depythonize(events.as_any()).map_err(|err| {
            InvalidDescriptorError::new_err(format!(
                "queue_dialog_events: invalid descriptor: {err}"
            ))
        })?;
        self.guarded(|app| {
            app.driver.queue_dialog_events(events);
            Ok(())
        })
    }

    /// Opens a file-open picker -- [`quadraui::PlatformServices::show_file_open_dialog`].
    /// On the headless `TuiBackend` this drives
    /// [`quadraui::compose::FilePicker`] through a nested
    /// draw-and-read loop fed by [`Self::queue_dialog_events`] (or Escape
    /// immediately, with nothing queued). Returns the confirmed path, or
    /// `None` on cancel. `filters` is a list of `(label, [ext, ...])`
    /// pairs, e.g. `[("Rust", ["rs"])]`.
    ///
    /// Blocking, so only callable from top-level script code: from inside
    /// a handler it raises [`ReentrantCallError`] -- call
    /// [`QuiAppActions::show_file_open_dialog`] (via [`QuiApp::actions`])
    /// there instead.
    #[pyo3(signature = (title=None, initial_dir=None, filters=None))]
    fn show_file_open_dialog(
        slf: Py<Self>,
        py: Python<'_>,
        title: Option<String>,
        initial_dir: Option<String>,
        filters: Option<Vec<(String, Vec<String>)>>,
    ) -> PyResult<Option<String>> {
        let mut this = guard_against_reentrant_call(&slf, py, "show_file_open_dialog")?;
        this.guarded(|app| {
            let opts = FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename: None,
                filters: filters.unwrap_or_default(),
            };
            Ok(app
                .driver
                .backend()
                .services()
                .show_file_open_dialog(opts)
                .map(|p| p.display().to_string()))
        })
    }

    /// Opens a file-save picker -- [`quadraui::PlatformServices::show_file_save_dialog`].
    /// Same nested-loop/`queue_dialog_events` story as
    /// [`Self::show_file_open_dialog`]; `initial_filename` seeds the
    /// picker's query field. Same handler restriction as
    /// [`Self::show_file_open_dialog`] -- use
    /// [`QuiAppActions::show_file_save_dialog`] from a handler.
    #[pyo3(signature = (title=None, initial_dir=None, initial_filename=None, filters=None))]
    fn show_file_save_dialog(
        slf: Py<Self>,
        py: Python<'_>,
        title: Option<String>,
        initial_dir: Option<String>,
        initial_filename: Option<String>,
        filters: Option<Vec<(String, Vec<String>)>>,
    ) -> PyResult<Option<String>> {
        let mut this = guard_against_reentrant_call(&slf, py, "show_file_save_dialog")?;
        this.guarded(|app| {
            let opts = FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename,
                filters: filters.unwrap_or_default(),
            };
            Ok(app
                .driver
                .backend()
                .services()
                .show_file_save_dialog(opts)
                .map(|p| p.display().to_string()))
        })
    }

    /// Opens a directory picker -- [`quadraui::PlatformServices::show_folder_open_dialog`].
    /// Same nested-loop/`queue_dialog_events` story as
    /// [`Self::show_file_open_dialog`], but drives
    /// [`quadraui::compose::FolderPicker`] instead of
    /// `FilePicker`. Same handler restriction as
    /// [`Self::show_file_open_dialog`] -- use
    /// [`QuiAppActions::show_folder_dialog`] from a handler.
    #[pyo3(signature = (title=None, initial_dir=None))]
    fn show_folder_dialog(
        slf: Py<Self>,
        py: Python<'_>,
        title: Option<String>,
        initial_dir: Option<String>,
    ) -> PyResult<Option<String>> {
        let mut this = guard_against_reentrant_call(&slf, py, "show_folder_dialog")?;
        this.guarded(|app| {
            let opts = FileDialogOptions {
                title,
                initial_dir: initial_dir.map(PathBuf::from),
                initial_filename: None,
                filters: Vec::new(),
            };
            Ok(app
                .driver
                .backend()
                .services()
                .show_folder_open_dialog(opts)
                .map(|p| p.display().to_string()))
        })
    }

    /// Opens the platform's "Open With… Other…" picker for `path`
    /// (blocking) -- [`quadraui::PlatformServices::choose_handler`].
    /// Returns the chosen app as a `{"id": str, "name": str, "is_default":
    /// bool}` dict, or `None` on cancel. On the headless `TuiBackend` this
    /// drives a nested [`quadraui::compose::MessageDialog`] loop fed by
    /// [`Self::queue_dialog_events`] (or Escape immediately, with nothing
    /// queued) -- same nested-loop/`queue_dialog_events` story as
    /// [`Self::show_file_open_dialog`], one button per
    /// [`Self::list_handlers`] entry plus a trailing Cancel. Raises
    /// `InternalError` when [`Self::list_handlers`] itself would.
    fn choose_handler(&mut self, py: Python<'_>, path: &str) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let chosen = app
                .driver
                .backend()
                .services()
                .choose_handler(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("choose_handler: {err:?}")))?;
            pythonize::pythonize(py, &chosen)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("choose_handler: {err}")))
        })
    }

    /// Dispatches a system notification --
    /// [`quadraui::PlatformServices::send_notification`]. On the headless
    /// `TuiBackend` this is a genuine best-effort degrade (an OSC 9/777
    /// escape sequence, falling back to a native `osascript`/`notify-send`
    /// spawn only when that write didn't even reach a terminal), not a
    /// no-op -- see `quadraui::tui::services`'s module doc's
    /// "Notifications" section. Raises [`InternalError`] when this call is
    /// known to have failed to reach any notification channel at all.
    #[pyo3(signature = (title, body, urgent=false, silent=false, tag=None))]
    fn send_notification(
        slf: Py<Self>,
        py: Python<'_>,
        title: String,
        body: String,
        urgent: bool,
        silent: bool,
        tag: Option<String>,
    ) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "send_notification")?;
        this.guarded(|app| {
            let mut n = Notification::new(title, body).with_silent(silent);
            if let Some(tag) = tag {
                n = n.with_tag(tag);
            }
            n.urgent = urgent;
            service_result(
                "send_notification",
                app.driver.backend().services().send_notification(n),
            )
        })
    }

    /// Opens `url` in the platform's default browser --
    /// [`quadraui::PlatformServices::open_url_result`] (the fallible twin
    /// of `open_url`, used here so a genuine failure raises instead of
    /// being silently swallowed). On the headless `TuiBackend` this shells
    /// out to `xdg-open`/`open`/`cmd /c start`, falling back to an OSC 8
    /// hyperlink -- see `quadraui::tui::services`'s module doc's "URL
    /// opening" section. Raises `InternalError` only when neither leg
    /// reached anything.
    fn open_url(&mut self, url: &str) -> PyResult<()> {
        self.guarded(|app| {
            app.driver
                .backend()
                .services()
                .open_url_result(url)
                .map_err(|err| InternalError::new_err(format!("open_url: {err:?}")))
        })
    }

    /// Reveals `path` in the platform's file manager with it selected --
    /// [`quadraui::PlatformServices::reveal_in_file_manager`]. On the
    /// headless `TuiBackend` this reaches the desktop session underneath
    /// the terminal (`open -R` / Explorer `/select,` / D-Bus `ShowItems`,
    /// falling back to opening the parent directory) -- a terminal itself
    /// has no file-manager window, but the session running it usually
    /// does. Raises `InternalError` when no such session is reachable.
    ///
    /// Like every other method restricted this way, calling this from
    /// inside the registered event handler or render callback raises
    /// `ReentrantCallError` the same way `show_overlay`'s own doc
    /// describes — call [`QuiAppActions::reveal_in_file_manager`] (via
    /// [`QuiApp::actions`]) from a handler instead.
    fn reveal_in_file_manager(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "reveal_in_file_manager")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .reveal_in_file_manager(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("reveal_in_file_manager: {err:?}")))
        })
    }

    /// Opens `path` with the platform's default handler for its type --
    /// [`quadraui::PlatformServices::open_path`]. Distinct from
    /// [`Self::open_url`]: this takes a filesystem path, not a URL. Same
    /// shell-out story as `open_url` on the headless `TuiBackend`. Raises
    /// `InternalError` when no opener is reachable.
    ///
    /// Same handler restriction as `reveal_in_file_manager` — call
    /// [`QuiAppActions::open_path`] (via [`QuiApp::actions`]) from a
    /// handler instead.
    fn open_path(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "open_path")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .open_path(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("open_path: {err:?}")))
        })
    }

    /// Moves `path` to the platform trash/recycle bin --
    /// [`quadraui::PlatformServices::move_to_trash`]. Genuinely full
    /// support on the headless `TuiBackend`, not a degrade -- the
    /// cross-platform `trash` crate needs only a filesystem, no live
    /// desktop session. Raises `InternalError` on a real filesystem
    /// failure.
    ///
    /// Same handler restriction as `reveal_in_file_manager` — call
    /// [`QuiAppActions::move_to_trash`] (via [`QuiApp::actions`]) from a
    /// handler instead.
    fn move_to_trash(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "move_to_trash")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .move_to_trash(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("move_to_trash: {err:?}")))
        })
    }

    /// Restores `path` from the platform trash/recycle bin back to its
    /// original location -- [`quadraui::PlatformServices::restore_from_trash`],
    /// the inverse of [`Self::move_to_trash`]. Full support on the headless
    /// `TuiBackend` built for Windows or Linux (any freedesktop.org
    /// trash-spec host) -- same filesystem-only story as `move_to_trash`
    /// there. Raises `InternalError` both on a real filesystem failure and
    /// when no trashed item matches `path` (nothing to restore), or when
    /// built for macOS, where no programmatic trash listing/restore API
    /// exists to delegate to.
    ///
    /// Same handler restriction as `reveal_in_file_manager` — call
    /// [`QuiAppActions::restore_from_trash`] (via [`QuiApp::actions`]) from
    /// a handler instead.
    fn restore_from_trash(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "restore_from_trash")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .restore_from_trash(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("restore_from_trash: {err:?}")))
        })
    }

    /// Lists the OS's registered handler apps for `path`'s file type,
    /// default first -- [`quadraui::PlatformServices::list_handlers`], the
    /// data [`Self::choose_handler`]'s picker and an "Open With ▸" submenu
    /// both need. Real only on freedesktop.org-Unix (shells out to
    /// `xdg-mime`/`gio` -- see `quadraui::platform::handlers`'s doc);
    /// raises `InternalError` wrapping `Unsupported` everywhere else,
    /// including on a headless `TuiBackend` with no such tooling
    /// installed.
    ///
    /// Same handler restriction as `reveal_in_file_manager` -- call
    /// [`QuiAppActions::list_handlers`] (via [`QuiApp::actions`]) from a
    /// handler instead.
    fn list_handlers(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<Py<PyAny>> {
        let mut this = guard_against_reentrant_call(&slf, py, "list_handlers")?;
        this.guarded(|app| {
            let handlers = app
                .driver
                .backend()
                .services()
                .list_handlers(Path::new(path))
                .map_err(|err| InternalError::new_err(format!("list_handlers: {err:?}")))?;
            pythonize::pythonize(py, &handlers)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("list_handlers: {err}")))
        })
    }

    /// Opens `path` with a specific handler app, by id --
    /// [`quadraui::PlatformServices::open_with`], [`Self::list_handlers`]'s
    /// write side. Distinct from [`Self::open_path`]: that always opens
    /// the *default* handler; `handler_id` here is typically one
    /// [`Self::list_handlers`] or [`Self::choose_handler`] just reported.
    /// Raises `InternalError` when no launcher reaches it.
    ///
    /// Same handler restriction as `reveal_in_file_manager` -- call
    /// [`QuiAppActions::open_with`] (via [`QuiApp::actions`]) from a
    /// handler instead.
    fn open_with(slf: Py<Self>, py: Python<'_>, path: &str, handler_id: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "open_with")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .open_with(Path::new(path), handler_id)
                .map_err(|err| InternalError::new_err(format!("open_with: {err:?}")))
        })
    }

    /// Suspends the live terminal session and hands it to `argv[0]`
    /// (with `argv[1..]` as its arguments), blocking until the child
    /// exits, then restores the session --
    /// [`quadraui::PlatformServices::run_in_terminal`]. The
    /// `$EDITOR`/`$PAGER`/subshell shape: raw mode and the alternate
    /// screen are left so the child inherits a normal terminal directly,
    /// then re-negotiated and a full repaint forced once it exits. A
    /// nonzero exit from the child is not itself a failure; raises
    /// `InternalError` only when the terminal can't be suspended/resumed
    /// or the child can't be spawned at all.
    ///
    /// **Headless before `run_tui`**: with no live session yet
    /// negotiated, this raises `InternalError` wrapping
    /// `BackendError::Unsupported` -- same "no terminal to suspend" gap
    /// as calling it before any terminal was ever opened. Call
    /// [`QuiAppActions::run_in_terminal`] (via [`QuiApp::actions`]) from
    /// a running handler instead, same handler restriction as
    /// `reveal_in_file_manager`.
    #[pyo3(signature = (argv))]
    fn run_in_terminal(slf: Py<Self>, py: Python<'_>, argv: Vec<String>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "run_in_terminal")?;
        this.guarded(|app| {
            app.driver
                .backend()
                .services()
                .run_in_terminal(&argv)
                .map_err(|err| InternalError::new_err(format!("run_in_terminal: {err:?}")))
        })
    }

    /// Lists every item currently in the platform trash/recycle bin --
    /// [`quadraui::PlatformServices::list_trash`] -- as a list of
    /// `{"id": str, "original_path": str, "time_deleted": int}` dicts, the
    /// enumeration side of [`Self::move_to_trash`]/[`Self::restore_from_trash`]'s
    /// write side. Same full support on the headless `TuiBackend` built
    /// for Windows or Linux those two already have, and the identical
    /// `InternalError` on macOS where no listing API exists. Raises
    /// `InternalError` on a real filesystem failure too.
    ///
    /// Same handler restriction as `reveal_in_file_manager` -- call
    /// [`QuiAppActions::list_trash`] (via [`QuiApp::actions`]) from a
    /// handler instead.
    fn list_trash(slf: Py<Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let mut this = guard_against_reentrant_call(&slf, py, "list_trash")?;
        this.guarded(|app| {
            let items = app
                .driver
                .backend()
                .services()
                .list_trash()
                .map_err(|err| InternalError::new_err(format!("list_trash: {err:?}")))?;
            pythonize::pythonize(py, &items)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("list_trash: {err}")))
        })
    }

    /// Rings the terminal bell -- [`quadraui::PlatformServices::beep`].
    /// Writes BEL (`\x07`) to both stdout and (Unix) `/dev/tty`; harmless
    /// under `pytest`'s captured stdout, but not itself observable from a
    /// driver test -- a terminal bell is this method's own "manual
    /// verification" story.
    fn beep(&mut self) -> PyResult<()> {
        self.guarded(|app| {
            app.driver
                .backend()
                .services()
                .beep()
                .map_err(|err| InternalError::new_err(format!("beep: {err:?}")))
        })
    }

    /// The OS-level light/dark preference, accent colour, and
    /// high-contrast setting, as a `{"dark": bool, "accent": ... or None,
    /// "high_contrast": bool, "reduce_motion": bool}` dict --
    /// [`quadraui::PlatformServices::system_theme`]. On the headless
    /// `TuiBackend` this is an environment-only heuristic
    /// (`$COLORFGBG`, parsed the same way `quadraui::tui::caps::detect_system_theme`
    /// does) -- `accent` is always `None` and `high_contrast`/
    /// `reduce_motion` are always `False` there, since no terminal exposes
    /// either signal. Raises `InternalError` when `$COLORFGBG` is unset or
    /// unparseable -- a terminal that never sets it genuinely gives no
    /// signal to report.
    fn system_theme(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let theme = app
                .driver
                .backend()
                .services()
                .system_theme()
                .map_err(|err| InternalError::new_err(format!("system_theme: {err:?}")))?;
            pythonize::pythonize(py, &theme)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("system_theme: {err}")))
        })
    }

    /// This app's platform identifier -- [`quadraui::PlatformServices::platform_name`].
    /// Always `"tui"` here: every method on this page resolves services
    /// off this `QuiApp`'s own headless `TuiBackend`, never a native
    /// `run_native` window (see this section's own header doc).
    fn platform_name(&mut self) -> PyResult<&'static str> {
        self.guarded(|app| Ok(app.driver.backend().services().platform_name()))
    }

    // ─── Platform services: update, power-save, login item, protocol,
    // crash reporter, drag-out, recent docs/dock menu/jump list ──────────
    //
    // Every method below is argument conversion + one
    // `quadraui_binding_core::services` call + `service_error_to_py` --
    // see that module's own doc for why the actual service-building logic
    // (parsing `kind` strings, collapsing `BackendError`, minting an opaque
    // handle) lives there rather than here. Every one of these raises
    // `UnsupportedError` on the headless `TuiBackend`, which implements
    // none of them -- see `quadraui::tui::services`'s module doc for which
    // `PlatformServices` methods it does implement. `apply_on_quit`,
    // `end_power_save_block`, `set_login_item`,
    // `set_as_default_protocol_client`, `remove_as_default_protocol_client`,
    // `begin_drag_out`, `add_recent_document`, `clear_recent_documents`,
    // `set_dock_menu`, and `set_jump_list` have no return value a caller
    // needs synchronously, so each has a [`QuiAppActions`] mirror (via
    // [`Self::actions`]) for use from inside a registered handler, the same
    // handler restriction `show_overlay`'s own doc describes.
    // `check_for_update`, `download_and_stage`, `begin_power_save_block`,
    // `login_item_enabled`, and `is_default_protocol_client` each return a
    // value a caller needs right away, so they have no `QuiAppActions`
    // mirror -- same reason `QuiAppActions::set_theme`'s doc gives for why
    // it can't just forward to a live backend at queue time.

    /// Queries `feed_url` for a newer version, as a `{"version": str,
    /// "notes": str, "url": str, "signature": str}` dict (or `None` when
    /// nothing newer is published) --
    /// [`quadraui_binding_core::update_check_for_update`].
    fn check_for_update(&mut self, py: Python<'_>, feed_url: &str) -> PyResult<Py<PyAny>> {
        self.guarded(|app| {
            let info = update_check_for_update(app.driver.backend().services(), feed_url)
                .map_err(|err| service_error_to_py("check_for_update", err))?;
            pythonize::pythonize(py, &info)
                .map(|v| v.unbind())
                .map_err(|err| InternalError::new_err(format!("check_for_update: {err}")))
        })
    }

    /// Downloads and stages `info` (the dict [`Self::check_for_update`]
    /// returned), returning an opaque handle for a later
    /// [`Self::apply_on_quit`] call -- [`quadraui_binding_core::update_download_and_stage`].
    fn download_and_stage(&mut self, info: &Bound<'_, PyDict>) -> PyResult<u64> {
        let info: UpdateInfoWire = pythonize::depythonize(info.as_any()).map_err(|err| {
            InvalidDescriptorError::new_err(format!("download_and_stage: invalid info: {err}"))
        })?;
        self.guarded(|app| {
            update_download_and_stage(app.driver.backend().services(), info)
                .map_err(|err| service_error_to_py("download_and_stage", err))
        })
    }

    /// Installs the update staged under `handle` --
    /// [`quadraui_binding_core::update_apply_on_quit`]. `handle` is
    /// consumed: a second call with the same value raises
    /// `InvalidDescriptorError`.
    ///
    /// Call [`QuiAppActions::apply_on_quit`] (via [`Self::actions`]) from a
    /// handler instead.
    fn apply_on_quit(slf: Py<Self>, py: Python<'_>, handle: u64) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "apply_on_quit")?;
        this.guarded(|app| {
            update_apply_on_quit(app.driver.backend().services(), handle)
                .map_err(|err| service_error_to_py("apply_on_quit", err))
        })
    }

    /// Starts a sleep/suspend inhibitor of the kind named by `kind`
    /// (`"prevent_display_sleep"` or `"prevent_app_suspension"`), returning
    /// an opaque handle for a later [`Self::end_power_save_block`] call --
    /// [`quadraui_binding_core::begin_power_save_block`].
    fn begin_power_save_block(&mut self, kind: &str) -> PyResult<u64> {
        self.guarded(|app| {
            begin_power_save_block(app.driver.backend().services(), kind)
                .map_err(|err| service_error_to_py("begin_power_save_block", err))
        })
    }

    /// Ends the sleep/suspend inhibitor started under `handle` --
    /// [`quadraui_binding_core::end_power_save_block`]. `handle` is
    /// consumed, the same one-shot story [`Self::apply_on_quit`]'s doc
    /// describes.
    ///
    /// Call [`QuiAppActions::end_power_save_block`] (via [`Self::actions`])
    /// from a handler instead.
    fn end_power_save_block(slf: Py<Self>, py: Python<'_>, handle: u64) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "end_power_save_block")?;
        this.guarded(|app| {
            end_power_save_block(app.driver.backend().services(), handle)
                .map_err(|err| service_error_to_py("end_power_save_block", err))
        })
    }

    /// Registers (`enabled=True`) or unregisters (`enabled=False`) this app
    /// to launch at login -- [`quadraui_binding_core::set_login_item`].
    /// `open_hidden`/`args` are ignored when `enabled` is `False`.
    ///
    /// Call [`QuiAppActions::set_login_item`] (via [`Self::actions`]) from
    /// a handler instead.
    #[pyo3(signature = (enabled, open_hidden=false, args=Vec::new()))]
    fn set_login_item(
        slf: Py<Self>,
        py: Python<'_>,
        enabled: bool,
        open_hidden: bool,
        args: Vec<String>,
    ) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_login_item")?;
        this.guarded(|app| {
            set_login_item(app.driver.backend().services(), enabled, open_hidden, args)
                .map_err(|err| service_error_to_py("set_login_item", err))
        })
    }

    /// Whether this app is currently registered to launch at login --
    /// [`quadraui_binding_core::login_item_enabled`].
    fn login_item_enabled(&mut self) -> PyResult<bool> {
        self.guarded(|app| {
            login_item_enabled(app.driver.backend().services())
                .map_err(|err| service_error_to_py("login_item_enabled", err))
        })
    }

    /// Registers this app as the OS-level default handler for `scheme` --
    /// [`quadraui_binding_core::set_as_default_protocol_client`].
    ///
    /// Call [`QuiAppActions::set_as_default_protocol_client`] (via
    /// [`Self::actions`]) from a handler instead.
    fn set_as_default_protocol_client(slf: Py<Self>, py: Python<'_>, scheme: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_as_default_protocol_client")?;
        this.guarded(|app| {
            set_as_default_protocol_client(app.driver.backend().services(), scheme)
                .map_err(|err| service_error_to_py("set_as_default_protocol_client", err))
        })
    }

    /// Whether this app is currently the OS-level default handler for
    /// `scheme` -- [`quadraui_binding_core::is_default_protocol_client`].
    fn is_default_protocol_client(&mut self, scheme: &str) -> PyResult<bool> {
        self.guarded(|app| {
            is_default_protocol_client(app.driver.backend().services(), scheme)
                .map_err(|err| service_error_to_py("is_default_protocol_client", err))
        })
    }

    /// Unregisters this app as the OS-level default handler for `scheme` --
    /// [`quadraui_binding_core::remove_as_default_protocol_client`].
    ///
    /// Call [`QuiAppActions::remove_as_default_protocol_client`] (via
    /// [`Self::actions`]) from a handler instead.
    fn remove_as_default_protocol_client(
        slf: Py<Self>,
        py: Python<'_>,
        scheme: &str,
    ) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "remove_as_default_protocol_client")?;
        this.guarded(|app| {
            remove_as_default_protocol_client(app.driver.backend().services(), scheme)
                .map_err(|err| service_error_to_py("remove_as_default_protocol_client", err))
        })
    }

    /// Starts an OS-level drag of `files`/`text` out of this app's window
    /// -- [`quadraui_binding_core::begin_drag_out`]. At least one of
    /// `files`/`text` must be given.
    ///
    /// Call [`QuiAppActions::begin_drag_out`] (via [`Self::actions`]) from
    /// a handler instead.
    #[pyo3(signature = (files=Vec::new(), text=None))]
    fn begin_drag_out(
        slf: Py<Self>,
        py: Python<'_>,
        files: Vec<String>,
        text: Option<String>,
    ) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "begin_drag_out")?;
        this.guarded(|app| {
            begin_drag_out(app.driver.backend().services(), files, text)
                .map_err(|err| service_error_to_py("begin_drag_out", err))
        })
    }

    /// Adds `path` to the OS "recent documents" list --
    /// [`quadraui_binding_core::add_recent_document`].
    ///
    /// Call [`QuiAppActions::add_recent_document`] (via [`Self::actions`])
    /// from a handler instead.
    fn add_recent_document(slf: Py<Self>, py: Python<'_>, path: &str) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "add_recent_document")?;
        this.guarded(|app| {
            add_recent_document(app.driver.backend().services(), path)
                .map_err(|err| service_error_to_py("add_recent_document", err))
        })
    }

    /// Clears the OS "recent documents" list --
    /// [`quadraui_binding_core::clear_recent_documents`].
    ///
    /// Call [`QuiAppActions::clear_recent_documents`] (via
    /// [`Self::actions`]) from a handler instead.
    fn clear_recent_documents(slf: Py<Self>, py: Python<'_>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "clear_recent_documents")?;
        this.guarded(|app| {
            clear_recent_documents(app.driver.backend().services())
                .map_err(|err| service_error_to_py("clear_recent_documents", err))
        })
    }

    /// Attaches (or replaces) this app's Dock icon menu from `items` (a
    /// list of context-menu-item dicts, the same shape `set_tray_menu`
    /// takes) -- [`quadraui_binding_core::set_dock_menu`].
    ///
    /// Call [`QuiAppActions::set_dock_menu`] (via [`Self::actions`]) from a
    /// handler instead.
    fn set_dock_menu(slf: Py<Self>, py: Python<'_>, items: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_dock_menu")?;
        let items = pyany_to_json(items).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_dock_menu: invalid items: {err}"))
        })?;
        this.guarded(|app| {
            set_dock_menu(app.driver.backend().services(), items)
                .map_err(|err| service_error_to_py("set_dock_menu", err))
        })
    }

    /// Sets this app's Windows taskbar jump list from `items` (a list of
    /// `{"title": str, "program": str, "args": [str, ...], "description":
    /// str}` dicts) -- [`quadraui_binding_core::set_jump_list`].
    ///
    /// Call [`QuiAppActions::set_jump_list`] (via [`Self::actions`]) from a
    /// handler instead.
    fn set_jump_list(slf: Py<Self>, py: Python<'_>, items: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut this = guard_against_reentrant_call(&slf, py, "set_jump_list")?;
        let items = pyany_to_json(items).map_err(|err| {
            InvalidDescriptorError::new_err(format!("set_jump_list: invalid items: {err}"))
        })?;
        this.guarded(|app| {
            set_jump_list(app.driver.backend().services(), items)
                .map_err(|err| service_error_to_py("set_jump_list", err))
        })
    }
}

/// Converts an arbitrary Python value into a [`serde_json::Value`] via
/// `pythonize::depythonize`. Not itself a validation of any particular
/// target type — [`merge_overrides`]'s caller runs the merged value through
/// `serde_json::from_value::<T>` afterwards, which is where a type mismatch
/// (e.g. a string where `Style::padding` wants a number) actually surfaces.
/// The `Err` message carries no `what`/field context of its own —
/// [`override_error_to_py`] adds that once, uniformly, for every
/// [`OverrideError`] variant [`merge_overrides`] can produce.
fn pyany_to_json(value: &Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    pythonize::depythonize(value).map_err(|err| format!("invalid value: {err}"))
}

/// Maps a [`merge_overrides`] failure to this binding's own exception
/// taxonomy, prefixed with `what` (the calling method's own name) exactly
/// once — every [`OverrideError`] variant's `Display` already omits that
/// context so it is never doubled up.
fn override_error_to_py(what: &str, err: OverrideError) -> PyErr {
    match err {
        OverrideError::Internal(_) => InternalError::new_err(format!("{what}: {err}")),
        OverrideError::UnknownField(_)
        | OverrideError::InvalidValue(_)
        | OverrideError::Invalid(_) => InvalidDescriptorError::new_err(format!("{what}: {err}")),
    }
}

/// `overrides`' own keys, as `String`s, in iteration order —
/// [`merge_overrides`]'s `keys` argument, decoded once so its per-key
/// `value_for` closure can look each one's value back up in `overrides`
/// only after [`merge_overrides`] has confirmed that key actually names a
/// field of `T`.
fn dict_keys(overrides: &Bound<'_, PyDict>) -> PyResult<Vec<String>> {
    overrides.keys().iter().map(|k| k.extract()).collect()
}

/// `((fg_r, fg_g, fg_b), (bg_r, bg_g, bg_b))` -- [`QuiApp::cell_colors`]'s
/// return shape, named so the signature doesn't trip clippy's
/// `type_complexity` lint.
type CellColors = ((u8, u8, u8), (u8, u8, u8));

/// Extracts `(r, g, b)` from a [`quadraui::tui::testing::Color`] --
/// `(0, 0, 0)` for any non-`Rgb` variant, which no in-tree rasteriser ever
/// paints (every one goes through `quadraui::tui::ratatui_color`, which
/// only ever constructs `Rgb`).
fn ratatui_rgb(color: quadraui::tui::testing::Color) -> (u8, u8, u8) {
    match color {
        quadraui::tui::testing::Color::Rgb(r, g, b) => (r, g, b),
        _ => (0, 0, 0),
    }
}

/// Takes and re-raises any error a render callback recorded during the
/// `render()` call that just ran, mirroring `step_once`'s handling of a
/// `handle`/`tick` callback failure. Every `QuiApp` method that can trigger
/// a render outside of `step`/`run` — `screen`, `screen_contains` — calls
/// this right after rendering so a render callback's exception is never
/// silently swallowed.
fn take_pending_error(app: &mut PyAppLogic) -> PyResult<()> {
    core_take_pending_error(&mut app.pending_error.borrow_mut())
}

/// Attempts the one mutable borrow `method` needs, converting PyO3's own
/// generic `BorrowMutError` into [`ReentrantCallError`] (via
/// [`quadraui_binding_core::reentrant_call_message`]) instead of letting it
/// surface as PyO3's raw `RuntimeError: Already borrowed`.
///
/// Every `QuiApp` method restricted to top-level script code (the set
/// [`QuiAppActions`]'s own doc lists) takes `slf: Py<Self>` plus this
/// explicit `py: Python<'py>` instead of the usual `&mut self`/`&self`
/// receiver specifically so it can call this first, *before* attempting
/// anything else: a plain `&mut self` receiver has PyO3's
/// macro-generated method wrapper perform this same `try_borrow_mut`
/// itself, as part of extracting that receiver — which happens before the
/// method's own body (including a guard written inside that body) ever
/// runs, so a body-level check can never intercept the failure. Calling
/// this explicitly, against the owning `Py<Self>` handle instead of
/// through the receiver PyO3 would otherwise extract automatically, is
/// what lets this crate's own code run first and raise its own tagged
/// exception instead.
fn guard_against_reentrant_call<'py>(
    slf: &Py<QuiApp>,
    py: Python<'py>,
    method: &str,
) -> PyResult<PyRefMut<'py, QuiApp>> {
    slf.bind(py).try_borrow_mut().map_err(|_| {
        ReentrantCallError::new_err(quadraui_binding_core::reentrant_call_message(method))
    })
}

impl QuiApp {
    /// Test-only: builds the `"context_menu"` overlay descriptor from
    /// `items`/`position` and opens it via [`Self::show_overlay_impl`] on a
    /// plain `&mut self` receiver — the in-crate tests below use this
    /// instead of going through `QuiApp::show_overlay`'s own `Py<Self>` +
    /// [`guard_against_reentrant_call`] dance, since they already own the
    /// `QuiApp` outright.
    #[cfg(test)]
    fn open_context_menu(
        &mut self,
        items: &Bound<'_, PyList>,
        position: (f32, f32),
    ) -> PyResult<()> {
        let descriptor = PyDict::new(items.py());
        descriptor.set_item("items", items)?;
        self.show_overlay_impl(
            "context_menu",
            &descriptor,
            Some((position.0, position.1, 0.0, 0.0)),
        )?;
        Ok(())
    }

    /// Test-only: builds the `"message_dialog"` overlay descriptor from
    /// `title`/`body`/`buttons`/`severity` and opens it the same way
    /// [`Self::open_context_menu`] does.
    #[cfg(test)]
    fn open_message_dialog(
        &mut self,
        title: String,
        body: String,
        buttons: &Bound<'_, PyList>,
        severity: Option<String>,
    ) -> PyResult<()> {
        let descriptor = PyDict::new(buttons.py());
        descriptor.set_item("title", title)?;
        descriptor.set_item("body", body)?;
        descriptor.set_item("buttons", buttons)?;
        if let Some(severity) = severity {
            descriptor.set_item("severity", severity)?;
        }
        self.show_overlay_impl("message_dialog", &descriptor, None)?;
        Ok(())
    }

    /// Runs `body` on `self`, catching a Rust panic instead of letting it
    /// unwind across the PyO3 boundary. On success returns `body`'s result
    /// unchanged; on a panic, poisons this app and raises `PanicError`. If
    /// this app is already poisoned (an earlier call panicked), raises
    /// `PoisonedError` without running `body` at all — mirrors
    /// `quadraui-ffi`'s `with_app`/`boundary` pair. A thin wrapper over
    /// [`core_guarded`]; see that function's own doc for the shared shape.
    fn guarded<T>(&mut self, body: impl FnOnce(&mut Self) -> PyResult<T>) -> PyResult<T> {
        core_guarded(
            self,
            |s| s.poisoned,
            |s| s.poisoned = true,
            |_s| {},
            |_s| {},
            |failure| match failure {
                GuardedFailure::Poisoned => PoisonedError::new_err(
                    "this QuiApp is poisoned by an earlier caught panic and can no longer be used",
                ),
                GuardedFailure::Panic(msg) => PanicError::new_err(msg),
            },
            body,
        )
    }

    /// Runs `f` against this app's lazily constructed, lifetime-persistent
    /// clipboard backend — see the `clipboard` field's doc comment for why
    /// it must not be constructed fresh per call. A thin wrapper over
    /// [`with_clipboard_backend`], the same free function
    /// [`QuiAppActions`]'s own clipboard methods call directly on their
    /// cloned `Rc`.
    fn clipboard_backend<R>(&self, f: impl FnOnce(&TuiBackend) -> R) -> R {
        with_clipboard_backend(&self.clipboard, f)
    }

    /// Shared body of `show_overlay`: runs `open` against this app's live
    /// `(Backend, PyAppLogic)` pair, then re-renders so the screen reflects the newly
    /// opened overlay without a separate step. A failure `open` reports
    /// (a popover or layout-dialog content subtree that does not decode)
    /// raises, and nothing is rendered.
    fn open_overlay_try(
        &mut self,
        open: impl FnOnce(&mut dyn Backend, &mut PyAppLogic) -> PyResult<()>,
    ) -> PyResult<()> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            open(backend, app_logic)?;
            app.driver.render();
            take_pending_error(app.driver.app_mut().logic_mut())?;
            Ok(())
        })
    }

    /// Shared body of every [`QuiApp::dismiss_overlay`] match arm: runs
    /// `close` against this app's live `(Backend, PyAppLogic)` pair,
    /// re-rendering only when it reports something was actually closed —
    /// a no-op re-render when nothing was open to close.
    fn dismiss_via(
        &mut self,
        close: impl FnOnce(&mut dyn Backend, &mut PyAppLogic) -> bool,
    ) -> PyResult<bool> {
        self.guarded(|app| {
            let (backend, app_host) = app.driver.parts_mut();
            let app_logic = app_host.logic_mut();
            let closed = close(backend, app_logic);
            if closed {
                app.driver.render();
                take_pending_error(app.driver.app_mut().logic_mut())?;
            }
            Ok(closed)
        })
    }

    /// The whole body of [`QuiApp::show_overlay`], on an ordinary `&mut
    /// self` receiver — that pymethod itself takes an owning `Py<Self>`
    /// handle instead, so it can run [`guard_against_reentrant_call`]
    /// before the borrow is attempted; it forwards here once the borrow
    /// succeeds. See that pymethod's own doc for the full per-kind
    /// contract.
    fn show_overlay_impl(
        &mut self,
        kind: &str,
        descriptor: &Bound<'_, PyDict>,
        anchor: Option<(f32, f32, f32, f32)>,
    ) -> PyResult<String> {
        let (action, id) = decode_show_overlay(kind, descriptor, anchor)?;
        self.open_overlay_try(|backend, app_logic| {
            apply_deferred_action(
                action,
                backend,
                &mut app_logic.engine,
                &mut app_logic.host,
                "show_overlay",
            )
            .map_err(deferred_error_to_py)
        })?;
        Ok(id)
    }

    /// The whole body of [`QuiApp::dismiss_overlay`], on an ordinary `&mut
    /// self` receiver — the same `Py<Self>`-handle-then-forward split
    /// [`Self::show_overlay_impl`] documents, and for the same reason.
    fn dismiss_overlay_impl(&mut self, id: &str) -> PyResult<bool> {
        match id {
            "context_menu" => self
                .dismiss_via(|backend, app_logic| app_logic.engine.dismiss_context_menu(backend)),
            "message_dialog" => self
                .dismiss_via(|backend, app_logic| app_logic.engine.close_message_dialog(backend)),
            "tooltip" => self.dismiss_via(|_backend, app_logic| app_logic.engine.hide_tooltip()),
            "completions" => {
                self.dismiss_via(|_backend, app_logic| app_logic.engine.dismiss_completions())
            }
            // A `"popover"` *is* a float (one this engine paints content
            // into), so either sentinel closes it.
            "float" | "popover" => {
                self.dismiss_via(|backend, app_logic| app_logic.engine.dismiss_float(backend))
            }
            "layout_dialog" => {
                self.dismiss_via(|backend, app_logic| app_logic.engine.close_layout_dialog(backend))
            }
            "rich_text_popup" => {
                self.dismiss_via(|_backend, app_logic| app_logic.engine.dismiss_rich_text_popup())
            }
            toast_id => {
                let toast_id = WidgetId::new(toast_id);
                self.dismiss_via(move |_backend, app_logic| {
                    app_logic.engine.dismiss_toast(toast_id)
                })
            }
        }
    }

    /// Dispatches the oldest queued event (or, if none is queued, drains
    /// and dispatches every event a [`QuiAppWaker::post`]/`::wake` call
    /// queued since the last step as a `UiEvent::User` via
    /// `TuiDriver::pump_user_events`, then ticks), then surfaces any
    /// exception a Python callback raised while handling any of that.
    /// Returns whether the app is still running. `pump_user_events` itself
    /// already applies whichever `Reaction` each drained `User` event
    /// produced (repainting on `Redraw`, marking the app exited on `Exit`)
    /// and is a safe no-op when nothing was posted, so it costs nothing to
    /// call unconditionally ahead of the tick every plain-event-free step
    /// already took. [`PyAppLogic::handle`]/[`PyAppLogic::tick`] already
    /// drain whatever a [`QuiAppActions`] method queued during dispatch
    /// (via [`flush_deferred_actions`]) and fold that into the `Reaction`
    /// they return, so `step_driver` above already repainted it if needed.
    fn step_once(&mut self) -> PyResult<bool> {
        let running = step_driver(&mut self.driver, &mut self.pending_events);
        take_pending_error(self.driver.app_mut().logic_mut())?;
        Ok(running)
    }
}

/// The standard, per-app filesystem location named by `kind` (one of
/// `"user_data"`, `"app_config"`, `"app_cache"`, `"logs"`, `"temp"`,
/// `"downloads"`, `"documents"`, `"home"`), as a path string --
/// [`quadraui_binding_core::resolve_app_path`]. A module-level function,
/// like that one: no live [`QuiApp`] is needed. Every app-scoped kind
/// (everything but `"temp"`/`"downloads"`/`"documents"`/`"home"`) is
/// resolved relative to whatever identifier
/// [`set_app_identifier`] last set, and raises `UnsupportedError` until one
/// has been.
#[pyfunction]
fn app_path(kind: &str) -> PyResult<String> {
    resolve_app_path(kind)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|err| service_error_to_py("app_path", err))
}

/// The OS's own by-type icon for `path`, as PNG bytes, square edge length
/// `size_px` device-independent pixels — [`quadraui_binding_core::
/// icon_for_path`]. Returns `None` rather than raising `UnsupportedError`
/// when this platform has no icon for the file: "nothing to show" is this
/// call's ordinary outcome, not a failure a caller needs to catch
/// separately from "here it is".
///
/// A module-level function, not a [`QuiApp`] method: on macOS and Linux
/// this shells out to `qlmanage`/`gio` and may touch disk, and a `QuiApp`
/// instance is thread-confined (PyO3's `unsendable`), so a method on it
/// could only ever run on the thread that owns the app — exactly the
/// UI thread a blocking shell-out should stay off of. This needs no live
/// app at all (see [`quadraui::file_icons`]'s own doc for why), so it runs
/// here with the GIL released ([`Python::detach`]): call it from a
/// worker thread or `asyncio`'s executor to keep it off the UI thread,
/// same as [`app_path`]/[`install_crash_handler`] need no live app for a
/// different reason.
#[pyfunction]
fn icon_for_path(py: Python<'_>, path: &str, size_px: u32) -> PyResult<Option<Vec<u8>>> {
    py.detach(|| {
        quadraui_binding_core::icon_for_path(path, size_px)
            .map_err(|err| service_error_to_py("icon_for_path", err))
    })
}

/// A content preview of `path`, as PNG bytes — [`quadraui_binding_core::
/// thumbnail_for_path`]. Same `None`-on-"nothing available" shape, same
/// module-level/GIL-released reasoning, as [`icon_for_path`].
#[pyfunction]
fn thumbnail_for_path(py: Python<'_>, path: &str, size_px: u32) -> PyResult<Option<Vec<u8>>> {
    py.detach(|| {
        quadraui_binding_core::thumbnail_for_path(path, size_px)
            .map_err(|err| service_error_to_py("thumbnail_for_path", err))
    })
}

/// Stores one `ChatEvent` the chat reported onto its `chat` descriptor and
/// returns the updated descriptor --
/// [`quadraui_binding_core::chat_apply`]. A `chat` is controlled by its app
/// (it paints exactly the fields it is sent), so the app keeps the descriptor
/// and runs every write-back event through this rather than copying what each
/// event writes.
#[pyfunction]
fn chat_apply(
    py: Python<'_>,
    chat: &Bound<'_, PyAny>,
    event: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let decode = |what: &str, value: &Bound<'_, PyAny>| -> PyResult<serde_json::Value> {
        pythonize::depythonize(value)
            .map_err(|err| InvalidDescriptorError::new_err(format!("chat_apply: {what}: {err}")))
    };
    let applied = quadraui_binding_core::chat_apply(decode("chat", chat)?, decode("event", event)?)
        .map_err(|err| InvalidDescriptorError::new_err(format!("chat_apply: {err}")))?;
    pythonize::pythonize(py, &applied)
        .map(Bound::unbind)
        .map_err(|err| InvalidDescriptorError::new_err(format!("chat_apply: {err}")))
}

/// Stores one `WorkspaceEvent` the workspace reported onto its `workspace`
/// descriptor and returns `(workspace, follow_up_events)` --
/// [`quadraui_binding_core::workspace_apply`]. `follow_up_events` is every
/// `WorkspaceEvent` the library's own close-neighbour/reorder rules
/// produced, in order (a `Closed` on the active document is followed by
/// the `Activated` for the neighbour it picks) -- a host replays them
/// through the same callbacks it wires to `Workspace`'s `on_activate`/
/// `on_close`/etc. rather than re-deriving what they'd report.
#[pyfunction]
fn workspace_apply(
    py: Python<'_>,
    workspace: &Bound<'_, PyAny>,
    event: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let decode = |what: &str, value: &Bound<'_, PyAny>| -> PyResult<serde_json::Value> {
        pythonize::depythonize(value).map_err(|err| {
            InvalidDescriptorError::new_err(format!("workspace_apply: {what}: {err}"))
        })
    };
    let (applied, follow_up) = quadraui_binding_core::workspace_apply(
        decode("workspace", workspace)?,
        decode("event", event)?,
    )
    .map_err(|err| InvalidDescriptorError::new_err(format!("workspace_apply: {err}")))?;
    pythonize::pythonize(py, &(applied, follow_up))
        .map(Bound::unbind)
        .map_err(|err| InvalidDescriptorError::new_err(format!("workspace_apply: {err}")))
}

/// Renders `markdown` into a `StyledText` dict --
/// [`quadraui_binding_core::markdown_to_styled`]. Headings, bold/italic,
/// inline code, bullet/numbered lists and fenced code blocks all keep their
/// formatting; the result is exactly the shape `Chat.push_turn`/
/// `ChatModel.push_turn` accept as a turn's `text`, so an app can show a
/// markdown-formatted AI reply in a chat transcript without losing its
/// formatting. `theme` is an optional `Theme` dict (the same shape
/// `app.theme()` returns); omitted, it renders against the library's
/// default theme. A module-level function: it needs no live `QuiApp`.
#[pyfunction]
#[pyo3(signature = (markdown, theme=None))]
fn markdown_to_styled(
    py: Python<'_>,
    markdown: &str,
    theme: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let theme = theme
        .map(|value| {
            pythonize::depythonize(value).map_err(|err| {
                InvalidDescriptorError::new_err(format!("markdown_to_styled: theme: {err}"))
            })
        })
        .transpose()?;
    let styled = quadraui_binding_core::markdown_to_styled(markdown, theme)
        .map_err(|err| InvalidDescriptorError::new_err(format!("markdown_to_styled: {err}")))?;
    pythonize::pythonize(py, &styled)
        .map(Bound::unbind)
        .map_err(|err| InvalidDescriptorError::new_err(format!("markdown_to_styled: {err}")))
}

/// Sets the app identifier scoping [`app_path`]'s app-scoped kinds --
/// [`quadraui_binding_core::set_app_identifier`]. A module-level function:
/// the identifier is process-global, not per-`QuiApp`.
#[pyfunction]
fn set_app_identifier(identifier: &str) {
    quadraui_binding_core::set_app_identifier(identifier);
}

/// Installs a crash handler that writes a [`quadraui::crash::CrashRecord`]
/// on an uncaught panic, decoding `cfg` (a `{"app_version": str,
/// "upload_endpoint": str, "metadata": {str: str}, "log_dir": str}` dict,
/// every key optional) into a [`quadraui::crash::CrashReporterConfig`] --
/// [`quadraui_binding_core::install_crash_handler`]. A module-level
/// function, like that one: no live [`QuiApp`] is needed, since this
/// installs a process-global Rust panic hook.
#[pyfunction]
fn install_crash_handler(cfg: &Bound<'_, PyAny>) -> PyResult<()> {
    let cfg = pyany_to_json(cfg).map_err(|err| {
        InvalidDescriptorError::new_err(format!("install_crash_handler: invalid cfg: {err}"))
    })?;
    quadraui_binding_core::install_crash_handler(cfg)
        .map_err(|err| service_error_to_py("install_crash_handler", err))
}

/// Short, platform-neutral English name for the action `binding`
/// represents (`quadraui::accelerator::KeyBinding::describe`) -- e.g.
/// `"Rename"`, `"Move to Trash"` -- for a command palette, verb list, or
/// status-bar hint. `binding` is a `wire.KeyBinding` value: either one of
/// the universal variant names (`"Save"`, `"Rename"`, …) or
/// `{"Literal": "<combo>"}`. Returns `None` for a `Literal` binding, which
/// has no universal verb name of its own.
#[pyfunction]
fn describe_key_binding(binding: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
    let binding: KeyBinding = pythonize::depythonize(binding).map_err(|err| {
        InvalidDescriptorError::new_err(format!("describe_key_binding: invalid binding: {err}"))
    })?;
    Ok(binding.describe().map(str::to_string))
}

/// The compiled extension module (`_quadraui`) that `python/quadraui/__init__.py`
/// imports names from, via `python/quadraui/_ext.py`.
#[cfg(not(feature = "gtk-ext"))]
#[pymodule]
fn _quadraui(m: &Bound<'_, PyModule>) -> PyResult<()> {
    init_module(m)
}

/// The GTK-enabled variant of [`_quadraui`], shipped beside it in the Linux
/// wheel. It links `libgtk-4.so.1` and its stack as `DT_NEEDED` entries, so
/// importing it fails on a machine without GTK 4; `python/quadraui/_ext.py`
/// tries this module first and falls back to the GTK-free `_quadraui` on
/// `ImportError`. Only one of the two is ever loaded in a process, so the
/// two copies of every `#[pyclass]`/exception type never meet.
#[cfg(feature = "gtk-ext")]
#[pymodule]
fn _quadraui_gtk(m: &Bound<'_, PyModule>) -> PyResult<()> {
    init_module(m)
}

/// Registers every class, function and exception type on the extension
/// module, whichever name it is loaded under.
fn init_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<QuiApp>()?;
    m.add_class::<QuiAppWaker>()?;
    m.add_class::<QuiAppActions>()?;
    m.add_class::<QuiShellControl>()?;
    m.add_class::<QuiShellApp>()?;
    m.add_class::<RenderCtx>()?;
    m.add_class::<code_editor::CodeEditorHandle>()?;
    m.add_function(wrap_pyfunction!(current_ctx, m)?)?;
    m.add_function(wrap_pyfunction!(app_path, m)?)?;
    m.add_function(wrap_pyfunction!(icon_for_path, m)?)?;
    m.add_function(wrap_pyfunction!(thumbnail_for_path, m)?)?;
    m.add_function(wrap_pyfunction!(chat_apply, m)?)?;
    m.add_function(wrap_pyfunction!(workspace_apply, m)?)?;
    m.add_function(wrap_pyfunction!(markdown_to_styled, m)?)?;
    m.add_function(wrap_pyfunction!(set_app_identifier, m)?)?;
    m.add_function(wrap_pyfunction!(install_crash_handler, m)?)?;
    m.add_function(wrap_pyfunction!(describe_key_binding, m)?)?;
    let py = m.py();
    m.add("QuadrauiError", py.get_type::<QuadrauiError>())?;
    m.add(
        "InvalidDescriptorError",
        py.get_type::<InvalidDescriptorError>(),
    )?;
    // Each `DecodeError` subclass's `code` class attribute mirrors
    // `quadraui_binding_core::DecodeError::code` -- set once here, not per
    // raise, since every instance of one class shares the same code.
    for (ty, code) in [
        (py.get_type::<MissingFieldError>(), "missing_field"),
        (py.get_type::<UnknownVariantError>(), "unknown_variant"),
        (py.get_type::<TypeMismatchError>(), "type_mismatch"),
        (py.get_type::<UnknownKeyError>(), "unknown_key"),
        (py.get_type::<VersionMismatchError>(), "version_mismatch"),
        (py.get_type::<DecodeFailedError>(), "decode_failed"),
    ] {
        ty.setattr("code", code)?;
    }
    m.add("MissingFieldError", py.get_type::<MissingFieldError>())?;
    m.add("UnknownVariantError", py.get_type::<UnknownVariantError>())?;
    m.add("TypeMismatchError", py.get_type::<TypeMismatchError>())?;
    m.add("UnknownKeyError", py.get_type::<UnknownKeyError>())?;
    m.add(
        "VersionMismatchError",
        py.get_type::<VersionMismatchError>(),
    )?;
    m.add("DecodeFailedError", py.get_type::<DecodeFailedError>())?;
    m.add(
        "InvalidDimensionsError",
        py.get_type::<InvalidDimensionsError>(),
    )?;
    m.add("InvalidCharError", py.get_type::<InvalidCharError>())?;
    m.add("PanicError", py.get_type::<PanicError>())?;
    m.add("PoisonedError", py.get_type::<PoisonedError>())?;
    m.add("InternalError", py.get_type::<InternalError>())?;
    m.add(
        "NativeAlreadyRunError",
        py.get_type::<NativeAlreadyRunError>(),
    )?;
    m.add("NoDisplayError", py.get_type::<NoDisplayError>())?;
    m.add(
        "NotOnMainThreadError",
        py.get_type::<NotOnMainThreadError>(),
    )?;
    m.add("InvalidAppIdError", py.get_type::<InvalidAppIdError>())?;
    m.add(
        "InvalidFontRoleError",
        py.get_type::<InvalidFontRoleError>(),
    )?;
    m.add("StaleRenderCtxError", py.get_type::<StaleRenderCtxError>())?;
    m.add("UnsupportedError", py.get_type::<UnsupportedError>())?;
    m.add("ReentrantCallError", py.get_type::<ReentrantCallError>())?;
    // Which native *feature* (if any) this build was compiled with — `gtk`
    // wins over `macos`, and both win over `win`, when more than one is
    // enabled (see `run_native`'s doc). This is a build configuration
    // report, not a promise that a window can actually open: `"macos"` (or
    // `"win"`) is reported by a `--features macos` (or `--features win`)
    // build for any `target_os`, including the Linux/Windows typecheck builds
    // where `run_native` can only raise `InternalError` for the platform
    // mismatch. Exists so a test/tool can tell the builds apart without the
    // backend-specific side effects `run_native` itself would have (opening
    // a real window, a `GApplication` id check that only applies to GTK,
    // ...); not part of the stable Python API.
    #[cfg(feature = "gtk")]
    m.add("_NATIVE_BACKEND", "gtk")?;
    #[cfg(all(feature = "macos", not(feature = "gtk")))]
    m.add("_NATIVE_BACKEND", "macos")?;
    #[cfg(all(feature = "win", not(feature = "gtk"), not(feature = "macos")))]
    m.add("_NATIVE_BACKEND", "win")?;
    #[cfg(not(any(feature = "gtk", feature = "macos", feature = "win")))]
    m.add("_NATIVE_BACKEND", py.None())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unwrap one pythonized `UiEvent::ButtonActivated { widget }` payload
    /// -- `{"ButtonActivated": {"widget": id}}` on the wire -- down to the
    /// activated button's own id, asserting the whole shape on the way so a
    /// drift in any layer names the layer that drifted.
    fn button_activated_widget(event: &Bound<'_, PyDict>) -> String {
        let activated = event
            .get_item("ButtonActivated")
            .expect("dict lookup")
            .expect("a semantic button activation must carry a ButtonActivated key")
            .cast_into::<PyDict>()
            .expect("ButtonActivated payload must be a dict");
        activated
            .get_item("widget")
            .expect("dict lookup")
            .expect("widget key must be present")
            .extract()
            .expect("widget must be a string")
    }

    /// A Rust panic raised from inside `guarded`'s body is caught and
    /// re-raised as `PanicError`, and poisons the app so a later call
    /// raises `PoisonedError` without running its body.
    #[test]
    fn guarded_catches_panic_then_poisons() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(10, 10, None, None, false, None, None).expect("valid dimensions");

            let panicked: PyResult<()> = app.guarded(|_| panic!("boom"));
            let err = panicked.expect_err("a caught panic must surface as an error");
            assert!(err.is_instance_of::<PanicError>(py));
            assert!(app.poisoned);

            let mut body_ran = false;
            let after_poison: PyResult<()> = app.guarded(|_| {
                body_ran = true;
                Ok(())
            });
            assert!(!body_ran, "a poisoned app must not run the guarded body");
            let err = after_poison.expect_err("a poisoned app must keep erroring");
            assert!(err.is_instance_of::<PoisonedError>(py));
        });
    }

    /// `waker()` raises `PoisonedError` on a poisoned app rather than
    /// handing out a handle anyway: unlike every other `QuiApp` method, it
    /// doesn't route through `guarded`, so it needs its own explicit
    /// poisoned check (see its doc).
    #[test]
    fn waker_raises_poisoned_error_on_a_poisoned_app() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(10, 10, None, None, false, None, None).expect("valid dimensions");

            let panicked: PyResult<()> = app.guarded(|_| panic!("boom"));
            panicked.expect_err("a caught panic must surface as an error");
            assert!(app.poisoned);

            let err = match app.waker() {
                Ok(_) => panic!("a poisoned app must not hand out a waker"),
                Err(err) => err,
            };
            assert!(err.is_instance_of::<PoisonedError>(py));
        });
    }

    /// A `QuiAppWaker::post` call from a genuine background OS thread
    /// delivers its value as a `{"User": value}` event the next time
    /// `step` drains `pump_user_events`, without crashing or exiting the
    /// app. This exercises `PyEventSink::dispatch`'s `UiEvent::User` arm
    /// end to end: `pythonize::pythonize` always errors on `UserPayload`'s
    /// opaque `Arc<dyn Any>`, so delivery here only succeeds because that
    /// arm matches `User` ahead of the `pythonize` call and builds the
    /// `{"User": value}` dict itself instead.
    #[test]
    fn waker_post_from_a_background_thread_delivers_a_user_event() {
        let (handler, locals) = Python::attach(|py| {
            let locals = PyDict::new(py);
            locals
                .set_item("received", PyList::empty(py))
                .expect("set received");
            let handler = py
                .eval(
                    c"lambda event: received.append(event)",
                    Some(&locals),
                    Some(&locals),
                )
                .expect("lambda literal")
                .unbind();
            (handler, locals.unbind())
        });
        let mut app = QuiApp::new(10, 10, Some(handler), None, false, None, None)
            .expect("valid width/height/handler");
        let waker = app.waker().expect("app is not poisoned");

        let value = Python::attach(|py| 42_i32.into_pyobject(py).expect("int").into_any().unbind());
        std::thread::spawn(move || {
            waker.post(value);
        })
        .join()
        .expect("a background thread calling post() must not panic");

        let running = app.step().expect("step must not raise");
        assert!(running, "delivering a User event must not exit the app");

        Python::attach(|py| {
            let locals = locals.bind(py);
            let received: Bound<'_, PyList> = locals
                .get_item("received")
                .expect("received key lookup")
                .expect("received must be set")
                .extract()
                .expect("received must be a list");
            assert_eq!(received.len(), 1, "exactly one event must be delivered");
            let event = received.get_item(0).expect("one item");
            let dict: Bound<'_, PyDict> = event.extract().expect("event must be a dict");
            let user_value = dict
                .get_item("User")
                .expect("\"User\" key lookup")
                .expect("\"User\" value must be present");
            let n: i32 = user_value.extract().expect("the posted int round-trips");
            assert_eq!(n, 42);
        });
    }

    /// `arm_wake_notify`'s callback fires on `post`/`wake`/`notify` alike
    /// (each incrementing a shared counter here), but — unlike `post`/
    /// `wake` — `notify()` on its own queues no `{"User": ...}` event at
    /// all: `step()` right after a bare `notify()` call still reports
    /// nothing delivered. `disarm_wake_notify` then stops the counter
    /// moving on a further `wake()`. This is the exact distinction
    /// `quadraui.aio.async_handler`'s done-callback relies on — calling
    /// `notify()` there instead of `wake()` is what keeps a completed
    /// task's own re-render ping from re-entering the same handler.
    #[test]
    fn arm_wake_notify_fires_on_notify_without_queuing_an_event() {
        let (handler, callback, locals) = Python::attach(|py| {
            let locals = PyDict::new(py);
            locals
                .set_item("received", PyList::empty(py))
                .expect("set received");
            locals.set_item("calls", 0_i32).expect("set calls");
            let handler = py
                .eval(
                    c"lambda event: received.append(event)",
                    Some(&locals),
                    Some(&locals),
                )
                .expect("lambda literal")
                .unbind();
            let callback = py
                .eval(
                    c"lambda: globals().__setitem__('calls', calls + 1)",
                    Some(&locals),
                    Some(&locals),
                )
                .expect("lambda literal")
                .unbind();
            (handler, callback, locals.unbind())
        });
        let mut app = QuiApp::new(10, 10, Some(handler), None, false, None, None)
            .expect("valid width/height/handler");
        app.arm_wake_notify(callback);
        let waker = app.waker().expect("app is not poisoned");

        waker.notify();
        let running = app.step().expect("step must not raise");
        assert!(running, "a bare notify() must not exit the app");
        Python::attach(|py| {
            let locals = locals.bind(py);
            let calls: i32 = locals
                .get_item("calls")
                .expect("calls key lookup")
                .expect("calls must be set")
                .extract()
                .expect("calls must be an int");
            assert_eq!(calls, 1, "notify() must fire the armed callback");
            let received: Bound<'_, PyList> = locals
                .get_item("received")
                .expect("received key lookup")
                .expect("received must be set")
                .extract()
                .expect("received must be a list");
            assert_eq!(
                received.len(),
                0,
                "notify() on its own must queue no event for the handler to see"
            );
        });

        Python::attach(|py| waker.wake(py));
        app.step().expect("step must not raise");
        Python::attach(|py| {
            let locals = locals.bind(py);
            let calls: i32 = locals
                .get_item("calls")
                .expect("calls key lookup")
                .expect("calls must be set")
                .extract()
                .expect("calls must be an int");
            assert_eq!(calls, 2, "wake() must also fire the armed callback");
            let received: Bound<'_, PyList> = locals
                .get_item("received")
                .expect("received key lookup")
                .expect("received must be set")
                .extract()
                .expect("received must be a list");
            assert_eq!(received.len(), 1, "wake() must queue exactly one event");
        });

        app.disarm_wake_notify();
        waker.notify();
        Python::attach(|py| {
            let calls: i32 = locals
                .bind(py)
                .get_item("calls")
                .expect("calls key lookup")
                .expect("calls must be set")
                .extract()
                .expect("calls must be an int");
            assert_eq!(
                calls, 2,
                "a disarmed notify() must not fire anything further"
            );
        });
    }

    /// A `User` event with no Python-side payload at all (the shape a
    /// native tray/timer wake would produce, with nothing this binding's
    /// own `UserPayload::downcast_ref::<Py<PyAny>>()` can recover) still
    /// reaches the handler, as `{"User": None}`, instead of crashing.
    #[test]
    fn user_event_with_a_foreign_payload_surfaces_as_user_none() {
        let (handler, locals) = Python::attach(|py| {
            let locals = PyDict::new(py);
            locals
                .set_item("received", PyList::empty(py))
                .expect("set received");
            let handler = py
                .eval(
                    c"lambda event: received.append(event)",
                    Some(&locals),
                    Some(&locals),
                )
                .expect("lambda literal")
                .unbind();
            (handler, locals.unbind())
        });
        let inner = PyAppLogic {
            handler: Some(handler),
            ..Default::default()
        };
        let mut driver = TuiDriver::new(inner, 10, 10);

        let reaction = driver.dispatch(UiEvent::User(UserPayload::new(7_i32)));

        assert_ne!(
            reaction,
            Reaction::Exit,
            "a foreign User payload must not crash the dispatch"
        );
        Python::attach(|py| {
            let locals = locals.bind(py);
            let received: Bound<'_, PyList> = locals
                .get_item("received")
                .expect("received key lookup")
                .expect("received must be set")
                .extract()
                .expect("received must be a list");
            assert_eq!(received.len(), 1);
            let event = received.get_item(0).expect("one item");
            let dict: Bound<'_, PyDict> = event.extract().expect("event must be a dict");
            let user_value = dict
                .get_item("User")
                .expect("\"User\" key lookup")
                .expect("\"User\" value must be present");
            assert!(user_value.is_none(), "a foreign payload surfaces as None");
        });
    }

    /// `reaction_from_return` treats only an explicit Python `False` as a
    /// request to exit; `True`, `None` (the common no-explicit-`return`
    /// case), and a falsy non-bool like `0` all continue.
    #[test]
    fn reaction_from_return_treats_only_explicit_false_as_exit() {
        Python::attach(|py| {
            let false_val = false.into_pyobject(py).expect("bool");
            assert_eq!(reaction_from_return(&false_val), Reaction::Exit);

            let true_val = true.into_pyobject(py).expect("bool");
            assert_eq!(reaction_from_return(&true_val), Reaction::Continue);

            let none_val = py.None().into_bound(py);
            assert_eq!(reaction_from_return(&none_val), Reaction::Continue);

            let zero_val = 0i32.into_pyobject(py).expect("int").into_any();
            assert_eq!(reaction_from_return(&zero_val), Reaction::Continue);
        });
    }

    /// `reaction_for_callback` promotes an ordinary `Continue` to `Redraw`
    /// only when a render callback is registered — the mechanism that lets
    /// `run_tui`/`run_native` actually repaint after a handler/tick mutates
    /// plain Python state, instead of leaving the screen frozen at the last
    /// frame a `Reaction::Redraw` happened to trigger for some other reason.
    /// `Exit` passes through unchanged either way, since nothing should
    /// repaint after an explicit exit request.
    #[test]
    fn reaction_for_callback_promotes_continue_only_when_render_callback_present() {
        Python::attach(|py| {
            let none_val = py.None().into_bound(py);
            assert_eq!(
                reaction_for_callback(&none_val, false),
                Reaction::Continue,
                "no render callback registered: Continue must stay Continue"
            );
            assert_eq!(
                reaction_for_callback(&none_val, true),
                Reaction::Redraw,
                "a render callback is registered: Continue must promote to Redraw"
            );

            let false_val = false.into_pyobject(py).expect("bool");
            assert_eq!(
                reaction_for_callback(&false_val, true),
                Reaction::Exit,
                "an explicit False exit request must not be overridden by Redraw"
            );
        });
    }

    /// A tick handler that returns `False` exits the driver loop on its own
    /// step, with no exception raised — `step()` returns `Ok(false)` and
    /// `pending_error` stays unset, unlike the raise-to-exit path.
    #[test]
    fn tick_handler_returning_false_exits_without_raising() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(10, 10, None, None, false, None, None).expect("valid dimensions");
            let on_tick = py
                .eval(c"lambda: False", None, None)
                .expect("lambda literal")
                .unbind();
            app.set_tick_handler(on_tick);

            let running = app
                .guarded(|app| app.step_once())
                .expect("no handler raised, so step_once must not error");
            assert!(
                !running,
                "returning False from the tick handler must stop the loop"
            );
        });
    }

    /// `record_error` keeps the first error recorded in a dispatch and
    /// ignores a later one — a render-callback failure painting the same
    /// frame a handler already failed on must not clobber the handler's
    /// error, which is closer to the root cause.
    #[test]
    fn record_error_preserves_the_first_error() {
        Python::attach(|py| {
            let pending_error: Rc<RefCell<Option<PyErr>>> = Rc::new(RefCell::new(None));
            record_error(&pending_error, InternalError::new_err("first"));
            record_error(&pending_error, InternalError::new_err("second"));
            let recorded = pending_error
                .borrow_mut()
                .take()
                .expect("an error must be recorded");
            assert_eq!(
                recorded.to_string(),
                InternalError::new_err("first").to_string()
            );
            let _ = py;
        });
    }

    /// A `PyAppLogic` carrying a `QuiApp::register_accelerator`-populated
    /// `accelerators` map still fires `UiEvent::Accelerator` once moved,
    /// by value, into a brand-new `TuiDriver`/backend -- exactly the
    /// `std::mem::take(app.driver.app_mut())` + fresh-backend-construction
    /// sequence `run_tui`/`run_native` perform. Regression test for the
    /// gap where `register_accelerator` only ever touched the live
    /// headless backend directly, so a chord registered before either
    /// real run path silently never fired once that path built its own
    /// backend. `TuiDriver::new` calls `AppLogic::setup` exactly like
    /// `TuiRunner::new_with`/`GtkRunner`/`MacRunner`/`WinRunner` do, so
    /// exercising it here covers the hook all four real runners share.
    #[test]
    fn accelerator_registered_before_setup_fires_on_a_freshly_built_backend() {
        let (handler, locals) = Python::attach(|py| {
            let locals = PyDict::new(py);
            locals
                .set_item("received", PyList::empty(py))
                .expect("set received");
            let handler = py
                .eval(
                    c"lambda event: received.append(event)",
                    Some(&locals),
                    Some(&locals),
                )
                .expect("lambda literal")
                .unbind();
            (handler, locals.unbind())
        });

        let mut accelerators = HashMap::new();
        let acc = Accelerator {
            id: AcceleratorId::new("app.save"),
            binding: KeyBinding::Save,
            scope: AcceleratorScope::Global,
            label: None,
        };
        accelerators.insert(acc.id.clone(), acc);
        let inner = PyAppLogic {
            handler: Some(handler),
            host: BindingHost {
                accelerators,
                ..BindingHost::default()
            },
            ..Default::default()
        };

        // Stands in for `run_tui`/`run_native`'s fresh backend
        // construction: `TuiDriver::new` calls `app.setup(&mut backend)`
        // on this *just-moved* `PyAppLogic`, against a backend that has
        // never seen `register_accelerator` called on it directly.
        let mut driver = TuiDriver::new(inner, 10, 10);

        let reaction = driver.dispatch(UiEvent::KeyPressed {
            key: Key::Char('s'),
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
            repeat: false,
        });
        assert_ne!(
            reaction,
            Reaction::Exit,
            "dispatching the registered chord must not exit the app"
        );

        Python::attach(|py| {
            let locals = locals.bind(py);
            let received: Bound<'_, PyList> = locals
                .get_item("received")
                .expect("received key lookup")
                .expect("received must be set")
                .extract()
                .expect("received must be a list");
            assert_eq!(received.len(), 1, "exactly one event must be delivered");
            let event = received.get_item(0).expect("one item");
            let dict: Bound<'_, PyDict> = event.extract().expect("event must be a dict");
            assert!(
                dict.contains("Accelerator").expect("contains check"),
                "the chord must surface as an Accelerator event, not a plain \
                KeyPressed: got {dict:?}"
            );
        });
    }

    /// `_NATIVE_BACKEND` reports exactly one native-feature name per build,
    /// picking `gtk` over `macos` over `win` when more than one is enabled
    /// (the same precedence `run_native`'s own `#[cfg]` branches use).
    /// `test_run_native.py`'s skip guard only compares this against `"gtk"`
    /// (it is GTK-specific, not a shared native-backend suite), so it tells
    /// a `gtk` build apart from every non-`gtk` build (`macos`, `win`, or
    /// neither) but does not itself distinguish `macos` from `win`; this
    /// test checks the `win` value precisely, without opening a real
    /// window.
    #[test]
    fn native_backend_attribute_matches_enabled_feature() {
        Python::attach(|py| {
            let module = PyModule::new(py, "_quadraui").expect("module");
            init_module(&module).expect("module init must not fail");
            let backend: Option<String> = module
                .getattr("_NATIVE_BACKEND")
                .expect("_NATIVE_BACKEND must be set")
                .extract()
                .expect("_NATIVE_BACKEND must be a str or None");

            #[cfg(feature = "gtk")]
            assert_eq!(backend, Some("gtk".to_string()));
            #[cfg(all(feature = "macos", not(feature = "gtk")))]
            assert_eq!(backend, Some("macos".to_string()));
            #[cfg(all(feature = "win", not(feature = "gtk"), not(feature = "macos")))]
            assert_eq!(backend, Some("win".to_string()));
            #[cfg(not(any(feature = "gtk", feature = "macos", feature = "win")))]
            assert_eq!(backend, None);
        });
    }

    /// `RenderCtx` answers from whichever live backend `PyAppLogic::render`
    /// was actually called with, not just the headless `TuiBackend`
    /// `step`/`run` drive — `run_native`'s `GtkRunner` calls
    /// `NativeAppLogic::render` (which forwards straight to this) with a
    /// real `GtkBackend`, so `cell_grid` must report `False` and
    /// `measure_text` must return the font's real shaped pixel advance
    /// rather than TUI's cell count, matching [`Backend::cell_grid`]/
    /// [`Backend::measure_text`]'s own documented GTK behaviour. Builds a
    /// `GtkBackend` directly rather than opening a real window, the same
    /// no-window pattern [`handle_flushes_a_deferred_action_against_a_real_gtk_backend`]
    /// uses.
    #[cfg(feature = "gtk")]
    #[test]
    fn render_ctx_answers_from_a_real_gtk_backend() {
        Python::attach(|py| {
            let mut app_logic = PyAppLogic::default();
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            py.run(
                c"
captured = {}
def render():
    ctx = current_ctx()
    captured['cell_grid'] = ctx.cell_grid()
    captured['width'] = ctx.measure_text('abc')[0]
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app_logic.render_callback = Some(render_fn);

            let mut backend = quadraui::gtk::GtkBackend::new();
            app_logic.render(&mut backend, ());

            let captured = locals
                .get_item("captured")
                .expect("dict lookup")
                .expect("captured must be defined");
            let cell_grid: bool = captured
                .get_item("cell_grid")
                .expect("dict lookup")
                .extract()
                .expect("cell_grid must be a bool");
            assert!(!cell_grid, "a real GtkBackend is not a cell grid");
            let width: f32 = captured
                .get_item("width")
                .expect("dict lookup")
                .extract()
                .expect("width must be a float");
            assert_ne!(
                width, 3.0,
                "GTK's real shaped advance for \"abc\" must not coincide with TUI's 3-cell count"
            );
        });
    }

    /// `PyAppLogic::handle` flushes a `QuiAppActions`-queued action against
    /// whatever live `Backend` it was given, not just the headless
    /// `TuiBackend` `step`/`run` drive — `run_native`'s `GtkRunner` calls
    /// `NativeAppLogic::handle` (which forwards straight to this) with a
    /// real `GtkBackend`, so a dialog queued mid-dispatch must open on it
    /// by the time `handle` returns, and the returned `Reaction` must
    /// upgrade to `Redraw` so the window actually repaints to show it.
    /// Builds a `GtkBackend` directly rather than opening a real window
    /// through `GtkRunner`/`run_native` (which needs a display this test
    /// suite can't assume) — `GtkBackend::new` needs no display itself, the
    /// same no-window pattern `gtk::backend`'s own tests already use.
    #[cfg(feature = "gtk")]
    #[test]
    fn handle_flushes_a_deferred_action_against_a_real_gtk_backend() {
        Python::attach(|py| {
            let mut app_logic = PyAppLogic::default();
            let actions = QuiAppActions {
                queue: app_logic.deferred_actions.clone(),
                clipboard: Rc::new(RefCell::new(None)),
                choose_handler_queue: app_logic.choose_handler_queue.clone(),
                dialog_queue: app_logic.dialog_queue.clone(),
                pending_exit: app_logic.pending_exit.clone(),
            };
            let locals = PyDict::new(py);
            locals
                .set_item("actions", Py::new(py, actions).expect("wrap QuiAppActions"))
                .expect("set actions");
            py.run(
                c"def handle(event):\n    actions.show_overlay(\
                  'message_dialog', {'title': 'Title', 'body': 'Body', \
                  'buttons': [{'id': 'ok', 'label': 'OK'}]})\n",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();
            app_logic.handler = Some(handle);

            let mut backend = quadraui::gtk::GtkBackend::new();
            let reaction = app_logic.handle(
                UiEvent::KeyPressed {
                    key: Key::Char('a'),
                    modifiers: Modifiers::default(),
                    repeat: false,
                },
                &mut backend,
            );

            assert!(
                app_logic.engine.dialog_open(),
                "the dialog queued mid-dispatch must be applied against the \
                live GtkBackend by the time handle returns, not left \
                pending until some headless driver resumes stepping"
            );
            assert_eq!(
                reaction,
                Reaction::Redraw,
                "applying a deferred action must still force a repaint even \
                though the handler itself returned no explicit reaction"
            );
        });
    }

    /// On `macos`/`win`, `PyAppLogic::setup` stashes the live backend's
    /// `Backend::waker` into `captured_waker` so `run_native`'s real arms
    /// can read it straight back out, once `GtkRunner`-equivalent
    /// construction (`MacRunner::new`/`WinRunner::new_with`) returns, and
    /// swap it onto `QuiApp::current_waker` for the pump loop's whole
    /// duration -- see that field's own doc. Driven through `TuiDriver::new`
    /// purely as a headless `AppLogic` harness here, since it calls
    /// `setup` exactly the way every real runner does; no real window or
    /// `target_os` gate is involved, so this pins the capture itself on
    /// every host, including the Linux CI leg that only ever typechecks
    /// this feature's non-native arm.
    #[cfg(any(feature = "macos", feature = "win"))]
    #[test]
    fn setup_captures_waker_for_run_native_to_read_back() {
        Python::attach(|_py| {
            let app_logic = PyAppLogic::default();
            let captured_waker = app_logic.captured_waker.clone();
            let _driver = TuiDriver::new(app_logic, 10, 10);

            assert!(
                captured_waker.take().is_some(),
                "setup must stash a waker for run_native's macos/win arms \
                to read back and swap onto QuiApp::current_waker before \
                its pump loop starts"
            );
        });
    }

    /// On the `macos` feature without `gtk`, `NativeAppLogic` downgrades a
    /// non-`WindowClose` `Reaction::Exit` (e.g. a handler returning
    /// `False`) to `Reaction::Continue` and records the request on
    /// `exit_requested`, instead of letting it reach `apply_reaction`'s own
    /// `Exit` branch -- which would call `[NSApp terminate:]` and kill the
    /// whole process rather than letting `run_native`'s pump loop return
    /// control normally. The `q` keystroke mirrors the quit key
    /// `examples/native_window_demo.py` answers with `return False`.
    /// Driven through `TuiDriver` purely as a headless `AppLogic` harness
    /// here; no real window is involved, and no `target_os` gate, so this
    /// covers the downgrade on every host.
    #[cfg(all(feature = "macos", not(feature = "gtk")))]
    #[test]
    fn native_app_logic_downgrades_handler_exit_to_continue() {
        Python::attach(|py| {
            let handler = py
                .eval(c"lambda event: False", None, None)
                .expect("lambda literal")
                .unbind();
            let inner = PyAppLogic {
                handler: Some(handler),
                ..Default::default()
            };
            let exit_requested = Rc::new(Cell::new(false));
            let logic = NativeAppLogic {
                inner: AppHost::Plain(Box::new(inner)),
                exit_requested: exit_requested.clone(),
            };
            let mut driver = TuiDriver::new(logic, 10, 10);

            let reaction = driver.dispatch(UiEvent::KeyPressed {
                key: Key::Char('q'),
                modifiers: Modifiers::default(),
                repeat: false,
            });

            assert_eq!(
                reaction,
                Reaction::Continue,
                "a non-WindowClose exit must not propagate as Reaction::Exit"
            );
            assert!(
                exit_requested.get(),
                "the downgrade must still flag the pump loop to stop"
            );
        });
    }

    /// Same downgrade, but via the `tick` path (an `on_tick` handler
    /// returning `False` rather than an event handler).
    #[cfg(all(feature = "macos", not(feature = "gtk")))]
    #[test]
    fn native_app_logic_downgrades_tick_exit_to_continue() {
        Python::attach(|py| {
            let on_tick = py
                .eval(c"lambda: False", None, None)
                .expect("lambda literal")
                .unbind();
            let inner = PyAppLogic {
                on_tick: Some(on_tick),
                ..Default::default()
            };
            let exit_requested = Rc::new(Cell::new(false));
            let logic = NativeAppLogic {
                inner: AppHost::Plain(Box::new(inner)),
                exit_requested: exit_requested.clone(),
            };
            let mut driver = TuiDriver::new(logic, 10, 10);

            let reaction = driver.tick();

            assert_eq!(
                reaction,
                Reaction::Continue,
                "a non-WindowClose exit must not propagate as Reaction::Exit"
            );
            assert!(
                exit_requested.get(),
                "the downgrade must still flag the pump loop to stop"
            );
        });
    }

    /// Builds a [`NativeAppLogic`] wrapping `inner`, on whichever native
    /// feature is enabled — a thin helper so the `WindowClose`-only tests
    /// below (none of which exercise the macOS-only non-`WindowClose`
    /// downgrade) can run on `gtk`/`win` too, not just `macos`.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    fn native_app_logic_for_window_close(inner: PyAppLogic) -> NativeAppLogic {
        NativeAppLogic {
            inner: AppHost::Plain(Box::new(inner)),
            #[cfg(all(feature = "macos", not(feature = "gtk")))]
            exit_requested: Rc::new(Cell::new(false)),
        }
    }

    /// A registered handler returning `True` (the "stay" answer — see
    /// [`reaction_from_window_close_return`]) vetoes a `WindowClose`:
    /// `NativeAppLogic` must return exactly what the handler produced, not
    /// force `Reaction::Exit`. This branch of `NativeAppLogic::handle` has
    /// nothing macOS-specific about it, so this runs on `gtk`/`win` too.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    #[test]
    fn native_app_logic_window_close_handler_veto_stays_open() {
        Python::attach(|py| {
            let handler = py
                .eval(c"lambda event: True", None, None)
                .expect("lambda literal")
                .unbind();
            let inner = PyAppLogic {
                handler: Some(handler),
                ..Default::default()
            };
            let logic = native_app_logic_for_window_close(inner);
            let mut driver = TuiDriver::new(logic, 10, 10);

            let reaction = driver.dispatch(UiEvent::WindowClose);

            assert_eq!(
                reaction,
                Reaction::Continue,
                "a handler returning True must veto the close"
            );
        });
    }

    /// A registered handler returning `False` (the "confirm" answer)
    /// confirms a `WindowClose`: `NativeAppLogic` returns the handler's own
    /// `Reaction::Exit` unchanged.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    #[test]
    fn native_app_logic_window_close_handler_confirm_exits() {
        Python::attach(|py| {
            let handler = py
                .eval(c"lambda event: False", None, None)
                .expect("lambda literal")
                .unbind();
            let inner = PyAppLogic {
                handler: Some(handler),
                ..Default::default()
            };
            let logic = native_app_logic_for_window_close(inner);
            let mut driver = TuiDriver::new(logic, 10, 10);

            let reaction = driver.dispatch(UiEvent::WindowClose);

            assert_eq!(reaction, Reaction::Exit);
        });
    }

    /// A registered handler that returns `None` (no explicit `return` —
    /// the common case for a handler with no opinion about closing, the
    /// same shape `examples/file_manager.py`'s quit wrapper uses) must
    /// *not* veto the close: the window stays closable by the window
    /// manager's own ×/Alt-F4/close button even though a handler is
    /// registered, exactly as if no handler had been registered at all.
    /// See [`reaction_from_window_close_return`]'s doc for why this is the
    /// opposite default from every other event.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    #[test]
    fn native_app_logic_window_close_handler_no_opinion_exits_by_default() {
        Python::attach(|py| {
            let handler = py
                .eval(c"lambda event: None", None, None)
                .expect("lambda literal")
                .unbind();
            let inner = PyAppLogic {
                handler: Some(handler),
                ..Default::default()
            };
            let logic = native_app_logic_for_window_close(inner);
            let mut driver = TuiDriver::new(logic, 10, 10);

            let reaction = driver.dispatch(UiEvent::WindowClose);

            assert_eq!(
                reaction,
                Reaction::Exit,
                "a handler with no opinion about closing must not veto it"
            );
        });
    }

    /// With no handler registered at all, `WindowClose` still forces
    /// `Reaction::Exit` — the default for an app that never opted into
    /// vetoing a close.
    #[cfg(any(feature = "gtk", feature = "macos", feature = "win"))]
    #[test]
    fn native_app_logic_window_close_with_no_handler_exits_by_default() {
        let logic = native_app_logic_for_window_close(PyAppLogic::default());
        let mut driver = TuiDriver::new(logic, 10, 10);

        let reaction = driver.dispatch(UiEvent::WindowClose);

        assert_eq!(reaction, Reaction::Exit);
    }

    /// A render callback returning `{"row": [...]}` lays its children out
    /// side by side rather than stacked: a `tree` leaf and a `data_table`
    /// leaf share the same top row, with the tree's columns entirely to
    /// the left of the table's.
    #[test]
    fn render_callback_row_places_children_side_by_side() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let callback = py
                .eval(
                    c"lambda: {\"row\": [\
                        {\"id\": \"tree:1\", \"tree\": {\
                            \"id\": \"tree:1\", \
                            \"rows\": [{\
                                \"path\": [0], \"indent\": 0, \"icon\": None, \
                                \"text\": {\"spans\": [{\"text\": \"Alpha\", \"fg\": None, \"bg\": None}]}, \
                                \"badge\": None, \"is_expanded\": None\
                            }], \
                            \"selection_mode\": \"Single\", \"selected_path\": None, \
                            \"style\": {\
                                \"indent\": 2, \"show_chevrons\": True, \
                                \"chevron_expanded\": \"v\", \"chevron_collapsed\": \">\"\
                            }\
                        }}, \
                        {\"id\": \"table:1\", \"data_table\": {\
                            \"id\": \"table:1\", \
                            \"columns\": [{\"title\": \"Name\"}], \
                            \"rows\": [{\"cells\": [{\"spans\": [{\"text\": \"Row1\", \"fg\": None, \"bg\": None}]}]}]\
                        }}\
                    ]}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate")
                .unbind();
            app.set_render(callback);

            let screen = app.screen().expect("render must not raise");
            assert!(screen.contains("Alpha"), "tree content must be painted");
            assert!(screen.contains("Name"), "table header must be painted");
            assert!(screen.contains("Row1"), "table content must be painted");

            let tree_bounds = app
                .driver
                .find_bounds("Alpha")
                .expect("tree content must be on screen");
            // The table's own header row ("Name") shares the leaf's top row
            // with the tree's first row ("Alpha"); the table's data row
            // ("Row1") is one row further down *inside the table's own
            // leaf*, not stacked below the tree's leaf.
            let header_bounds = app
                .driver
                .find_bounds("Name")
                .expect("table header must be on screen");
            let table_bounds = app
                .driver
                .find_bounds("Row1")
                .expect("table content must be on screen");

            assert_eq!(
                tree_bounds.y, header_bounds.y,
                "a Row's children must share the same top row, not stack vertically"
            );
            assert!(
                tree_bounds.x + tree_bounds.width <= header_bounds.x,
                "the tree's columns must be entirely left of the table's: tree={tree_bounds:?} header={header_bounds:?}"
            );
            assert!(
                tree_bounds.x + tree_bounds.width <= table_bounds.x,
                "the tree's columns must be entirely left of the table's: tree={tree_bounds:?} table={table_bounds:?}"
            );
        });
    }

    /// Binds the native [`current_ctx`] function under the name
    /// `"current_ctx"` in `locals` so a `py.run`-defined render callback
    /// can call it directly, without needing a real `import quadraui` --
    /// the shared setup every `render_ctx_*` test below starts from.
    fn bind_current_ctx(py: Python<'_>, locals: &Bound<'_, PyDict>) {
        locals
            .set_item(
                "current_ctx",
                wrap_pyfunction!(current_ctx, py).expect("wrap current_ctx"),
            )
            .expect("set current_ctx in locals");
    }

    /// `quadraui.current_ctx()` is reachable from inside a render callback
    /// and answers from the live (headless `TuiBackend`) backend painting
    /// that frame: `cell_grid` is `True` and `measure_text` returns a
    /// cell count, matching [`Backend::cell_grid`]/[`Backend::measure_text`]'s
    /// own TUI contract.
    #[test]
    fn render_ctx_is_reachable_from_current_ctx_during_render() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            py.run(
                c"
captured = {}
def render():
    ctx = current_ctx()
    captured['cell_grid'] = ctx.cell_grid()
    captured['scale'] = ctx.scale()
    captured['width'] = ctx.measure_text('abc')[0]
    captured['line_height'] = ctx.line_height()
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app.set_render(render_fn);
            app.screen().expect("render must not raise");

            let captured = locals
                .get_item("captured")
                .expect("dict lookup")
                .expect("captured must be defined");
            let cell_grid: bool = captured
                .get_item("cell_grid")
                .expect("dict lookup")
                .extract()
                .expect("cell_grid must be a bool");
            assert!(cell_grid, "the headless TuiBackend is a cell grid");
            let width: f32 = captured
                .get_item("width")
                .expect("dict lookup")
                .extract()
                .expect("width must be a float");
            assert_eq!(width, 3.0, "TUI measure_text returns a cell count");
            let line_height: f32 = captured
                .get_item("line_height")
                .expect("dict lookup")
                .extract()
                .expect("line_height must be a float");
            assert_eq!(line_height, 1.0, "TUI line_height is one cell");
        });
    }

    /// `quadraui.current_ctx()` returns `None` outside of a render call --
    /// before the first render, and from a plain top-level script call.
    #[test]
    fn current_ctx_is_none_outside_a_render_call() {
        Python::attach(|py| {
            assert!(current_ctx(py).is_none());
        });
    }

    /// A `RenderCtx` handed out by one render call raises
    /// `StaleRenderCtxError` -- not a crash -- if a script stashes it
    /// somewhere and calls `measure_text`/`line_height`/`char_width` on it
    /// after that render call has already returned.
    #[test]
    fn render_ctx_measure_methods_raise_once_stale() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            py.run(
                c"
stashed = {}
def render():
    stashed['ctx'] = current_ctx()
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app.set_render(render_fn);
            app.screen().expect("render must not raise");

            let stashed = locals
                .get_item("stashed")
                .expect("dict lookup")
                .expect("stashed must be defined");
            let ctx = stashed
                .get_item("ctx")
                .expect("ctx must have been captured");
            let err = ctx
                .call_method1("measure_text", ("abc",))
                .expect_err("a stale RenderCtx must raise, not return a number");
            assert!(
                err.is_instance_of::<StaleRenderCtxError>(py),
                "wrong exception type: {err}"
            );
        });
    }

    /// A `RenderCtx` whose backend is still live (the render call that
    /// handed it out hasn't returned yet) raises the same
    /// `StaleRenderCtxError` -- not a dangling-pointer dereference -- if a
    /// script hands it to another thread and calls `measure_text` on it
    /// from there before that render call returns. `RenderCtx` not being
    /// `unsendable` anymore (see its own doc) makes the attempt itself
    /// legal; `with_backend`'s own `creation_thread` check is what keeps
    /// the live pointer read thread-confined regardless.
    #[test]
    fn render_ctx_live_access_from_another_thread_raises_instead_of_reading_the_pointer() {
        use pyo3::types::PyCFunction;

        Python::attach(|py| {
            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            locals
                .set_item(
                    "run_on_another_thread",
                    PyCFunction::new_closure(
                        py,
                        None,
                        None,
                        |args, _kwargs| -> PyResult<Py<PyAny>> {
                            let py = args.py();
                            let callable: Py<PyAny> = args.get_item(0)?.unbind();
                            Ok(run_py_callable_on_a_new_os_thread(py, callable))
                        },
                    )
                    .expect("build run_on_another_thread closure"),
                )
                .expect("set run_on_another_thread");
            py.run(
                c"
captured = {}
def render():
    ctx = current_ctx()
    captured['result'] = run_on_another_thread(lambda: ctx.measure_text('abc'))
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app.set_render(render_fn);
            app.screen().expect("render must not raise");

            let result = locals
                .get_item("captured")
                .expect("dict lookup")
                .expect("captured must be defined")
                .get_item("result")
                .expect("result must have been recorded");
            let message: String = result
                .extract()
                .expect("run_on_another_thread records the exception's str() on failure");
            assert!(
                message.contains("can only be used on the thread that received it"),
                "wrong message: {message}"
            );
        });
    }

    /// Calls the no-argument `callable` on a brand-new OS thread, under its
    /// own freshly attached GIL, and joins it before returning -- the
    /// `render_ctx_live_access_from_another_thread_raises_instead_of_
    /// reading_the_pointer` test's way of handing a *live* `RenderCtx` to
    /// another thread without the render call that owns it ever returning
    /// in between. Returns the call's result on success, or the raised
    /// exception's `str()` on failure -- there is no live `Python<'_>`
    /// token in the calling thread's frame to re-raise through once the
    /// callable has run on a different one.
    ///
    /// `py.detach` releases this thread's own GIL hold for the span of the
    /// join: without it, the calling thread (still inside the render call
    /// that is itself holding the GIL) would block forever waiting for the
    /// spawned thread, which in turn blocks forever on `Python::attach`
    /// waiting for a GIL the calling thread never releases.
    ///
    /// A plain Rust function, not `#[pyfunction]` -- the test above wraps
    /// it in a `PyCFunction` closure itself, so this stays out of the wire
    /// stub generator's module-level function scan instead of showing up
    /// as public API for a helper that exists only for this test.
    fn run_py_callable_on_a_new_os_thread(py: Python<'_>, callable: Py<PyAny>) -> Py<PyAny> {
        let handle = thread::spawn(move || {
            Python::attach(|py| match callable.call0(py) {
                Ok(value) => value,
                Err(err) => err.to_string().into_pyobject(py).unwrap().unbind().into(),
            })
        });
        py.detach(|| handle.join())
            .expect("spawned thread must not panic")
    }

    /// A `RenderCtx` trapped in a Python reference cycle (closing over it
    /// via a nested function the way `handler_queues_show_overlay_via_
    /// actions_handle_without_reentrant_borrow` above traps a
    /// `QuiAppActions`) only becomes unreachable once Python's cyclic GC
    /// breaks that cycle, which can run on any thread holding the GIL --
    /// exactly the scenario `RenderCtx`'s own doc describes, and exactly
    /// what a background thread calling into `quadraui` while a live app's
    /// render loop runs on another thread can trigger incidentally.
    /// Collecting it from a different OS thread than the one that created
    /// it must raise no unraisable `RenderCtx` exception of its own (see
    /// the final assertion for why the check is scoped to `RenderCtx`
    /// rather than "nothing unraisable at all").
    #[test]
    fn render_ctx_trapped_in_a_cycle_survives_cross_thread_gc() {
        use pyo3::types::PyCFunction;

        // `sys.unraisablehook` is interpreter-global, not thread-local, and
        // this test binary runs every `#[test]` in the same process --
        // restoring the hook this installs once the test is done (even if
        // an assertion below panics) keeps it from leaking into whichever
        // other test's `gc.collect()` happens to run concurrently.
        struct RestoreHook(Py<PyAny>);
        impl Drop for RestoreHook {
            fn drop(&mut self) {
                Python::attach(|py| {
                    let _ = py
                        .import("sys")
                        .and_then(|sys| sys.setattr("unraisablehook", self.0.clone_ref(py)));
                });
            }
        }

        let (unraisable, _restore_hook): (Py<PyList>, RestoreHook) = Python::attach(|py| {
            let sys = py.import("sys").expect("import sys");
            let previous_hook: Py<PyAny> = sys
                .getattr("unraisablehook")
                .expect("read sys.unraisablehook")
                .unbind();

            let unraisable = PyList::empty(py);
            sys.setattr(
                "unraisablehook",
                PyCFunction::new_closure(py, None, None, {
                    let unraisable = unraisable.clone().unbind();
                    move |args, _kwargs| -> PyResult<()> {
                        let py = args.py();
                        unraisable.bind(py).append(args.get_item(0)?.str()?)?;
                        Ok(())
                    }
                })
                .expect("build unraisablehook closure"),
            )
            .expect("install sys.unraisablehook");

            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            // `render`'s own `__globals__` is `locals`, and `locals["render"]`
            // is `render` -- a reference cycle, same shape as the
            // `QuiAppActions` test above. `render` also closes over `ctx`
            // via the nested `grab` function, so the cycle keeps `ctx` alive
            // past this call too.
            py.run(
                c"
def render():
    ctx = current_ctx()
    def grab():
        return ctx
    render.grabber = grab
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app.set_render(render_fn);
            app.screen().expect("render must not raise");
            drop(app);
            drop(locals);
            (unraisable.unbind(), RestoreHook(previous_hook))
        });

        // Nothing outside the `Python::attach` call above holds `render`/
        // `locals` anymore, so the cycle is unreachable, but only Python's
        // cyclic GC (not refcounting) can actually break it. Collect
        // explicitly on a different OS thread -- the exact shape of the
        // reported bug -- and confirm it raises nothing unraisable.
        thread::spawn(|| {
            Python::attach(|py| {
                py.import("gc")
                    .and_then(|gc| gc.call_method0("collect"))
                    .expect("gc.collect must not raise");
            });
        })
        .join()
        .expect("background thread must not panic");

        Python::attach(|py| {
            let unraisable = unraisable.bind(py);
            // Filtered to this test's own `RenderCtx`, not asserted empty
            // outright: `sys.unraisablehook` is interpreter-global, and
            // cargo runs every `#[test]` in this module as parallel OS
            // threads sharing one interpreter, so another test's own
            // unrelated `gc.collect()` (e.g. `QuiAppActions`' own
            // cross-thread-drop test above) can run while this hook is
            // installed and land its own, unrelated entry here too --
            // harmless to that other test (which never reads this hook's
            // output either way), but not something this assertion should
            // fail on.
            let render_ctx_entries: Vec<String> = unraisable
                .iter()
                .filter_map(|entry| entry.str().ok().map(|s| s.to_string()))
                .filter(|entry| entry.contains("RenderCtx"))
                .collect();
            assert!(
                render_ctx_entries.is_empty(),
                "gc.collect on another thread reported an unraisable RenderCtx exception: \
                 {render_ctx_entries:?}"
            );
        });
    }

    /// `RenderCtx.theme_token`/`style_token` read the live theme/style by
    /// field name, and track `set_theme`/`set_style` across frames -- the
    /// "a theme token switches value when the theme switches" acceptance
    /// scenario.
    #[test]
    fn render_ctx_theme_token_switches_when_the_theme_switches() {
        Python::attach(|py| {
            // `QuiApp::set_theme` is one of the methods restricted via
            // `Py<Self>` (see `guard_against_reentrant_call`'s own doc),
            // so this test needs a `Py<QuiApp>` handle rather than the
            // plain `QuiApp` value every other test in this module uses.
            let app = Py::new(
                py,
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions"),
            )
            .expect("wrap QuiApp");
            let locals = PyDict::new(py);
            bind_current_ctx(py, &locals);
            py.run(
                c"
captured = {}
def render():
    ctx = current_ctx()
    captured['accent_fg'] = ctx.theme_token('accent_fg')
    captured['unknown'] = ctx.theme_token('not_a_real_field')
    captured['padding'] = ctx.style_token('padding')
    return {}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render_fn: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            app.bind(py).borrow_mut().set_render(render_fn);
            app.bind(py)
                .borrow_mut()
                .screen()
                .expect("render must not raise");

            let captured = locals
                .get_item("captured")
                .expect("dict lookup")
                .expect("captured must be defined");
            assert!(
                captured.get_item("unknown").expect("dict lookup").is_none(),
                "an unrecognized field name must look up to None"
            );
            let before: std::collections::HashMap<String, u8> = captured
                .get_item("accent_fg")
                .expect("dict lookup")
                .extract()
                .expect("accent_fg must decode as an {r, g, b, a} dict");
            let padding: f32 = captured
                .get_item("padding")
                .expect("dict lookup")
                .extract()
                .expect("padding must decode as a float");
            assert_eq!(padding, quadraui::Style::default().padding);

            let overrides = PyDict::new(py);
            overrides
                .set_item("accent_fg", "#010203")
                .expect("set accent_fg override");
            QuiApp::set_theme(app.clone_ref(py), py, &overrides).expect("set_theme must not raise");
            app.bind(py)
                .borrow_mut()
                .screen()
                .expect("render must not raise");
            let after: std::collections::HashMap<String, u8> = locals
                .get_item("captured")
                .expect("dict lookup")
                .expect("captured must be defined")
                .get_item("accent_fg")
                .expect("dict lookup")
                .extract()
                .expect("accent_fg must decode as an {r, g, b, a} dict");
            assert_ne!(
                before, after,
                "overriding accent_fg must change what theme_token('accent_fg') reports"
            );
            assert_eq!(after["r"], 1);
            assert_eq!(after["g"], 2);
            assert_eq!(after["b"], 3);
            assert_eq!(after["a"], 255);
        });
    }

    /// A render callback's `"style"` key on a `"row"` and a nested `"style"`
    /// on one of its `"button"` leaves each scope to their own subtree: an
    /// unstyled sibling button inherits the row's own override, while the
    /// styled leaf's own override wins over it -- the same acceptance
    /// scenario `quadraui_binding_core::render::tests::
    /// styled_wrapper_scopes_an_override_to_its_own_subtree_and_composes_with_nesting`
    /// covers at the binding-core layer, exercised here end to end through
    /// a real Python render callback.
    #[test]
    fn render_callback_style_key_scopes_an_override_to_its_own_subtree() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(42, 3, None, None, false, None, None).expect("valid dimensions");
            let callback = py
                .eval(
                    c"lambda: {\"row\": [\
                        {\"id\": \"a\", \"button\": {\"id\": \"a\", \"label\": \"Alpha\", \"variant\": \"Secondary\"}}, \
                        {\
                            \"id\": \"b\", \"button\": {\"id\": \"b\", \"label\": \"Bravo\", \"variant\": \"Secondary\"}, \
                            \"style\": {\"fg\": \"#00ff00\"}\
                        }, \
                        {\"id\": \"c\", \"button\": {\"id\": \"c\", \"label\": \"Charlie\", \"variant\": \"Secondary\"}}\
                    ], \"style\": {\"fg\": \"#ff0000\"}}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate")
                .unbind();
            app.set_render(callback);
            app.screen().expect("render must not raise");

            let (ax, ay) = app.driver.find("Alpha").expect("Alpha must be on screen");
            let (bx, by) = app.driver.find("Bravo").expect("Bravo must be on screen");
            let (cx, cy) = app
                .driver
                .find("Charlie")
                .expect("Charlie must be on screen");

            let alpha_fg = app
                .driver
                .style_at(ax as u16, ay as u16)
                .expect("style at Alpha")
                .fg;
            let bravo_fg = app
                .driver
                .style_at(bx as u16, by as u16)
                .expect("style at Bravo")
                .fg;
            let charlie_fg = app
                .driver
                .style_at(cx as u16, cy as u16)
                .expect("style at Charlie")
                .fg;

            assert_eq!(
                ratatui_rgb(alpha_fg),
                (255, 0, 0),
                "Alpha has no override of its own, so it inherits the row's"
            );
            assert_eq!(
                ratatui_rgb(bravo_fg),
                (0, 255, 0),
                "Bravo's own nested override wins over the row's"
            );
            assert_eq!(
                ratatui_rgb(charlie_fg),
                (255, 0, 0),
                "Charlie (Bravo's sibling) is unaffected by Bravo's own override, \
                 and still inherits the row's"
            );
        });
    }

    /// The headline `"style"` case: a plain `"bg"` override is a no-op on
    /// a `"button"` leaf's own fill -- `Button`'s TUI painter reads
    /// `Theme::surface_bg` (every variant but `Primary`/`Icon`), never
    /// `Theme::background` -- while `"surface_bg"` (the semantic alias
    /// `quadraui_binding_core::layout::StyleOverride`'s own doc calls out)
    /// actually reaches it. Exercised end to end through a real Python
    /// render callback, the same way
    /// `render_callback_style_key_scopes_an_override_to_its_own_subtree`
    /// covers `"fg"`.
    #[test]
    fn render_callback_style_key_surface_bg_is_the_alias_a_button_fill_actually_reads() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(60, 3, None, None, false, None, None).expect("valid dimensions");
            let callback = py
                .eval(
                    c"lambda: {\"row\": [\
                        {\
                            \"id\": \"plain\", \
                            \"button\": {\"id\": \"plain\", \"label\": \"Plain\", \"variant\": \"Secondary\"}\
                        }, \
                        {\
                            \"id\": \"bg\", \
                            \"button\": {\"id\": \"bg\", \"label\": \"BgOnly\", \"variant\": \"Secondary\"}, \
                            \"style\": {\"bg\": \"#00ff00\"}\
                        }, \
                        {\
                            \"id\": \"surface\", \
                            \"button\": {\"id\": \"surface\", \"label\": \"SurfaceBg\", \"variant\": \"Secondary\"}, \
                            \"style\": {\"surface_bg\": \"#00ff00\"}\
                        }\
                    ]}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate")
                .unbind();
            app.set_render(callback);
            app.screen().expect("render must not raise");

            let (px, py_) = app.driver.find("Plain").expect("Plain must be on screen");
            let (bx, by) = app.driver.find("BgOnly").expect("BgOnly must be on screen");
            let (sx, sy) = app
                .driver
                .find("SurfaceBg")
                .expect("SurfaceBg must be on screen");

            let plain_bg = app
                .driver
                .style_at(px as u16, py_ as u16)
                .expect("style at Plain")
                .bg;
            let bg_only_bg = app
                .driver
                .style_at(bx as u16, by as u16)
                .expect("style at BgOnly")
                .bg;
            let surface_bg_bg = app
                .driver
                .style_at(sx as u16, sy as u16)
                .expect("style at SurfaceBg")
                .bg;

            assert_eq!(
                ratatui_rgb(bg_only_bg),
                ratatui_rgb(plain_bg),
                "a plain \"bg\" override must not change a Secondary button's fill \
                 -- it reads Theme::surface_bg, not Theme::background"
            );
            assert_eq!(
                ratatui_rgb(surface_bg_bg),
                (0, 255, 0),
                "\"surface_bg\" is the alias that actually reaches a Secondary \
                 button's fill"
            );
        });
    }

    /// A render callback may place more than one instance of the same
    /// primitive kind in a layout tree -- two `data_table`s in a `Row` both
    /// render, each addressable by its own leaf `id`.
    #[test]
    fn render_callback_row_supports_multiple_instances_of_the_same_kind() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(60, 20, None, None, false, None, None).expect("valid dimensions");
            let callback = py
                .eval(
                    c"lambda: {\"row\": [\
                        {\"id\": \"table:left\", \"data_table\": {\
                            \"id\": \"table:left\", \
                            \"columns\": [{\"title\": \"Name\"}], \
                            \"rows\": [{\"cells\": [{\"spans\": [{\"text\": \"LeftCell\", \"fg\": None, \"bg\": None}]}]}]\
                        }}, \
                        {\"id\": \"table:right\", \"data_table\": {\
                            \"id\": \"table:right\", \
                            \"columns\": [{\"title\": \"Name\"}], \
                            \"rows\": [{\"cells\": [{\"spans\": [{\"text\": \"RightCell\", \"fg\": None, \"bg\": None}]}]}]\
                        }}\
                    ]}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate")
                .unbind();
            app.set_render(callback);

            assert!(
                app.screen_contains("LeftCell")
                    .expect("render must not raise"),
                "the first data_table instance must render"
            );
            assert!(
                app.screen_contains("RightCell")
                    .expect("render must not raise"),
                "the second data_table instance must render"
            );
        });
    }

    /// A render callback returning `{"split": {...}}` divides its area into
    /// two unequal panes at `ratio`; pushing a `SplitDividerDragged` event
    /// to a handler that writes the new ratio into the same Python state the
    /// render callback reads moves the divider on the very next frame — the
    /// state -> `render(state)` loop, applied to a `Split` instead of a flat
    /// slot. The new boundary is found via `find_bounds`, never a hardcoded
    /// column, so this only passes if the divider actually moved to ~70% of
    /// the width rather than merely re-painting at the old position.
    #[test]
    fn split_divider_drag_event_moves_the_divider_on_next_frame() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
state = {'ratio': 0.5}

def render():
    return {'split': {
        'id': 'main-split',
        'orientation': 'horizontal',
        'ratio': state['ratio'],
        'first': {'id': 'text:left', 'text_display': {
            'id': 'text:left',
            'lines': [{'spans': [{'text': 'LEFT', 'fg': None, 'bg': None}]}],
        }},
        'second': {'id': 'text:right', 'text_display': {
            'id': 'text:right',
            'lines': [{'spans': [{'text': 'RIGHT', 'fg': None, 'bg': None}]}],
        }},
    }}

def handle(event):
    state['ratio'] = event['SplitDividerDragged']['new_ratio']
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let width = 40u16;
            let mut app = QuiApp::new(width, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");

            assert!(
                app.screen_contains("LEFT").expect("render must not raise"),
                "left pane must be painted at the initial ratio"
            );
            let left_before = app
                .driver
                .find_bounds("LEFT")
                .expect("left pane must be on screen");
            let right_before = app
                .driver
                .find_bounds("RIGHT")
                .expect("right pane must be on screen");
            assert!(
                left_before.x < right_before.x,
                "the first pane must be left of the second at a 0.5 ratio"
            );

            let event = py
                .eval(
                    c"{'SplitDividerDragged': {'tree': 'main-split', 'split_index': 0, 'new_ratio': 0.7}}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate");
            let event_dict = event.cast::<PyDict>().expect("dict literal must be a dict");
            app.push_event(event_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let right_after = app
                .driver
                .find_bounds("RIGHT")
                .expect("right pane must still be on screen");
            assert!(
                right_after.x > right_before.x,
                "dragging the divider to a larger ratio must widen the first pane: \
                 before={right_before:?} after={right_after:?}"
            );
            let fraction = right_after.x / f32::from(width);
            assert!(
                (fraction - 0.7).abs() <= 0.05,
                "the second pane must now start at ~70% of the width, got {fraction} \
                 (right_after={right_after:?}, width={width})"
            );
        });
    }

    /// A render callback returning `{"tabs": {...}}` paints the strip plus
    /// the `selected` tab's `content`; pushing a `TabBar`/`TabActivated`
    /// event to a handler that writes the new index into the same Python
    /// state the render callback reads switches which tab's content paints
    /// on the very next frame, each tab's content being an ordinary
    /// `data_table` subtree distinct from the other tab's.
    #[test]
    fn tabs_container_shows_selected_tabs_content_and_switches_on_select_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
state = {'selected': 0}

def render():
    return {'tabs': {
        'id': 'tabs:main',
        'selected': state['selected'],
        'tabs': [
            {'id': 'tab:alpha', 'title': 'Alpha', 'content': {'id': 'table:alpha', 'data_table': {
                'id': 'table:alpha',
                'columns': [{'title': 'Name'}],
                'rows': [{'cells': [{'spans': [{'text': 'AlphaRow', 'fg': None, 'bg': None}]}]}],
            }}},
            {'id': 'tab:beta', 'title': 'Beta', 'content': {'id': 'table:beta', 'data_table': {
                'id': 'table:beta',
                'columns': [{'title': 'Name'}],
                'rows': [{'cells': [{'spans': [{'text': 'BetaRow', 'fg': None, 'bg': None}]}]}],
            }}},
        ],
    }}

def handle(event):
    state['selected'] = event['TabBar'][1]['TabActivated']['index']
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");

            assert!(
                app.screen_contains("Alpha").expect("render must not raise"),
                "the first tab's title must render in the strip"
            );
            assert!(
                app.screen_contains("Beta").expect("render must not raise"),
                "the second tab's title must render in the strip even while unselected"
            );
            assert!(
                app.screen_contains("AlphaRow")
                    .expect("render must not raise"),
                "the first (selected) tab's content must render"
            );
            assert!(
                !app.screen_contains("BetaRow")
                    .expect("render must not raise"),
                "the second (unselected) tab's content must not render"
            );

            let event = py
                .eval(
                    c"{'TabBar': ['tabs:main', {'TabActivated': {'index': 1}}]}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate");
            let event_dict = event.cast::<PyDict>().expect("dict literal must be a dict");
            app.push_event(event_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            assert!(
                app.screen_contains("BetaRow")
                    .expect("render must not raise"),
                "selecting the second tab must paint its content"
            );
            assert!(
                !app.screen_contains("AlphaRow")
                    .expect("render must not raise"),
                "the first tab's content must no longer render once deselected"
            );
        });
    }

    /// A render callback returning `{"scroll": {...}}` paints its `content`
    /// subtree, and that subtree's own uncontrolled widget state is
    /// resolved every frame just as it would be outside a scroll: a
    /// `Tree`/`RowToggleExpand` event the engine stores (no Python state
    /// involved — the callback keeps sending the same `is_expanded: True`
    /// descriptor) collapses the branch on the next frame, pruning its
    /// child row from the screen.
    #[test]
    fn scroll_container_content_resolves_its_own_uncontrolled_widget_state() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'scroll': {
        'id': 'scroll:main',
        'axis': 'vertical',
        'content': {'id': 'tree:files', 'tree': {
            'id': 'tree:files',
            'rows': [
                {
                    'path': [0], 'indent': 0, 'icon': None,
                    'text': {'spans': [{'text': 'SrcDir', 'fg': None, 'bg': None}]},
                    'badge': None, 'is_expanded': True,
                },
                {
                    'path': [0, 0], 'indent': 1, 'icon': None,
                    'text': {'spans': [{'text': 'MainFile', 'fg': None, 'bg': None}]},
                    'badge': None, 'is_expanded': None,
                },
            ],
            'selection_mode': 'Single', 'selected_path': None,
            'scroll_offset': 0, 'has_focus': True,
            'style': {
                'indent': 2, 'show_chevrons': True,
                'chevron_expanded': '▾', 'chevron_collapsed': '▸',
                'row_height': 22,
            },
        }},
    }}

def handle(event):
    pass
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("SrcDir")
                    .expect("render must not raise"),
                "a scroll container must paint its content subtree"
            );
            assert!(
                app.screen_contains("MainFile")
                    .expect("render must not raise"),
                "the expanded branch's child row must paint inside the viewport"
            );

            let event = py
                .eval(
                    c"{'Tree': ['tree:files', {'RowToggleExpand': {'path': [0]}}]}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate");
            let event_dict = event.cast::<PyDict>().expect("dict literal must be a dict");
            app.push_event(event_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            assert!(
                app.screen_contains("SrcDir")
                    .expect("render must not raise"),
                "the collapsed branch row itself must stay on screen"
            );
            assert!(
                !app.screen_contains("MainFile")
                    .expect("render must not raise"),
                "collapsing the branch must prune its child row from the scroll's content"
            );
        });
    }

    /// A wheel `Scroll` landing on an uncontrolled `{"scroll": {...}}`
    /// container's own body/scrollbar moves its stored offset in
    /// `InteractionEngine::widget_state` — `resolve_layout_node`'s
    /// own `LayoutNode::Scroll` arm must read that back and resolve
    /// `scroll_node.offset` to it before the next `paint_layout`, or an
    /// uncontrolled scroll
    /// would stay pinned at its unresolved `None` -> `0.0` default forever,
    /// no matter how many wheel notches the engine already applied.
    #[test]
    fn scroll_container_wheel_notch_persists_its_offset_into_the_next_render() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'scroll': {
        'id': 'scroll:main',
        'axis': 'vertical',
        'content': {'column': [
            {'id': f'btn:{i}', 'button': {'id': f'btn:{i}', 'label': f'Item{i:02d}'}}
            for i in range(30)
        ]},
    }}

def handle(event):
    pass
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Item00")
                    .expect("render must not raise"),
                "the scroll must start painting from its own top"
            );
            assert!(
                !app.screen_contains("Item12")
                    .expect("render must not raise"),
                "a button far enough down must start out of the viewport"
            );

            // Lands on the vertical scrollbar's own track/thumb (the
            // rightmost column of the viewport, reserved whenever the
            // content overflows it) rather than on a button directly, so
            // the wheel resolves through `HitDetail::ScrollScrollbarThumb`'s
            // own `Some(*id)` shortcut -- `ScrollView::handle_wheel`'s own
            // doc: positive `delta.y` is forward/down.
            let event = py
                .eval(
                    c"{'Scroll': {'delta': {'x': 0.0, 'y': 3.0}, 'position': {'x': 39.0, 'y': 1.0}}}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate");
            let event_dict = event.cast::<PyDict>().expect("dict literal must be a dict");
            app.push_event(event_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            assert!(
                !app.screen_contains("Item00")
                    .expect("render must not raise"),
                "three notches down must scroll button 0 out of the viewport"
            );
            assert!(
                app.screen_contains("Item04")
                    .expect("render must not raise"),
                "the resolved offset must actually reach the next paint, not stay at 0"
            );
        });
    }

    /// A **controlled** `Scroll` (`offset` set on every render) must
    /// paint pinned on the very first frame, before `scroll_view_at`
    /// has any previous `PaintedHit::Scroll` to measure a real
    /// `max_offset` from. `resolve_layout_node`'s `Scroll` arm
    /// falls back to `f32::INFINITY` (not `0.0`) for that no-hit case,
    /// deferring the clamp to `paint_scroll`'s own measured-this-frame
    /// clamp instead of pre-emptively clamping a controlled 15.0 down
    /// to 0.0 for lack of prior geometry.
    #[test]
    fn scroll_container_with_a_controlled_offset_pins_it_on_the_first_frame() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'scroll': {
        'id': 'scroll:main',
        'axis': 'vertical',
        'offset': 15.0,
        'content': {'column': [
            {'id': f'btn:{i}', 'button': {'id': f'btn:{i}', 'label': f'Item{i:02d}'}}
            for i in range(30)
        ]},
    }}

def handle(event):
    pass
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                !app.screen_contains("Item00")
                    .expect("render must not raise"),
                "a controlled offset must pin the very first paint, not clamp to 0 \
                 for lack of a prior hit"
            );
            assert!(
                app.screen_contains("Item15")
                    .expect("render must not raise"),
                "offset 15.0 must actually reach the first paint"
            );
        });
    }

    /// A click on a tab's close `×` reaches the handler as
    /// `UiEvent::TabBar(id, TabBarEvent::TabClosed { index })`, distinct
    /// from a click on the tab body (`TabActivated`) — so a Python handler
    /// can drop the entry from its own `state["open"]` list and re-render
    /// without that tab's title or content.
    #[test]
    fn tabs_container_close_button_click_dispatches_tab_closed_with_its_index() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
state = {'open': ['Alpha', 'Beta'], 'selected': 0}

def render():
    return {'tabs': {
        'id': 'tabs:main',
        'selected': state['selected'],
        'tabs': [
            {'id': f'tab:{name}', 'title': name, 'content': {'id': f'text:{name}', 'text_display': {
                'id': f'text:{name}',
                'lines': [{'spans': [{'text': name, 'fg': None, 'bg': None}]}],
            }}}
            for name in state['open']
        ],
    }}

def handle(event):
    if 'FocusChanged' in event:
        return
    index = event['TabBar'][1]['TabClosed']['index']
    del state['open'][index]
    if state['selected'] >= len(state['open']):
        state['selected'] = max(0, len(state['open']) - 1)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Beta").expect("render must not raise"),
                "the second tab's title must render before it is closed"
            );

            let bar_id = WidgetId::new("tabs:main");
            let (cx, cy) = app
                .driver
                .tab_close_center(&bar_id, 1)
                .expect("the second tab must draw a close button by default");
            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(cx, cy),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            assert!(
                !app.screen_contains("Beta").expect("render must not raise"),
                "closing the second tab must drop its title from the strip"
            );
            assert!(
                app.screen_contains("Alpha").expect("render must not raise"),
                "the first tab must remain after closing the second"
            );
        });
    }

    /// A tab group is just a `Split` whose panes are each a `Tabs` -- no
    /// separate "group" concept. Nesting two `Tabs` under `first`/`second`
    /// renders both strips side by side, each with its own tab painting its
    /// own content independently of the other.
    #[test]
    fn tabs_nested_in_split_form_a_tab_group_rendered_side_by_side() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(60, 20, None, None, false, None, None).expect("valid dimensions");
            let callback = py
                .eval(
                    c"lambda: {'split': {\
                        'id': 'main-split', \
                        'orientation': 'horizontal', \
                        'ratio': 0.5, \
                        'first': {'tabs': {\
                            'id': 'tabs:left', \
                            'selected': 0, \
                            'tabs': [{'id': 'left:a', 'title': 'LeftTab', 'content': {\
                                'id': 'text:left', 'text_display': {\
                                    'id': 'text:left', \
                                    'lines': [{'spans': [{'text': 'LEFTCONTENT', 'fg': None, 'bg': None}]}], \
                                }\
                            }}], \
                        }}, \
                        'second': {'tabs': {\
                            'id': 'tabs:right', \
                            'selected': 0, \
                            'tabs': [{'id': 'right:a', 'title': 'RightTab', 'content': {\
                                'id': 'text:right', 'text_display': {\
                                    'id': 'text:right', \
                                    'lines': [{'spans': [{'text': 'RIGHTCONTENT', 'fg': None, 'bg': None}]}], \
                                }\
                            }}], \
                        }}, \
                    }}",
                    None,
                    None,
                )
                .expect("dict literal must evaluate")
                .unbind();
            app.set_render(callback);

            assert!(
                app.screen_contains("LeftTab")
                    .expect("render must not raise"),
                "the left tab group's strip must render"
            );
            assert!(
                app.screen_contains("RightTab")
                    .expect("render must not raise"),
                "the right tab group's strip must render"
            );
            assert!(
                app.screen_contains("LEFTCONTENT")
                    .expect("render must not raise"),
                "the left tab group's selected content must render"
            );
            assert!(
                app.screen_contains("RIGHTCONTENT")
                    .expect("render must not raise"),
                "the right tab group's selected content must render"
            );

            let left_bounds = app
                .driver
                .find_bounds("LeftTab")
                .expect("left strip must be on screen");
            let right_bounds = app
                .driver
                .find_bounds("RightTab")
                .expect("right strip must be on screen");
            assert!(
                left_bounds.x < right_bounds.x,
                "the two tab groups must render side by side, left before right: \
                 left={left_bounds:?} right={right_bounds:?}"
            );
        });
    }

    /// A `tabs` node's per-tab `"is_dirty"` and strip-level
    /// `"right_segments"` reach the painted `TabBar` the same way they
    /// already do for the standalone `tab_bar` leaf: a dirty tab's close
    /// glyph becomes the unsaved-changes dot, and a right segment's own
    /// text paints in the strip even though it carries no tab content of
    /// its own.
    #[test]
    fn tabs_node_renders_a_dirty_marker_and_right_segments_supplied_from_python() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'tabs': {
        'id': 'tabs:main',
        'selected': 0,
        'right_segments': [
            {'text': 'SEGTXT', 'width_cells': 6, 'id': None, 'is_active': False},
        ],
        'tabs': [
            {
                'id': 'tab:a', 'title': 'Alpha', 'is_dirty': True,
                'content': {'id': 'text:a', 'text_display': {
                    'id': 'text:a',
                    'lines': [{'spans': [{'text': 'AlphaBody', 'fg': None, 'bg': None}]}],
                }},
            },
            {
                'id': 'tab:b', 'title': 'Beta',
                'content': {'id': 'text:b', 'text_display': {
                    'id': 'text:b',
                    'lines': [{'spans': [{'text': 'BetaBody', 'fg': None, 'bg': None}]}],
                }},
            },
        ],
    }}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, None, Some(render), false, None, None)
                .expect("valid dimensions");

            assert!(
                app.screen_contains("Alpha").expect("render must not raise"),
                "the dirty tab's title must still render"
            );
            assert!(
                app.screen_contains("●").expect("render must not raise"),
                "a dirty tab's close glyph must be the unsaved-changes dot, not '×'"
            );
            assert!(
                app.screen_contains("SEGTXT")
                    .expect("render must not raise"),
                "the strip-level right segment's own text must be painted"
            );
        });
    }

    /// `MouseDown`'s own `widget` field arrives `None` on the wire; once a
    /// frame has painted a `button` leaf, dispatching a `MouseDown` at that
    /// button's painted position hit-tests to the button and is replaced
    /// outright by the semantic `UiEvent::ButtonActivated` naming it, so the
    /// handler sees the click-to-focus `FocusChanged` and that activation --
    /// no raw `MouseDown` falls through. Located via `find_bounds`, never a
    /// hardcoded coordinate.
    #[test]
    fn mouse_down_over_a_painted_button_resolves_to_a_semantic_button_activated() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'button': {'id': 'btn:ok', 'label': 'OK'}}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("OK").expect("render must not raise"),
                "the button's label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("OK")
                .expect("button label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "the click must emit a FocusChanged (nothing was focused yet) and the \
                 semantic ButtonActivated that replaces the MouseDown"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let focused: String = focus_dict
                .get_item("FocusChanged")
                .expect("dict lookup")
                .expect("the click must focus the button before the click event itself")
                .extract()
                .expect("FocusChanged must carry the newly focused widget's id as a string");
            assert_eq!(focused, "btn:ok", "the clicked button must receive focus");
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            assert_eq!(
                button_activated_widget(&event_dict),
                "btn:ok",
                "the semantic ButtonActivated must name the clicked button"
            );
            assert!(
                !event_dict.contains("MouseDown").expect("dict lookup"),
                "the activation replaces the raw MouseDown rather than following it"
            );
        });
    }

    /// A `MouseDown` on a painted `button` leaf focuses it (see
    /// `mouse_down_over_a_painted_button_resolves_to_a_semantic_button_activated`
    /// above), and the TUI host's generic focus-ring convention repaints a
    /// border around that leaf's own cell on every frame after. When the
    /// leaf's cell is taller than its one row of label (this app's bare
    /// `{'button': ...}` root fills the whole 40x10 viewport, far taller
    /// than one row), the label must still be on screen next render, not
    /// silently replaced by the ring's own top/bottom border glyphs.
    #[test]
    fn clicking_a_painted_button_leaves_its_label_on_screen_next_render() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'button': {'id': 'btn:ok', 'label': 'OK'}}

def handle(event):
    pass
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            let bounds = app
                .driver
                .find_bounds("OK")
                .expect("button label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            assert!(
                app.screen_contains("OK").expect("render must not raise"),
                "the button's label must still be on screen after the click that focused it"
            );
        });
    }

    /// A `MouseMoved` landing on a painted button's bounds dispatches a
    /// hit-tested `MouseEntered` ahead of the raw move itself, each key
    /// the handler sees carrying the button's own id and `widget_body`
    /// `hit` -- the real hover signal a Python-side toolbar/tree/details
    /// hover tooltip needs instead of re-deriving hit-testing from the raw
    /// position. A later move off the button dispatches the matching
    /// `MouseLeft` the same way.
    #[test]
    fn mouse_moved_over_a_painted_button_dispatches_mouse_entered_then_mouse_left() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'button': {'id': 'btn:ok', 'label': 'OK'}}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("OK").expect("render must not raise"),
                "the button's label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("OK")
                .expect("button label must be on screen");
            let inside = Point::new(bounds.x + 0.5, bounds.y + 0.5);
            let outside = Point::new(1_000.0, 1_000.0);

            let dispatch_move = |app: &mut QuiApp, position: Point| {
                let mv = UiEvent::MouseMoved {
                    position,
                    buttons: quadraui::ButtonMask::default(),
                };
                let mv_any = pythonize::pythonize(py, &mv).expect("UiEvent must pythonize");
                let mv_dict = mv_any
                    .cast::<PyDict>()
                    .expect("MouseMoved must pythonize to a dict");
                app.push_event(mv_dict).expect("valid event shape");
                app.step().expect("no handler/render error");
            };

            dispatch_move(&mut app, inside);

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received.len(),
                2,
                "entering the button must dispatch MouseEntered ahead of the raw MouseMoved"
            );
            let entered_dict = received
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let entered_widget: String = entered_dict
                .get_item("MouseEntered")
                .expect("dict lookup")
                .expect("payload must carry a MouseEntered key")
                .cast_into::<PyDict>()
                .expect("MouseEntered payload must be a dict")
                .get_item("widget")
                .expect("dict lookup")
                .expect("widget key must be present")
                .extract()
                .expect("widget must be a string");
            assert_eq!(entered_widget, "btn:ok");
            let entered_hit_kind: String = entered_dict
                .get_item("hit")
                .expect("dict lookup")
                .expect("hit key must be attached alongside the MouseEntered key")
                .cast_into::<PyDict>()
                .expect("hit must be a dict")
                .get_item("kind")
                .expect("dict lookup")
                .expect("kind key must be present")
                .extract()
                .expect("kind must be a string");
            assert_eq!(entered_hit_kind, "widget_body");
            assert!(
                received
                    .get_item(1)
                    .expect("second item")
                    .cast_into::<PyDict>()
                    .expect("event payload must be a dict")
                    .contains("MouseMoved")
                    .expect("dict lookup"),
                "the raw move must still follow the synthesized MouseEntered"
            );

            let before_leave = received.len();

            dispatch_move(&mut app, outside);

            assert_eq!(
                received.len(),
                before_leave + 2,
                "leaving the button must dispatch MouseLeft ahead of the raw MouseMoved"
            );
            let left_dict = received
                .get_item(before_leave)
                .expect("first new item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let left_widget: String = left_dict
                .get_item("MouseLeft")
                .expect("dict lookup")
                .expect("payload must carry a MouseLeft key")
                .cast_into::<PyDict>()
                .expect("MouseLeft payload must be a dict")
                .get_item("widget")
                .expect("dict lookup")
                .expect("widget key must be present")
                .extract()
                .expect("widget must be a string");
            assert_eq!(left_widget, "btn:ok");
        });
    }

    /// A primitive nested inside a `Split` pane -- not the `Split` itself --
    /// must claim a click landing on it: `PaintedHit::Split` covers its
    /// whole pane with no "miss" case, so it is pushed into the hit map
    /// *before* its children are painted, letting the child's own
    /// `PaintedHit` (pushed after, so checked first in reverse paint order)
    /// win. Without that ordering the handler below would see a raw
    /// `MouseDown` carrying the split's own id and a `split_first_pane`
    /// `hit.kind` instead of the button's own `ButtonActivated`.
    #[test]
    fn mouse_down_over_a_button_nested_in_a_split_pane_resolves_to_the_button_not_the_pane() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'split': {
        'id': 'main-split',
        'orientation': 'horizontal',
        'ratio': 0.5,
        'first': {'id': 'btn:left', 'button': {'id': 'btn:left', 'label': 'OK'}},
        'second': {'id': 'text:right', 'text_display': {
            'id': 'text:right',
            'lines': [{'spans': [{'text': 'RIGHT', 'fg': None, 'bg': None}]}],
        }},
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("OK").expect("render must not raise"),
                "the nested button's label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("OK")
                .expect("button label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "the click must emit a FocusChanged (nothing was focused yet) and the \
                 semantic ButtonActivated that replaces the MouseDown"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let focused: String = focus_dict
                .get_item("FocusChanged")
                .expect("dict lookup")
                .expect("the click must focus the button before the click event itself")
                .extract()
                .expect("FocusChanged must carry the newly focused widget's id as a string");
            assert_eq!(focused, "btn:left", "the clicked button must receive focus");
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            assert_eq!(
                button_activated_widget(&event_dict),
                "btn:left",
                "the nested button's own id must win over the split's generic pane hit"
            );
            assert!(
                !event_dict.contains("MouseDown").expect("dict lookup"),
                "the click must not fall through as a raw MouseDown on the split pane"
            );
        });
    }

    /// A `tabs` leaf nested in a `Split`'s `second` pane paints its strip at
    /// a non-zero origin, exercising the strip's own widget-local
    /// translation the way the tree test above exercises the tree's.
    /// A `MouseDown` landing on a non-first tab must be replaced by the
    /// semantic `UiEvent::TabBar(TabActivated)` it stands for, carrying that
    /// tab's own index.
    #[test]
    fn mouse_down_over_a_tab_nested_in_a_split_pane_emits_a_semantic_tab_activated_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'split': {
        'id': 'main-split',
        'orientation': 'horizontal',
        'ratio': 0.3,
        'first': {'id': 'text:left', 'text_display': {
            'id': 'text:left',
            'lines': [{'spans': [{'text': 'LEFT', 'fg': None, 'bg': None}]}],
        }},
        'second': {'tabs': {
            'id': 'tabs:main',
            'selected': 0,
            'tabs': [
                {'id': 'tab:a', 'title': 'AlphaTab', 'content': {
                    'id': 'text:a', 'text_display': {
                        'id': 'text:a',
                        'lines': [{'spans': [{'text': 'ALPHACONTENT', 'fg': None, 'bg': None}]}],
                    },
                }},
                {'id': 'tab:b', 'title': 'BetaTab', 'content': {
                    'id': 'text:b', 'text_display': {
                        'id': 'text:b',
                        'lines': [{'spans': [{'text': 'BETACONTENT', 'fg': None, 'bg': None}]}],
                    },
                }},
            ],
        }},
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("BetaTab")
                    .expect("render must not raise"),
                "the second tab's strip label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("BetaTab")
                .expect("second tab's label must be on screen");
            assert!(
                bounds.x > 0.0,
                "the tab strip must be offset from the screen origin (nested in a split's \
                 second pane): bounds={bounds:?}"
            );

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "the click must emit both a FocusChanged (nothing was focused yet) and the \
                 semantic TabBar event"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let focused: String = focus_dict
                .get_item("FocusChanged")
                .expect("dict lookup")
                .expect("the click must focus the tab bar before the click event itself")
                .extract()
                .expect("FocusChanged must carry the newly focused widget's id as a string");
            assert_eq!(
                focused, "tabs:main",
                "the clicked tab bar must receive focus"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let tab_bar_payload = event_dict
                .get_item("TabBar")
                .expect("dict lookup")
                .expect("a tab click must dispatch a TabBar key, not a raw MouseDown")
                .cast_into::<PyTuple>()
                .expect("TabBar must pythonize to a (id, event) tuple");
            assert_eq!(tab_bar_payload.len(), 2, "TabBar must carry (id, event)");
            let widget: String = tab_bar_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the tab bar's own id must be a string");
            assert_eq!(
                widget, "tabs:main",
                "the widget id must be the tab bar's own"
            );
            let inner = tab_bar_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner TabBarEvent must pythonize to a dict");
            let activated = inner
                .get_item("TabActivated")
                .expect("dict lookup")
                .expect("a tab click must carry a TabActivated key")
                .cast_into::<PyDict>()
                .expect("TabActivated payload must be a dict");
            let index: usize = activated
                .get_item("index")
                .expect("dict lookup")
                .expect("index key must be present")
                .extract()
                .expect("index must be an int");
            assert_eq!(
                index, 1,
                "the clicked tab's own index (the second tab) must be reported, not tab 0's"
            );
        });
    }

    /// A standalone `toolbar` leaf: a click on its (enabled) `Action`
    /// button must be replaced by the semantic `UiEvent::Toolbar` it
    /// stands for — the clicked button's own id, and `is_active` flipped
    /// from its starting `False` to `True` — rather than staying a raw
    /// `MouseDown`.
    #[test]
    fn mouse_down_over_a_toolbar_button_emits_a_semantic_toolbar_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'id': 'toolbar:main', 'toolbar': {
        'id': 'toolbar:main',
        'buttons': [
            {'Action': {
                'id': 'filter', 'label': 'Filter', 'icon': None,
                'key_hint': None, 'enabled': True, 'is_active': False,
                'tooltip': '',
            }},
        ],
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 5, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Filter")
                    .expect("render must not raise"),
                "the toolbar's button label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("Filter")
                .expect("the button's label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "a click on the toolbar focuses the bar, then reports the toolbar event"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            assert!(
                focus_dict
                    .get_item("FocusChanged")
                    .expect("dict lookup")
                    .is_some(),
                "the click's first event is the bar taking focus"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let toolbar_payload = event_dict
                .get_item("Toolbar")
                .expect("dict lookup")
                .expect("a toolbar click must dispatch a Toolbar key, not a raw MouseDown")
                .cast_into::<PyTuple>()
                .expect("Toolbar must pythonize to a (id, event) tuple");
            assert_eq!(toolbar_payload.len(), 2, "Toolbar must carry (id, event)");
            let bar_id: String = toolbar_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the toolbar's own id must be a string");
            assert_eq!(
                bar_id, "toolbar:main",
                "the widget id must be the toolbar's own"
            );
            let inner = toolbar_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner ToolbarEvent must pythonize to a dict");
            let clicked = inner
                .get_item("ButtonClicked")
                .expect("dict lookup")
                .expect("a button click must carry a ButtonClicked key")
                .cast_into::<PyDict>()
                .expect("ButtonClicked payload must be a dict");
            let button_id: String = clicked
                .get_item("id")
                .expect("dict lookup")
                .expect("id key must be present")
                .extract()
                .expect("id must be a string");
            assert_eq!(
                button_id, "filter",
                "the clicked button's own id must be reported"
            );
            let is_active: bool = clicked
                .get_item("is_active")
                .expect("dict lookup")
                .expect("is_active key must be present")
                .extract()
                .expect("is_active must be a bool");
            assert!(
                is_active,
                "the pre-click is_active (False) must be reported flipped (True)"
            );
        });
    }

    /// A toolbar `Group` with `exclusive: True` (a view-mode segmented
    /// control): a click on its third child must be replaced by the
    /// semantic `UiEvent::Toolbar(.., ToolbarEvent::GroupSelected)` it
    /// stands for, carrying the group's own id and the clicked child's
    /// id — not a plain `ButtonClicked`, since the group is exclusive.
    #[test]
    fn mouse_down_over_an_exclusive_toolbar_group_child_emits_group_selected() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'id': 'toolbar:main', 'toolbar': {
        'id': 'toolbar:main',
        'buttons': [
            {'Group': {
                'id': 'view_switch',
                'exclusive': True,
                'items': [
                    {'Action': {
                        'id': 'icons', 'label': 'Icons', 'icon': None,
                        'key_hint': None, 'enabled': True, 'is_active': True,
                        'tooltip': '',
                    }},
                    {'Action': {
                        'id': 'list', 'label': 'List', 'icon': None,
                        'key_hint': None, 'enabled': True, 'is_active': False,
                        'tooltip': '',
                    }},
                    {'Action': {
                        'id': 'columns', 'label': 'Columns', 'icon': None,
                        'key_hint': None, 'enabled': True, 'is_active': False,
                        'tooltip': '',
                    }},
                ],
            }},
        ],
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 5, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Columns")
                    .expect("render must not raise"),
                "the third segment's label must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("Columns")
                .expect("the third segment's label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "a click on the toolbar focuses the bar, then reports the toolbar event"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            assert!(
                focus_dict
                    .get_item("FocusChanged")
                    .expect("dict lookup")
                    .is_some(),
                "the click's first event is the bar taking focus"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let toolbar_payload = event_dict
                .get_item("Toolbar")
                .expect("dict lookup")
                .expect("a group click must dispatch a Toolbar key, not a raw MouseDown")
                .cast_into::<PyTuple>()
                .expect("Toolbar must pythonize to a (id, event) tuple");
            let inner = toolbar_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner ToolbarEvent must pythonize to a dict");
            let selected = inner
                .get_item("GroupSelected")
                .expect("dict lookup")
                .expect(
                    "an exclusive group's child click must carry a GroupSelected key, \
                         not ButtonClicked",
                )
                .cast_into::<PyDict>()
                .expect("GroupSelected payload must be a dict");
            let group_id: String = selected
                .get_item("group")
                .expect("dict lookup")
                .expect("group key must be present")
                .extract()
                .expect("group must be a string");
            assert_eq!(
                group_id, "view_switch",
                "the owning group's own id must be reported"
            );
            let child_id: String = selected
                .get_item("id")
                .expect("dict lookup")
                .expect("id key must be present")
                .extract()
                .expect("id must be a string");
            assert_eq!(
                child_id, "columns",
                "the clicked child's own id must be reported"
            );
        });
    }

    /// A standalone `toolbar` leaf with `'overflow': 'Wrap'` and two buttons
    /// too wide to share one row: the second button must flow onto the
    /// bar's second line (a greater `y`) instead of clipping off-screen —
    /// proving the dict/object `"overflow"` key set by a Python render
    /// callback actually reaches the toolbar's painted layout, not just
    /// the Clip-only default.
    #[test]
    fn toolbar_wrap_overflow_flows_the_second_button_onto_a_new_row() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'id': 'toolbar:main', 'toolbar': {
        'id': 'toolbar:main',
        'overflow': 'Wrap',
        'buttons': [
            {'Action': {
                'id': 'alpha', 'label': 'Alpha', 'icon': None,
                'key_hint': None, 'enabled': True, 'is_active': False,
                'tooltip': '',
            }},
            {'Action': {
                'id': 'beta', 'label': 'Beta', 'icon': None,
                'key_hint': None, 'enabled': True, 'is_active': False,
                'tooltip': '',
            }},
        ],
    }}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();

            // `[ Alpha ]` is 9 cells, `[ Beta ]` is 8 -- 10 cells of width
            // fits exactly one, so Clip would drop `Beta` entirely while
            // Wrap must place it on row 2.
            let mut app = QuiApp::new(10, 5, None, Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Alpha").expect("render must not raise"),
                "the first button must stay on row 1"
            );
            assert!(
                app.screen_contains("Beta").expect("render must not raise"),
                "Wrap must still paint the second button somewhere on screen"
            );
            let alpha_bounds = app
                .driver
                .find_bounds("Alpha")
                .expect("Alpha must be on screen");
            let beta_bounds = app
                .driver
                .find_bounds("Beta")
                .expect("Beta must be on screen");
            assert_eq!(alpha_bounds.y, 0.0, "the first button stays on row 1");
            assert!(
                beta_bounds.y > alpha_bounds.y,
                "Wrap must flow the second button onto a later row (y={}), not clip it off \
                 row 1 (y={})",
                beta_bounds.y,
                alpha_bounds.y
            );
        });
    }

    /// A standalone `toolbar` leaf with `'overflow': 'Menu'` and an
    /// `'overflow_priorities'` entry giving the *leading* button the lower
    /// priority: that button (not the trailing one `ToolbarOverflow::Menu`'s
    /// own tie-break would otherwise drop) must be the one replaced by the
    /// trailing `»` affordance -- proving the dict/object
    /// `"overflow_priorities"` list actually reaches
    /// `quadraui::ToolbarOverflowPriorities`, not just `"overflow"` alone.
    #[test]
    fn toolbar_menu_overflow_priorities_override_the_default_drop_order() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
def render():
    return {'id': 'toolbar:main', 'toolbar': {
        'id': 'toolbar:main',
        'overflow': 'Menu',
        'overflow_priorities': [{'id': 'keep', 'priority': -1}],
        'buttons': [
            {'Action': {
                'id': 'keep', 'label': 'Keep', 'icon': None,
                'key_hint': None, 'enabled': True, 'is_active': False,
                'tooltip': '',
            }},
            {'Action': {
                'id': 'drop', 'label': 'Drop', 'icon': None,
                'key_hint': None, 'enabled': True, 'is_active': False,
                'tooltip': '',
            }},
        ],
    }}
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();

            // `[ Keep ]` and `[ Drop ]` are both 8 cells; the trailing `[ » ]`
            // affordance is 5. A 14-wide bar has room for the affordance
            // plus exactly one of the two buttons (14 - 5 = 9 >= 8). With no
            // priority override `ToolbarOverflow::Menu`'s own tie-break
            // drops the trailing-most button ("Drop") first; registering
            // "keep" at priority -1 (lower than "drop"'s default 0) must
            // flip that, dropping "Keep" instead.
            let mut app = QuiApp::new(14, 3, None, Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Drop").expect("render must not raise"),
                "the lower-priority \"keep\" button must be dropped, leaving \"Drop\" painted"
            );
            assert!(
                !app.screen_contains("Keep").expect("render must not raise"),
                "overflow_priorities must override the default trailing-drops-first order"
            );
            assert!(
                app.screen_contains("\u{bb}")
                    .expect("render must not raise"),
                "a dropped item must leave the trailing \u{bb} affordance painted"
            );
        });
    }

    /// A branch row's chevron is a distinct hit region from the row body
    /// (`TreeViewLayout::hit_test` carves `[area.x, area.x + chevron_w)` off
    /// as `TreeViewHit::Chevron`, `chevron_w` wide, before the row text
    /// starts). A click there must be replaced by the semantic
    /// `UiEvent::Tree(RowToggleExpand)`, not the row's own `RowClicked`.
    #[test]
    fn mouse_down_over_a_tree_chevron_emits_a_semantic_row_toggle_expand_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'tree': {
        'id': 'tree:main',
        'rows': [
            {
                'path': [0], 'indent': 0, 'icon': None,
                'text': {'spans': [{'text': 'AlphaRow', 'fg': None, 'bg': None}]},
                'badge': None, 'is_expanded': True,
            },
            {
                'path': [1], 'indent': 0, 'icon': None,
                'text': {'spans': [{'text': 'BetaRow', 'fg': None, 'bg': None}]},
                'badge': None, 'is_expanded': None,
            },
        ],
        'selection_mode': 'Single', 'selected_path': [0],
        'scroll_offset': 0, 'has_focus': True,
        'style': {
            'indent': 2, 'show_chevrons': True,
            'chevron_expanded': '▾', 'chevron_collapsed': '▸',
            'row_height': 22,
        },
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("AlphaRow")
                    .expect("render must not raise"),
                "the first (branch) row must be painted"
            );
            // The row's own label starts two cells past the chevron glyph +
            // gap (`TreeView`'s paint leaves `col == 2` once the chevron block is
            // painted), so a click 1.5 cells to the left of the label lands
            // inside the chevron's own hit region without assuming the
            // tree's `area.x` is any particular value.
            let bounds = app
                .driver
                .find_bounds("AlphaRow")
                .expect("first row's label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x - 1.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "the click must emit both a FocusChanged (nothing was focused yet) and the \
                 semantic Tree event"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let focused: String = focus_dict
                .get_item("FocusChanged")
                .expect("dict lookup")
                .expect("the click must focus the tree before the click event itself")
                .extract()
                .expect("FocusChanged must carry the newly focused widget's id as a string");
            assert_eq!(focused, "tree:main", "the clicked tree must receive focus");
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let tree_payload = event_dict
                .get_item("Tree")
                .expect("dict lookup")
                .expect("a chevron click must dispatch a Tree key, not a raw MouseDown")
                .cast_into::<PyTuple>()
                .expect("Tree must pythonize to a (id, event) tuple");
            assert_eq!(tree_payload.len(), 2, "Tree must carry (id, event)");
            let widget: String = tree_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the tree's own id must be a string");
            assert_eq!(widget, "tree:main", "the widget id must be the tree's own");
            let inner = tree_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner TreeEvent must pythonize to a dict");
            let toggle = inner
                .get_item("RowToggleExpand")
                .expect("dict lookup")
                .expect("a chevron click must carry a RowToggleExpand key, not RowClicked")
                .cast_into::<PyDict>()
                .expect("RowToggleExpand payload must be a dict");
            let path: Vec<u16> = toggle
                .get_item("path")
                .expect("dict lookup")
                .expect("path key must be present")
                .extract()
                .expect("path must be a list of ints");
            assert_eq!(
                path,
                vec![0],
                "the toggled row's own path (the first, branch row) must be reported"
            );
        });
    }

    /// A key pressed while the focused tree's row is mid-rename
    /// (`TreeRow::edit` is `Some`) is replaced by the semantic
    /// `UiEvent::Tree(RowRenameChanged/Committed/Cancelled)` it stands for,
    /// not the tree's raw `KeyPressed` — so a Python handler can write the
    /// reported `text`/`cursor`/`selection_anchor` straight back onto the
    /// row's `edit` without reimplementing cursor math itself.
    #[test]
    fn key_pressed_during_a_tree_row_rename_emits_semantic_rename_events() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'tree': {
        'id': 'tree:main',
        'rows': [{
            'path': [0], 'indent': 0, 'icon': None,
            'text': {'spans': [{'text': 'file.txt', 'fg': None, 'bg': None}]},
            'badge': None, 'is_expanded': None,
            'edit': {'text': 'fi', 'cursor': 2, 'selection_anchor': None, 'placeholder': None},
        }],
        'selection_mode': 'Single', 'selected_path': [0],
        'style': {
            'indent': 2, 'show_chevrons': True,
            'chevron_expanded': 'v', 'chevron_collapsed': '>',
        },
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            let screen = app.screen().expect("render must not raise");
            assert!(
                screen.contains("fi"),
                "the in-progress rename text must be painted"
            );

            fn extract_received<'py>(locals: &Bound<'py, PyDict>) -> Bound<'py, PyList> {
                locals
                    .get_item("received")
                    .expect("dict lookup")
                    .expect("received must be defined")
                    .cast_into::<PyList>()
                    .expect("received must be a list")
            }

            fn tree_event<'py>(event_dict: &Bound<'py, PyDict>) -> (String, Bound<'py, PyDict>) {
                let payload = event_dict
                    .get_item("Tree")
                    .expect("dict lookup")
                    .expect("a rename key must dispatch a Tree event")
                    .cast_into::<PyTuple>()
                    .expect("Tree must pythonize to a (id, event) tuple");
                let widget: String = payload
                    .get_item(0)
                    .expect("first element")
                    .extract()
                    .expect("the tree's own id must be a string");
                let inner = payload
                    .get_item(1)
                    .expect("second element")
                    .cast_into::<PyDict>()
                    .expect("the inner TreeEvent must pythonize to a dict");
                (widget, inner)
            }

            // Tab focuses the tree (its only tab stop).
            app.driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            assert_eq!(
                extract_received(&locals).len(),
                1,
                "Tab must emit exactly one event"
            );

            // Typing 'x' at cursor 2 of \"fi\" must insert it there, not
            // reimplement the insert in Python -- the reported `text` is
            // already \"fix\" with `cursor` advanced to 3.
            app.driver.dispatch(UiEvent::KeyPressed {
                key: Key::Char('x'),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            let received_list = extract_received(&locals);
            assert_eq!(
                received_list.len(),
                2,
                "the rename keystroke must emit one more event"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let (widget, inner) = tree_event(&event_dict);
            assert_eq!(widget, "tree:main");
            let changed = inner
                .get_item("RowRenameChanged")
                .expect("dict lookup")
                .expect("a rename keystroke must carry RowRenameChanged, not raw KeyPressed")
                .cast_into::<PyDict>()
                .expect("RowRenameChanged payload must be a dict");
            let text: String = changed
                .get_item("text")
                .expect("dict lookup")
                .expect("text key must be present")
                .extract()
                .expect("text must be a string");
            assert_eq!(
                text, "fix",
                "the typed char must land at the cursor, not corrupt the text"
            );
            let cursor: usize = changed
                .get_item("cursor")
                .expect("dict lookup")
                .expect("cursor key must be present")
                .extract()
                .expect("cursor must be an int");
            assert_eq!(cursor, 3, "the cursor must advance past the inserted char");

            // Enter commits the rename with the (unchanged by this event)
            // current text.
            app.driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            let received_list = extract_received(&locals);
            assert_eq!(received_list.len(), 3, "Enter must emit one more event");
            let event_dict = received_list
                .get_item(2)
                .expect("third item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let (_, inner) = tree_event(&event_dict);
            let committed = inner
                .get_item("RowRenameCommitted")
                .expect("dict lookup")
                .expect("Enter during a rename must carry RowRenameCommitted")
                .cast_into::<PyDict>()
                .expect("RowRenameCommitted payload must be a dict");
            let text: String = committed
                .get_item("text")
                .expect("dict lookup")
                .expect("text key must be present")
                .extract()
                .expect("text must be a string");
            assert_eq!(
                text, "fi",
                "Enter commits the text the row's edit state still holds"
            );
        });
    }

    /// Double-clicking a tree row must be replaced by the semantic
    /// `UiEvent::Tree(RowDoubleClicked)` it stands for -- the
    /// semantic-substitution block in `PyAppLogic::handle` runs for
    /// `UiEvent::DoubleClick` the same way it runs for `MouseDown`. The tree
    /// is also a tab stop and nothing is focused yet, so click-to-focus fires
    /// a `FocusChanged` ahead of it, exactly as it would for a `MouseDown`
    /// landing in the same spot.
    #[test]
    fn double_click_over_a_tree_row_emits_a_semantic_row_double_clicked_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'tree': {
        'id': 'tree:main',
        'rows': [
            {
                'path': [0], 'indent': 0, 'icon': None,
                'text': {'spans': [{'text': 'AlphaRow', 'fg': None, 'bg': None}]},
                'badge': None, 'is_expanded': None,
            },
            {
                'path': [1], 'indent': 0, 'icon': None,
                'text': {'spans': [{'text': 'BetaRow', 'fg': None, 'bg': None}]},
                'badge': None, 'is_expanded': None,
            },
        ],
        'selection_mode': 'Single', 'selected_path': [0],
        'scroll_offset': 0, 'has_focus': True,
        'style': {
            'indent': 2, 'show_chevrons': True,
            'chevron_expanded': '▾', 'chevron_collapsed': '▸',
            'row_height': 22,
        },
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("BetaRow")
                    .expect("render must not raise"),
                "the second row must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("BetaRow")
                .expect("second row's label must be on screen");

            let click = UiEvent::DoubleClick {
                widget: None,
                button: quadraui::MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("DoubleClick must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "click-to-focus must fire a FocusChanged ahead of the double-click"
            );
            let focus_dict = received_list
                .get_item(0)
                .expect("first item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let focused: String = focus_dict
                .get_item("FocusChanged")
                .expect("dict lookup")
                .expect("the first event must be a FocusChanged")
                .extract()
                .expect("FocusChanged must carry the tree's own id");
            assert_eq!(
                focused, "tree:main",
                "the double-clicked tree must be focused"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let tree_payload = event_dict
                .get_item("Tree")
                .expect("dict lookup")
                .expect("a row double-click must dispatch a Tree key, not a raw DoubleClick")
                .cast_into::<PyTuple>()
                .expect("Tree must pythonize to a (id, event) tuple");
            assert_eq!(tree_payload.len(), 2, "Tree must carry (id, event)");
            let widget: String = tree_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the tree's own id must be a string");
            assert_eq!(widget, "tree:main", "the widget id must be the tree's own");
            let inner = tree_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner TreeEvent must pythonize to a dict");
            let double_clicked = inner
                .get_item("RowDoubleClicked")
                .expect("dict lookup")
                .expect("a double-click must carry a RowDoubleClicked key, not RowClicked")
                .cast_into::<PyDict>()
                .expect("RowDoubleClicked payload must be a dict");
            let path: Vec<u16> = double_clicked
                .get_item("path")
                .expect("dict lookup")
                .expect("path key must be present")
                .extract()
                .expect("path must be a list of ints");
            assert_eq!(
                path,
                vec![1],
                "the double-clicked row's own path (the second row) must be reported"
            );
        });
    }

    /// Double-clicking a list item must emit the distinct
    /// `ListViewEvent::ItemDoubleClicked`, not `SelectionChanged` -- the
    /// "open" event an app should listen for instead of treating every
    /// single click as an open.
    #[test]
    fn double_click_over_a_list_item_emits_a_semantic_item_double_clicked_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'list': {
        'id': 'list:main',
        'items': [
            {'text': {'spans': [{'text': 'Alpha', 'fg': None, 'bg': None}]}},
            {'text': {'spans': [{'text': 'Beta', 'fg': None, 'bg': None}]}},
        ],
        'selected_idx': 0,
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Beta").expect("render must not raise"),
                "the second item must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("Beta")
                .expect("second item's label must be on screen");

            let click = UiEvent::DoubleClick {
                widget: None,
                button: quadraui::MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("DoubleClick must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "click-to-focus must fire a FocusChanged ahead of the double-click"
            );
            let event_dict = received_list
                .get_item(1)
                .expect("second item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let list_payload = event_dict
                .get_item("List")
                .expect("dict lookup")
                .expect("a double-click must dispatch a List key, not a raw DoubleClick")
                .cast_into::<PyTuple>()
                .expect("List must pythonize to a (id, event) tuple");
            let widget: String = list_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the list's own id must be a string");
            assert_eq!(widget, "list:main", "the widget id must be the list's own");
            let inner = list_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner ListViewEvent must pythonize to a dict");
            let double_clicked = inner
                .get_item("ItemDoubleClicked")
                .expect("dict lookup")
                .expect("a double-click must carry an ItemDoubleClicked key, not SelectionChanged")
                .cast_into::<PyDict>()
                .expect("ItemDoubleClicked payload must be a dict");
            let idx: usize = double_clicked
                .get_item("idx")
                .expect("dict lookup")
                .expect("idx key must be present")
                .extract()
                .expect("idx must be an int");
            assert_eq!(
                idx, 1,
                "the double-clicked item's own index must be reported"
            );
        });
    }

    /// Enter on a focused list item must emit the semantic
    /// `ListViewEvent::ItemActivated` -- the keyboard equivalent of
    /// [`double_click_over_a_list_item_emits_a_semantic_item_double_clicked_event`]'s
    /// mouse gesture, so a Python app wired to `ItemActivated` for "open"
    /// also works from the keyboard, not just a mouse or a screen reader's
    /// default action.
    #[test]
    fn enter_on_a_focused_list_item_emits_a_semantic_item_activated_event() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'list': {
        'id': 'list:main',
        'items': [
            {'text': {'spans': [{'text': 'Alpha', 'fg': None, 'bg': None}]}},
            {'text': {'spans': [{'text': 'Beta', 'fg': None, 'bg': None}]}},
        ],
        'selected_idx': 0,
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Alpha").expect("render must not raise"),
                "the first item must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("Alpha")
                .expect("first item's label must be on screen");

            // `render()` is a static Python function that always reports
            // `selected_idx: 0` — a click on "Alpha" (already row 0) only
            // needs to focus the list (click-to-focus), the same
            // click-then-key sequence
            // `test_down_arrow_on_a_focused_table_selects_the_next_row`
            // relies on for `DataTable`.
            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            app.driver.dispatch(UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
                repeat: false,
            });

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            let event_dict = received_list
                .get_item(received_list.len() - 1)
                .expect("last item")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let list_payload = event_dict
                .get_item("List")
                .expect("dict lookup")
                .expect("Enter on a focused list must dispatch a List key, not a raw KeyPressed")
                .cast_into::<PyTuple>()
                .expect("List must pythonize to a (id, event) tuple");
            let widget: String = list_payload
                .get_item(0)
                .expect("first element")
                .extract()
                .expect("the list's own id must be a string");
            assert_eq!(widget, "list:main", "the widget id must be the list's own");
            let inner = list_payload
                .get_item(1)
                .expect("second element")
                .cast_into::<PyDict>()
                .expect("the inner ListViewEvent must pythonize to a dict");
            let activated = inner
                .get_item("ItemActivated")
                .expect("dict lookup")
                .expect("Enter on a focused list with a selection must carry an ItemActivated key")
                .cast_into::<PyDict>()
                .expect("ItemActivated payload must be a dict");
            let idx: usize = activated
                .get_item("idx")
                .expect("dict lookup")
                .expect("idx key must be present")
                .extract()
                .expect("idx must be an int");
            assert_eq!(idx, 0, "the activated item's own index must be reported");
        });
    }

    /// A Ctrl-click on a list item is a multi-select gesture: the shared
    /// selection core turns it into `ListViewEvent::SelectionSet` with the
    /// clicked item added to the selection, so Python receives the
    /// selection rather than a raw `MouseDown` to work it out from.
    /// Click-to-focus still runs ahead of it, the same as a plain click.
    #[test]
    fn ctrl_click_over_a_list_item_reports_the_grown_selection() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []

def render():
    return {'list': {
        'id': 'list:main',
        'items': [
            {'text': {'spans': [{'text': label, 'fg': None, 'bg': None}]}}
            for label in ['Alpha', 'Beta']
        ],
        'selected_idx': 0,
    }}

def handle(event):
    received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(40, 10, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("Beta").expect("render must not raise"),
                "the second item must be painted"
            );
            let bounds = app
                .driver
                .find_bounds("Beta")
                .expect("second item's label must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bounds.x + 0.5, bounds.y + 0.5),
                modifiers: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            let click_dict = click_any
                .cast::<PyDict>()
                .expect("MouseDown must pythonize to a dict");
            app.push_event(click_dict).expect("valid event shape");
            app.step().expect("no handler/render error");

            let received = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined");
            let received_list = received.cast::<PyList>().expect("received must be a list");
            assert_eq!(
                received_list.len(),
                2,
                "the click must still emit a FocusChanged ahead of the List event"
            );

            let event = received_list.get_item(1).expect("second item");
            let list: (String, Py<PyAny>) = event
                .cast_into::<PyDict>()
                .expect("event payload must be a dict")
                .get_item("List")
                .expect("dict lookup")
                .unwrap_or_else(|| {
                    panic!("a Ctrl-click must report a List event, got {received_list:?}")
                })
                .extract()
                .expect("List payload must be (id, event)");
            assert_eq!(list.0, "list:main");
            let inner = list
                .1
                .bind(py)
                .cast::<PyDict>()
                .expect("ListViewEvent must be a dict")
                .clone();
            let indices: Vec<usize> = inner
                .get_item("SelectionSet")
                .expect("dict lookup")
                .unwrap_or_else(|| panic!("a Ctrl-click must report SelectionSet, got {inner:?}"))
                .get_item("indices")
                .expect("indices key must be present")
                .extract()
                .expect("indices must be a list of ints");
            assert_eq!(indices, vec![0, 1], "Ctrl adds Beta to the selected Alpha");
        });
    }

    /// Clicking a `"menu_bar"` leaf's top-level item reports the opened
    /// view as `UiEvent::AppMenu(bar, Changed(view))`, which the app
    /// echoes onto its descriptor so the dropdown paints; a later click on
    /// one of its items reports the closed view and then exactly one
    /// `UiEvent::MenuActivated`, carrying the activated item's id.
    #[test]
    fn clicking_a_menu_bar_item_opens_its_dropdown_and_selecting_emits_menu_activated() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []
view = {}

def render():
    return {'menu_bar': dict({
        'id': 'bar:main',
        'items': [
            {'id': 'menu:file', 'label': '&File', 'disabled': False, 'submenu': [
                {'id': 'item:open', 'label': {'spans': [{'text': 'Open', 'fg': None, 'bg': None}]}},
                {'id': 'item:quit', 'label': {'spans': [{'text': 'Quit', 'fg': None, 'bg': None}]}},
            ]},
        ],
    }, **view)}

def handle(event):
    if 'AppMenu' in event:
        view.clear()
        view.update(event['AppMenu'][1]['Changed'])
    elif 'MenuActivated' in event:
        received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");
            assert!(
                app.screen_contains("File").expect("render must not raise"),
                "the menu bar's top-level item must be painted"
            );

            let bar_bounds = app
                .driver
                .find_bounds("File")
                .expect("the File label must be on screen");

            let open_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bar_bounds.x + 0.5, bar_bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let open_click_any =
                pythonize::pythonize(py, &open_click).expect("UiEvent must pythonize");
            app.push_event(
                open_click_any
                    .cast::<PyDict>()
                    .expect("MouseDown must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                0,
                "opening the dropdown activates nothing"
            );

            let item_bounds = app
                .driver
                .find_bounds("Open")
                .expect("the open dropdown must paint its 'Open' item");

            let select_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(item_bounds.x + 0.5, item_bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let select_click_any =
                pythonize::pythonize(py, &select_click).expect("UiEvent must pythonize");
            app.push_event(
                select_click_any
                    .cast::<PyDict>()
                    .expect("MouseDown must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            assert_eq!(
                received_list.len(),
                1,
                "selecting the item must dispatch exactly one event"
            );
            let activated = received_list
                .get_item(0)
                .expect("item must exist")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let activated_id: String = activated
                .get_item("MenuActivated")
                .expect("dict lookup")
                .expect("a MenuActivated event must be dispatched")
                .extract()
                .expect("MenuActivated carries the activated item's id as a string");
            assert_eq!(activated_id, "item:open");
        });
    }

    /// A `"context_menu"` overlay opens a painted popup at the given
    /// position; a click on one of its items closes it and dispatches
    /// `UiEvent::ContextMenuItemActivated` to the registered handler —
    /// the same round trip a native right-click context menu produces.
    #[test]
    fn open_context_menu_then_clicking_an_item_emits_context_menu_item_activated() {
        Python::attach(|py| {
            let (mut app, locals) = app_recording_events(py);

            let items_any = py
                .eval(
                    c"[
                        {'id': 'copy', 'label': {'spans': [{'text': 'Copy', 'fg': None, 'bg': None}]}},
                        {'id': 'paste', 'label': {'spans': [{'text': 'Paste', 'fg': None, 'bg': None}]}},
                    ]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let items = items_any.cast::<PyList>().expect("literal must be a list");

            app.open_context_menu(items, (2.0, 2.0))
                .expect("open_context_menu must open the popup");
            assert!(
                app.screen_contains("Copy").expect("render must not raise"),
                "the popup's first item must be painted"
            );

            let item_bounds = app
                .driver
                .find_bounds("Copy")
                .expect("the 'Copy' item must be on screen");

            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(item_bounds.x + 0.5, item_bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            app.push_event(
                click_any
                    .cast::<PyDict>()
                    .expect("MouseDown must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                1,
                "selecting a context menu item must dispatch exactly one event"
            );
            let activated = received_list
                .get_item(0)
                .expect("item must exist")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let activated_id: String = activated
                .get_item("ContextMenuItemActivated")
                .expect("dict lookup")
                .expect("a ContextMenuItemActivated event must be dispatched")
                .extract()
                .expect("ContextMenuItemActivated carries the activated item's id as a string");
            assert_eq!(activated_id, "copy");
        });
    }

    /// Builds the `(app, locals)` pair a `"context_menu"`/
    /// `"message_dialog"` overlay test drives: a fresh `QuiApp` with a
    /// Python handler that appends every event it receives into
    /// `locals["received"]`.
    fn app_recording_events(py: Python<'_>) -> (QuiApp, Bound<'_, PyDict>) {
        let locals = PyDict::new(py);
        py.run(
            c"received = []\ndef handle(event):\n    received.append(event)\n",
            Some(&locals),
            Some(&locals),
        )
        .expect("python source must execute");
        let handle: Py<PyAny> = locals
            .get_item("handle")
            .expect("dict lookup")
            .expect("handle must be defined")
            .unbind();
        let app =
            QuiApp::new(40, 20, Some(handle), None, false, None, None).expect("valid dimensions");
        (app, locals)
    }

    /// A `"message_dialog"` overlay opens a painted dialog; a click on one
    /// of its buttons closes it and dispatches
    /// `UiEvent::MessageDialogResolved` to the registered handler — the
    /// same round trip the `"context_menu"` test above exercises for a
    /// context menu.
    #[test]
    fn open_message_dialog_then_clicking_a_button_emits_message_dialog_resolved() {
        Python::attach(|py| {
            let (mut app, locals) = app_recording_events(py);

            let buttons_any = py
                .eval(
                    c"[
                        {'id': 'save', 'label': 'Save', 'is_default': True},
                        {'id': 'cancel', 'label': 'Cancel', 'is_cancel': True},
                    ]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");

            app.open_message_dialog(
                "Unsaved changes".to_string(),
                "Do you want to save?".to_string(),
                buttons,
                Some("warning".to_string()),
            )
            .expect("open_message_dialog must open the dialog");
            assert!(
                app.screen_contains("Save").expect("render must not raise"),
                "the dialog's buttons must be painted"
            );

            let button_bounds = app
                .driver
                .find_bounds("Save")
                .expect("the 'Save' button must be on screen");

            // Only `x` gets a fractional nudge: the dialog box is
            // vertically centered in the (even-height) viewport against an
            // (odd-height) box, so every row's continuous-coordinate
            // button rect sits a half-cell above the integer row
            // `find_bounds` reports — `button_bounds.y` itself (the rect's
            // own top edge) is already inside it, but `+ 0.5` would land
            // exactly on that rect's exclusive bottom edge and miss.
            // `button_bounds.height` is always `1.0` here regardless (one
            // text row), not the continuous `DialogLayout` rect's own
            // height, so `+ height * 0.5` lands on that same excluded
            // boundary instead of fixing it.
            let click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(button_bounds.x + 0.5, button_bounds.y),
                modifiers: Modifiers::default(),
            };
            let click_any = pythonize::pythonize(py, &click).expect("UiEvent must pythonize");
            app.push_event(
                click_any
                    .cast::<PyDict>()
                    .expect("MouseDown must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                1,
                "clicking a dialog button must dispatch exactly one event"
            );
            let resolved = received_list
                .get_item(0)
                .expect("item must exist")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let resolved_id: String = resolved
                .get_item("MessageDialogResolved")
                .expect("dict lookup")
                .expect("a MessageDialogResolved event must be dispatched")
                .extract()
                .expect("MessageDialogResolved carries the chosen button's id as a string");
            assert_eq!(resolved_id, "save");

            assert!(
                !app.screen_contains("Save").expect("render must not raise"),
                "resolving the dialog must dismiss it"
            );
        });
    }

    /// A button dict's `spec` (the `ButtonSpec` override —
    /// variant/icon/tooltip) decodes through to the painted dialog: a
    /// `Danger`-variant "Delete" button reads tinted in `theme.error_fg`,
    /// proving `spec` survives the `"message_dialog"` overlay's whole
    /// decode → `message_dialog_options_from_buttons` → `MessageDialogButton`
    /// → `MessageDialog` round trip rather than being silently
    /// dropped along the way.
    #[test]
    fn open_message_dialog_button_spec_variant_paints_the_danger_tint() {
        Python::attach(|py| {
            let (mut app, _locals) = app_recording_events(py);

            let buttons_any = py
                .eval(
                    c"[
                        {'id': 'delete', 'label': 'Delete', 'is_default': True, \
                         'spec': {'label': 'Delete', 'variant': 'Danger'}},
                        {'id': 'cancel', 'label': 'Cancel', 'is_cancel': True},
                    ]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");

            // Title/body deliberately avoid the word "Delete" so
            // `find_bounds("Delete")` below can only match the button's
            // own label, not an earlier occurrence painted above it.
            app.open_message_dialog(
                "Confirm".to_string(),
                "This cannot be undone.".to_string(),
                buttons,
                None,
            )
            .expect("open_message_dialog must open the dialog");

            let button_bounds = app
                .driver
                .find_bounds("Delete")
                .expect("the 'Delete' button must be on screen");
            let style = app
                .driver
                .style_at(button_bounds.x as u16, button_bounds.y as u16)
                .expect("Delete button label cell must be styled");
            let theme = app.driver.backend().theme();
            assert_eq!(
                style.fg,
                quadraui::tui::ratatui_color(theme.error_fg),
                "a 'Danger' spec on the 'Delete' button must tint its label in theme.error_fg"
            );
        });
    }

    /// Enter activates the keyboard-focused button — seeded on the first
    /// `is_default` button — closing the dialog the same way a click on it
    /// does.
    #[test]
    fn open_message_dialog_then_pressing_enter_resolves_the_default_button() {
        Python::attach(|py| {
            let (mut app, locals) = app_recording_events(py);

            let buttons_any = py
                .eval(
                    c"[
                        {'id': 'save', 'label': 'Save', 'is_default': True},
                        {'id': 'cancel', 'label': 'Cancel', 'is_cancel': True},
                    ]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");

            app.open_message_dialog(
                "Unsaved changes".to_string(),
                "Do you want to save?".to_string(),
                buttons,
                None,
            )
            .expect("open_message_dialog must open the dialog");

            let enter = UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
                repeat: false,
            };
            let enter_any = pythonize::pythonize(py, &enter).expect("UiEvent must pythonize");
            app.push_event(
                enter_any
                    .cast::<PyDict>()
                    .expect("KeyPressed must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                1,
                "Enter on the default button must dispatch exactly one event"
            );
            let resolved = received_list
                .get_item(0)
                .expect("item must exist")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            let resolved_id: String = resolved
                .get_item("MessageDialogResolved")
                .expect("dict lookup")
                .expect("a MessageDialogResolved event must be dispatched")
                .extract()
                .expect("MessageDialogResolved carries the chosen button's id as a string");
            assert_eq!(resolved_id, "save");
        });
    }

    /// Opening a message dialog while a `"menu_bar"` leaf's dropdown is
    /// open hides the dropdown and takes its input: a modal sits above
    /// every widget's popups, so the dropdown's "Open" item vanishes the
    /// moment the dialog opens, and Enter resolves the dialog rather than
    /// activating the hidden menu item.
    #[test]
    fn open_message_dialog_hides_an_open_menu_bar_dropdown_and_claims_input() {
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.run(
                c"
received = []
view = {}

def render():
    return {'menu_bar': dict({
        'id': 'bar:main',
        'items': [
            {'id': 'menu:file', 'label': '&File', 'disabled': False, 'submenu': [
                {'id': 'item:open', 'label': {'spans': [{'text': 'Open', 'fg': None, 'bg': None}]}},
            ]},
        ],
    }, **view)}

def handle(event):
    if 'AppMenu' in event:
        view.clear()
        view.update(event['AppMenu'][1]['Changed'])
    elif 'FocusChanged' not in event:
        received.append(event)
",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let render: Py<PyAny> = locals
                .get_item("render")
                .expect("dict lookup")
                .expect("render must be defined")
                .unbind();
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();

            let mut app = QuiApp::new(60, 20, Some(handle), Some(render), false, None, None)
                .expect("valid dimensions");

            let bar_bounds = app
                .driver
                .find_bounds("File")
                .expect("the File label must be on screen");
            let open_click = UiEvent::MouseDown {
                widget: None,
                button: MouseButton::Left,
                position: Point::new(bar_bounds.x + 0.5, bar_bounds.y + 0.5),
                modifiers: Modifiers::default(),
            };
            let open_click_any =
                pythonize::pythonize(py, &open_click).expect("UiEvent must pythonize");
            app.push_event(
                open_click_any
                    .cast::<PyDict>()
                    .expect("MouseDown must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");
            assert!(
                app.screen_contains("Open").expect("render must not raise"),
                "the dropdown must be open before the dialog opens"
            );

            let buttons_any = py
                .eval(
                    c"[{'id': 'ok', 'label': 'OK', 'is_default': True}]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");
            app.open_message_dialog(
                "Heads up".to_string(),
                "Something happened.".to_string(),
                buttons,
                None,
            )
            .expect("open_message_dialog must open the dialog");

            assert!(
                !app.screen_contains("Open").expect("render must not raise"),
                "opening the dialog must close the dropdown painted underneath it"
            );
            assert!(
                app.screen_contains("OK").expect("render must not raise"),
                "the dialog's own button must be painted"
            );

            let enter = UiEvent::KeyPressed {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
                repeat: false,
            };
            let enter_any = pythonize::pythonize(py, &enter).expect("UiEvent must pythonize");
            app.push_event(
                enter_any
                    .cast::<PyDict>()
                    .expect("KeyPressed must pythonize to a dict"),
            )
            .expect("valid event shape");
            app.step().expect("no handler/render error");

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                1,
                "Enter must resolve the dialog, not reach the already-closed dropdown"
            );
            let resolved = received_list
                .get_item(0)
                .expect("item must exist")
                .cast_into::<PyDict>()
                .expect("event payload must be a dict");
            assert!(
                resolved
                    .get_item("MessageDialogResolved")
                    .is_ok_and(|v| v.is_some()),
                "Enter must dispatch MessageDialogResolved, not MenuActivated"
            );
        });
    }

    /// The `"message_dialog"` overlay rejects an empty `buttons` list: a dialog
    /// with nothing to activate can never be resolved by Enter or Escape,
    /// and would otherwise swallow every `MouseDown` forever with no way
    /// to dismiss it.
    #[test]
    fn open_message_dialog_rejects_empty_buttons() {
        Python::attach(|py| {
            let (mut app, _locals) = app_recording_events(py);
            let empty = PyList::empty(py);
            let err = app
                .open_message_dialog("Title".to_string(), "Body".to_string(), &empty, None)
                .expect_err("an empty buttons list must be rejected");
            assert!(err.is_instance_of::<InvalidDescriptorError>(py));
        });
    }

    /// The `"message_dialog"` overlay rejects a button with a non-`None` `tint`
    /// rather than silently dropping it: this surface shares
    /// `MessageDialogButton`'s id/label/default/cancel shape with native
    /// alerts, which have no tint concept at all, so a caller relying on
    /// tint being honored must find out immediately.
    #[test]
    fn open_message_dialog_rejects_button_tint() {
        Python::attach(|py| {
            let (mut app, _locals) = app_recording_events(py);
            let buttons_any = py
                .eval(
                    c"[{'id': 'delete', 'label': 'Delete', 'is_default': True, \
                       'tint': {'r': 255, 'g': 0, 'b': 0, 'a': 255}}]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");
            let err = app
                .open_message_dialog("Title".to_string(), "Body".to_string(), buttons, None)
                .expect_err("a tinted button must be rejected");
            assert!(err.is_instance_of::<InvalidDescriptorError>(py));
        });
    }

    /// A handler cannot call `app.show_overlay('message_dialog', ...)`
    /// directly — it already holds this `QuiApp`'s one mutable borrow for
    /// the whole dispatch that invoked it, so a reentrant call there
    /// raises — but it can queue the same request through the
    /// `QuiAppActions` handle `QuiApp::actions` returns, which touches no
    /// borrow of `QuiApp` itself. `step` applies the queued dialog via
    /// `flush_deferred_actions` right after the dispatch that queued it
    /// finishes, so it is painted by the time `step` returns, with no
    /// exception raised along the way.
    #[test]
    fn handler_queues_show_overlay_via_actions_handle_without_reentrant_borrow() {
        Python::attach(|py| {
            let mut app =
                QuiApp::new(40, 20, None, None, false, None, None).expect("valid dimensions");
            let actions = app.actions().expect("app is not poisoned");

            let locals = PyDict::new(py);
            locals
                .set_item("actions", Py::new(py, actions).expect("wrap QuiAppActions"))
                .expect("set actions");
            py.run(
                c"def handle(event):\n    actions.show_overlay(\
                  'message_dialog', {'title': 'Title', 'body': 'Body', \
                  'buttons': [{'id': 'ok', 'label': 'OK'}]})\n",
                Some(&locals),
                Some(&locals),
            )
            .expect("python source must execute");
            let handle: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();
            app.set_handler(handle);

            app.push_key_event('a' as u32).expect("valid code point");
            app.step()
                .expect("queuing via the `actions` handle from inside the handler must not raise");

            assert!(
                app.screen_contains("Title").expect("render must not raise"),
                "the deferred dialog must be painted once `step` has applied the queue"
            );
        });

        // `handle`'s own `__globals__` is `locals`, and `locals["handle"]` is
        // `handle` — a reference cycle only Python's cyclic GC (not plain
        // refcounting) ever breaks, and only once `app`/`locals` above have
        // already dropped (still inside the `Python::attach` call above) so
        // neither holds an external reference of its own. Left to run on
        // its own schedule, that collection could land on a different
        // test's thread while it holds the GIL and trip the `unsendable`
        // `QuiAppActions` instance's cross-thread-drop guard even though
        // nothing here ever truly sent it across threads. Collecting
        // explicitly, on this thread, right after, avoids that.
        Python::attach(|py| {
            py.import("gc")
                .and_then(|gc| gc.call_method0("collect"))
                .expect("gc.collect must not raise");
        });
    }

    /// `dismiss_overlay("message_dialog")` closes an open dialog without
    /// resolving it — no `MessageDialogResolved` is dispatched — and
    /// returns `False` when nothing was open to close.
    #[test]
    fn dismiss_overlay_closes_a_message_dialog_without_resolving() {
        Python::attach(|py| {
            let (mut app, locals) = app_recording_events(py);

            assert!(
                !app.dismiss_overlay_impl("message_dialog")
                    .expect("must not raise"),
                "nothing is open yet"
            );

            let buttons_any = py
                .eval(
                    c"[{'id': 'ok', 'label': 'OK', 'is_default': True}]",
                    None,
                    None,
                )
                .expect("list literal must evaluate");
            let buttons = buttons_any
                .cast::<PyList>()
                .expect("literal must be a list");
            app.open_message_dialog("Title".to_string(), "Body".to_string(), buttons, None)
                .expect("show_overlay must open the dialog");
            assert!(app.screen_contains("OK").expect("render must not raise"));

            assert!(
                app.dismiss_overlay_impl("message_dialog")
                    .expect("must not raise"),
                "a dialog was open to close"
            );
            assert!(!app.screen_contains("OK").expect("render must not raise"));

            let received_list = locals
                .get_item("received")
                .expect("dict lookup")
                .expect("received must be defined")
                .cast_into::<PyList>()
                .expect("received must be a list");
            assert_eq!(
                received_list.len(),
                0,
                "dismiss_overlay must not dispatch MessageDialogResolved"
            );
        });
    }

    fn key_event(key: Key) -> UiEvent {
        UiEvent::KeyPressed {
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    /// A scratch directory holding one `targetdir` subdirectory, unique per
    /// test so parallel tests never share one.
    fn folder_dialog_scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "quadraui-py-folder-dialog-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("targetdir")).expect("create scratch dir");
        root
    }

    /// Builds a `QuiApp` whose handler runs `handler_body` (Python source
    /// for the body of `def handle(event):`) with `actions`, `results` and
    /// `root` in scope, and returns it with those locals.
    fn app_with_dialog_handler(handler_body: &str, root: &Path) -> (QuiApp, Py<PyDict>) {
        let mut app = QuiApp::new(60, 20, None, None, false, None, None).expect("valid dimensions");
        let actions = app.actions().expect("app is not poisoned");
        let (handler, locals) = Python::attach(|py| {
            let locals = PyDict::new(py);
            locals
                .set_item("actions", Py::new(py, actions).expect("wrap QuiAppActions"))
                .expect("set actions");
            locals
                .set_item("results", PyList::empty(py))
                .expect("set results");
            locals
                .set_item("root", root.display().to_string())
                .expect("set root");
            let source = format!("def handle(event):\n{handler_body}\n");
            let source = std::ffi::CString::new(source).expect("no NUL in source");
            py.run(&source, Some(&locals), Some(&locals))
                .expect("python source must execute");
            let handler: Py<PyAny> = locals
                .get_item("handle")
                .expect("dict lookup")
                .expect("handle must be defined")
                .unbind();
            (handler, locals.unbind())
        });
        app.set_handler(handler);
        (app, locals)
    }

    fn results_of(locals: &Py<PyDict>) -> Vec<Option<String>> {
        Python::attach(|py| {
            locals
                .bind(py)
                .get_item("results")
                .expect("results key lookup")
                .expect("results must be set")
                .extract()
                .expect("results must be a list of str/None")
        })
    }

    /// `QuiAppActions::show_folder_dialog` called from inside a handler
    /// opens the picker once that dispatch returns and hands the confirmed
    /// directory to `on_result`.
    #[test]
    fn actions_show_folder_dialog_delivers_the_chosen_path_to_on_result() {
        let root = folder_dialog_scratch("confirm");
        let (mut app, locals) = app_with_dialog_handler(
            "    if 'KeyPressed' in event:\n        actions.show_folder_dialog(on_result=results.append, initial_dir=root)",
            &root,
        );
        app.driver.queue_dialog_events(
            ['t', 'a', 'r', 'g']
                .into_iter()
                .map(|ch| key_event(Key::Char(ch)))
                .chain([key_event(Key::Named(NamedKey::Enter))]),
        );
        app.push_key_event(u32::from('x')).expect("push key");
        app.step().expect("step must not raise");

        assert_eq!(
            results_of(&locals),
            vec![Some(root.join("targetdir").display().to_string())]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A cancelled picker calls `on_result(None)`, and an action
    /// `on_result` queues applies within the same `step`.
    #[test]
    fn actions_show_folder_dialog_cancel_passes_none_and_flushes_follow_up_actions() {
        let root = folder_dialog_scratch("cancel");
        let (mut app, locals) = app_with_dialog_handler(
            "    if 'KeyPressed' in event:\n        def done(path):\n            results.append(path)\n            actions.show_overlay('message_dialog', {'title': 'Picked', 'body': str(path), 'buttons': [{'id': 'ok', 'label': 'OK'}]})\n        actions.show_folder_dialog(on_result=done, initial_dir=root)",
            &root,
        );
        app.driver
            .queue_dialog_events([key_event(Key::Named(NamedKey::Escape))]);
        app.push_key_event(u32::from('x')).expect("push key");
        app.step().expect("step must not raise");

        assert_eq!(results_of(&locals), vec![None]);
        assert!(
            app.driver.app().logic().engine.dialog_open(),
            "the dialog on_result queued must be applied in the same step"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The file-open and file-save variants share the queue and deliver
    /// their paths in the order they were queued.
    #[test]
    fn actions_file_dialogs_deliver_results_in_queue_order() {
        let root = folder_dialog_scratch("files");
        std::fs::write(root.join("report.txt"), "hi").expect("write report");
        let (mut app, locals) = app_with_dialog_handler(
            "    if 'KeyPressed' in event:\n        actions.show_file_open_dialog(on_result=results.append, initial_dir=root)\n        actions.show_file_save_dialog(on_result=results.append, initial_dir=root, initial_filename='out.csv')",
            &root,
        );
        app.driver
            .queue_dialog_events("report".chars().map(|ch| key_event(Key::Char(ch))).chain([
                key_event(Key::Named(NamedKey::Enter)),
                key_event(Key::Named(NamedKey::Enter)),
            ]));
        app.push_key_event(u32::from('x')).expect("push key");
        app.step().expect("step must not raise");

        assert_eq!(
            results_of(&locals),
            vec![
                Some(root.join("report.txt").display().to_string()),
                Some(root.join("out.csv").display().to_string()),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A non-callable `on_result` raises `TypeError` from the queuing call
    /// itself rather than failing later inside the flush.
    #[test]
    fn actions_show_folder_dialog_rejects_a_non_callable_on_result() {
        let app = QuiApp::new(10, 10, None, None, false, None, None).expect("valid dimensions");
        let actions = app.actions().expect("app is not poisoned");
        Python::attach(|py| {
            let not_callable = 5_i32.into_pyobject(py).expect("int").into_any().unbind();
            let err = actions
                .show_folder_dialog(py, not_callable, None, None)
                .expect_err("a non-callable on_result must be rejected");
            assert!(err.is_instance_of::<pyo3::exceptions::PyTypeError>(py));
        });
        assert!(app.driver.app().logic().dialog_queue.borrow().is_empty());
    }

    /// An exception raised by `on_result` surfaces from the `step` that
    /// opened the picker.
    #[test]
    fn actions_show_folder_dialog_on_result_error_raises_from_step() {
        let root = folder_dialog_scratch("error");
        let (mut app, _locals) = app_with_dialog_handler(
            "    if 'KeyPressed' in event:\n        def boom(_path):\n            raise ValueError('on_result failed')\n        actions.show_folder_dialog(on_result=boom, initial_dir=root)",
            &root,
        );
        app.push_key_event(u32::from('x')).expect("push key");
        let err = app.step().expect_err("on_result's exception must surface");
        Python::attach(|py| {
            assert!(err.is_instance_of::<pyo3::exceptions::PyValueError>(py));
        });
        let _ = std::fs::remove_dir_all(&root);
    }
}
